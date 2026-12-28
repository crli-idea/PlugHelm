use crate::{
    Result,
    discovery::Manifest,
    router::{Call, Router},
};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    rc::Rc,
};
use std::{
    process::Stdio,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    process::{Child, ChildStdin, ChildStdout, Command},
    time::{Duration, Instant, timeout},
};
use tokio::{
    sync::mpsc,
    task::{JoinHandle, JoinSet},
    time::timeout_at,
};

pub const LIMIT: usize = 65536;
pub const WAIT: Duration = Duration::from_secs(5);

pub async fn frame(reader: &mut (impl AsyncBufRead + Unpin), buf: &mut Vec<u8>) -> Result<bool> {
    let remaining = LIMIT.saturating_sub(buf.len());
    let n = reader
        .take(remaining as u64)
        .read_until(b'\n', buf)
        .await
        .map_err(|_| "read")?;
    if n == 0 && buf.is_empty() {
        return Ok(false);
    }
    if buf.last() != Some(&b'\n') {
        return Err("invalid_frame".into());
    }
    Ok(true)
}

pub struct Process {
    child: Child,
    replies: mpsc::Receiver<Result<Value>>,
    output: mpsc::Sender<Value>,
    pump: JoinHandle<()>,
    pub instance: String,
    seq: u64,
    pub broken: bool,
}

impl Process {
    pub fn pid(&self) -> Option<u32> {
        self.child.id()
    }
    pub fn spawn(m: &Manifest, root: &Path, router: Rc<Router>) -> Result<Self> {
        static SEQ: AtomicU64 = AtomicU64::new(1);
        let time = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| "clock")?
            .as_nanos();
        let instance = format!(
            "{:x}-{:x}-{:x}",
            std::process::id(),
            time,
            SEQ.fetch_add(1, Ordering::Relaxed)
        );
        let mut child = Command::new(m.executable()?)
            .current_dir(&m.dir)
            .args(&m.args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|_| "spawn")?;
        let pipe = Pipe {
            stdout: BufReader::new(child.stdout.take().ok_or("pipe")?),
            stdin: child.stdin.take(),
            instance: instance.clone(),
            manifest: m.clone(),
            root: root.into(),
            router,
        };
        let (output, rx) = mpsc::channel(10);
        let (tx, replies) = mpsc::channel(8);
        let pump = tokio::task::spawn_local(async move {
            if let Err(e) = pipe.run(rx, &tx).await {
                let _ = tx.send(Err(e)).await;
            }
        });
        Ok(Self {
            child,
            output,
            replies,
            pump,
            instance,
            seq: 0,
            broken: false,
        })
    }

    pub fn exited(&mut self) -> bool {
        if self.pump.is_finished() {
            let _ = self.child.start_kill();
        }
        !matches!(self.child.try_wait(), Ok(None))
    }

    pub async fn rpc(&mut self, method: &str, params: Value) -> Result<Value> {
        self.request(method, params, Instant::now() + WAIT).await
    }
    pub async fn request(&mut self, method: &str, params: Value, deadline: Instant) -> Result<Value> {
        let remaining = deadline.saturating_duration_since(Instant::now()).as_millis();
        if remaining == 0 {
            return Err("timeout".into());
        }
        self.seq += 1;
        let request =
            json!({"instance":self.instance,"id":self.seq,"method":method,"params":params,"timeout_ms":remaining});
        if request.to_string().len() >= LIMIT {
            return Err("request_too_large".into());
        }
        self.output.try_send(request).map_err(|_| "busy")?;
        let result = timeout_at(deadline, self.response()).await.map_err(|_| "timeout")?;
        self.broken = result.is_err();
        let reply = result?;
        if let Some(error) = reply.get("error") {
            let reason = error
                .as_str()
                .filter(|s| s.len() <= 100 && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
                .unwrap_or("rejected");
            return Err(format!("plugin:{reason}"));
        }
        Ok(reply["result"].clone())
    }

    async fn response(&mut self) -> Result<Value> {
        loop {
            let reply = self.replies.recv().await.ok_or("disconnected")??;
            let id = reply["id"].as_u64().ok_or("invalid_reply")?;
            if reply["instance"] != self.instance
                || id == 0
                || id > self.seq
                || reply.as_object().is_none_or(|v| v.len() != 3)
                || reply.get("error").is_some_and(|v| !v.is_string())
                || (reply.get("result").is_some() == reply.get("error").is_some())
            {
                return Err("invalid_reply".into());
            }
            if id == self.seq {
                return Ok(reply);
            }
        }
    }

    pub async fn hello(&mut self, m: &Manifest) -> Result<()> {
        let identity = json!({"plugin":m.id,"version":m.version,"protocol":m.protocol});
        if self.rpc("hello", identity.clone()).await? != identity {
            return Err("incompatible".into());
        }
        Ok(())
    }

    pub async fn validate(&mut self, data: &Value) -> Result<()> {
        if self.rpc("validate", data.clone()).await?["valid"] != true {
            return Err("invalid_settings".into());
        }
        Ok(())
    }

    pub async fn apply(&mut self, method: &str, data: Value) -> Result<u64> {
        let rev = data["revision"].as_u64().ok_or("revision")?;
        let reply = self.rpc(method, data).await?;
        let flag = if method == "start" { "ready" } else { "applied" };
        if reply[flag] != true || reply["revision"] != rev {
            return Err("not_confirmed".into());
        }
        Ok(rev)
    }

    pub async fn finish(&mut self, graceful: bool) -> Result<()> {
        if graceful && !self.broken && matches!(timeout(WAIT, self.stop()).await, Ok(Ok(()))) {
            return Ok(());
        }
        if !self.exited() && !matches!(timeout(WAIT, self.child.kill()).await, Ok(Ok(()))) {
            return Err("reap_failed".into());
        }
        Err("unclean_exit".into())
    }
    async fn stop(&mut self) -> Result<()> {
        if self.rpc("stop", Value::Null).await?["stopped"] != true {
            return Err("stop_rejected".into());
        }
        if !self.child.wait().await.map_err(|_| "wait")?.success() {
            return Err("stop_failed".into());
        }
        Ok(())
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.pump.abort()
    }
}

