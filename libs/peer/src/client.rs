use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io::{self, Write},
    sync::{
        mpsc::{self, SyncSender},
        Arc, Mutex,
    },
    time::Duration,
};

type Reply = Result<Value, String>;
#[derive(Default)]
struct Pending {
    id: u64,
    calls: BTreeMap<u64, SyncSender<Reply>>,
    closed: bool,
}

/// Clone into a worker or use in a service callback. This blocks the calling
/// thread only; async HTTP handlers should use their blocking executor.
#[derive(Clone)]
pub struct Client {
    instance: String,
    inner: Arc<Mutex<Pending>>,
}
impl Client {
    pub(crate) fn new(instance: String) -> Self {
        Self {
            instance,
            inner: Arc::default(),
        }
    }
    pub fn call(&self, command: &str, version: u32, params: Value) -> Reply {
        let (tx, rx) = mpsc::sync_channel(1);
        let id = {
            let mut p = self.inner.lock().map_err(|_| "disconnected")?;
            if p.closed {
                return Err("disconnected".into());
            }
            if p.calls.len() >= 8 {
                return Err("busy".into());
            }
            p.id += 1;
            let id = p.id;
            let text =
                json!({"instance":self.instance,"call":id,"command":command,"version":version,
                "params":params,"timeout_ms":4500})
                .to_string();
            if text.len() >= 65536 {
                return Err("request_too_large".into());
            }
            let mut out = io::stdout().lock();
            writeln!(out, "{text}")
                .and_then(|_| out.flush())
                .map_err(|_| "disconnected")?;
            p.calls.insert(id, tx);
            id
        };
        match rx.recv_timeout(Duration::from_secs(5)) {
            Ok(v) => v,
            Err(e) => {
                if let Ok(mut p) = self.inner.lock() {
                    p.calls.remove(&id);
                }
                Err(match e {
                    mpsc::RecvTimeoutError::Timeout => "timeout",
                    _ => "disconnected",
                }
                .into())
            }
        }
    }
    pub(crate) fn receive(&self, v: Value) -> Option<()> {
        let id = v["call"].as_u64()?;
        let mut p = self.inner.lock().ok()?;
        if v["instance"] != self.instance || id == 0 || id > p.id || v.as_object()?.len() != 3 {
            return None;
        }
        let result = match (v.get("result"), v.get("error")) {
            (Some(value), None) => Ok(value.clone()),
            (None, Some(Value::String(err))) => Err(err.clone()),
            _ => return None,
        };
        if let Some(tx) = p.calls.remove(&id) {
            let _ = tx.send(result);
        }
        Some(())
    }
    pub(crate) fn close(&self) {
        if let Ok(mut p) = self.inner.lock() {
            p.closed = true;
            p.calls.clear();
        }
    }
}
