use plughelm_protocol::{EXIT, HELLO, Reply, request};
use std::{
    env::consts::EXE_SUFFIX,
    io,
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(5);
pub struct Runtime {
    child: Child,
    sender: Option<mpsc::SyncSender<(u8, String)>>,
    replies: mpsc::Receiver<Reply>,
}

impl Runtime {
    pub fn spawn(root: &Path) -> io::Result<Self> {
        let mut command = Command::new(root.join(format!("plughelm-runtime{EXE_SUFFIX}")));
        if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--run")) {
            command.arg("--run");
        }
        let mut child = command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut output = child.stdin.take().unwrap();
        let mut input = child.stdout.take().unwrap();
        let (tx, rx) = mpsc::sync_channel::<(u8, String)>(1);
        let (send, replies) = mpsc::channel();
        thread::Builder::new().spawn(move || {
            for id in 1..=u32::MAX {
                let Ok((op, payload)) = rx.recv() else { break };
                let Ok(reply) = request(&mut input, &mut output, id, op, &payload) else {
                    break;
                };
                if send.send(reply).is_err() || op == EXIT {
                    break;
                }
            }
        })?;
        let mut runtime = Self {
            child,
            sender: Some(tx),
            replies,
        };
        if runtime.call(HELLO, "") != Ok(runtime.child.id().to_string()) {
            // No modules have been loaded at this point.
            runtime.sender.take();
            let _ = runtime.child.kill();
            runtime.child.wait()?;
            return Err(io::Error::other("runtime handshake"));
        }
        Ok(runtime)
    }

    pub fn pid(&mut self) -> Reply {
        if self.sender.is_some() && matches!(self.child.try_wait(), Ok(None)) {
            Ok(self.child.id().to_string())
        } else {
            Err("runtime_unavailable")
        }
    }

    pub fn call(&mut self, op: u8, payload: &str) -> Reply {
        let pipe = self.sender.as_ref().ok_or("runtime_unavailable")?;
        if pipe.try_send((op, payload.into())).is_ok()
            && let Ok(reply) = self.replies.recv_timeout(TIMEOUT)
        {
            return reply;
        }
        // A late response must never satisfy a later request.
        self.sender.take();
        Err("runtime_unavailable")
    }

    pub fn finish(&mut self) -> Reply {
        self.shutdown(false)
    }
    pub fn shutdown(&mut self, commit: bool) -> Reply {
        let pid = self.child.id().to_string();
        let ack = self.call(EXIT, "");
        self.sender.take();
        let deadline = Instant::now() + TIMEOUT;
        while Instant::now() < deadline {
            if let Ok(Some(status)) = self.child.try_wait() {
                return if let Ok(ref body) = ack
                    && status.success()
                {
                    if commit && !body.is_empty() {
                        let _ = super::revisions::commit(body);
                    }
                    Ok(pid)
                } else {
                    Err("runtime_unavailable")
                };
            }
            thread::sleep(Duration::from_millis(10));
        }
        Err("runtime_unavailable")
    }
}