struct Pipe {
    stdout: BufReader<ChildStdout>,
    stdin: Option<ChildStdin>,
    instance: String,
    manifest: Manifest,
    root: PathBuf,
    router: Rc<Router>,
}

impl Pipe {
    async fn write(&mut self, value: Value) -> Result<()> {
        let mut text = value.to_string();
        if text.len() >= LIMIT {
            text = json!({"call":value["call"],"instance":self.instance,"error":"response_too_large"}).to_string();
        }
        text.push('\n');
        timeout(
            WAIT,
            self.stdin.as_mut().ok_or("disconnected")?.write_all(text.as_bytes()),
        )
        .await
        .map_err(|_| "write_timeout")?
        .map_err(|_| "disconnected")?;
        if value["method"] == "stop" {
            self.stdin.take();
        }
        Ok(())
    }

    async fn run(mut self, mut output: mpsc::Receiver<Value>, replies: &mpsc::Sender<Result<Value>>) -> Result<()> {
        let mut buf = Vec::new();
        let mut last = 0;
        let mut calls = JoinSet::new();
        loop {
            tokio::select! {
                msg=output.recv()=>self.write(msg.ok_or("disconnected")?).await?,
                Some(reply)=calls.join_next(),if !calls.is_empty()=>self.write(reply.map_err(|_|"route_failed")?).await?,
                frame=frame(&mut self.stdout,&mut buf)=>{
                    if !frame? {return Err("disconnected".into())}
                    let v:Value=serde_json::from_slice(&buf).map_err(|_|"invalid_frame")?;
                    buf.clear();
                    if v.get("call").is_none(){
                        replies.try_send(Ok(v)).map_err(|_|"invalid_reply")?;
                        continue
                    }
                    let r:Call=serde_json::from_value(v).map_err(|_|"invalid_call")?;
                    if r.call<=last || r.instance!=self.instance || !(1..=5000).contains(&r.timeout_ms){return Err("invalid_call".into())}
                    last=r.call;
                    let mut reply=json!({"call":r.call,"instance":r.instance});
                    if calls.len()>=8{
                        reply["error"]=json!("busy");
                        self.write(reply).await?;
                        continue;
                    }
                    let router=self.router.clone();
                    let m=self.manifest.clone();
                    let root=self.root.clone();
                    calls.spawn_local(async move{
                        match router.forward(&root,&m,&r).await{
                            Ok(result)=>reply["result"]=result,
                            Err(error)=>reply["error"]=json!(error),
                        }
                        reply
                    });
                }
            }
        }
    }
}
