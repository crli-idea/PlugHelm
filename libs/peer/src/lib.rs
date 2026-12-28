//! Optional v2 stdio transport for small, serially dispatched plugins.
mod client;
pub use client::Client;
use serde::{de::DeserializeOwned, Deserialize};
use serde_json::{json, Value};
use std::{
    io::{self, BufRead, Read, Write},
    sync::mpsc::{sync_channel, RecvTimeoutError},
    time::{Duration, Instant},
};

pub type Result<T> = std::result::Result<T, &'static str>;

pub trait Service: Sized {
    type Settings: DeserializeOwned;
    fn validate(settings: &Self::Settings) -> Result<()>;
    fn start(settings: Self::Settings) -> Result<Self>;
    fn connected(&mut self, _client: Client) {}
    fn call(&mut self, method: &str, params: &Value) -> Result<Value>;
    fn reload(&mut self, settings: Self::Settings) -> Result<()> {
        *self = Self::start(settings)?;
        Ok(())
    }
    fn next(&self) -> Option<Instant> {
        None
    }
    fn tick(&mut self) {}
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    id: u64,
    instance: String,
    method: String,
    params: Value,
    timeout_ms: u64,
}

fn read(input: &mut impl BufRead) -> Option<Value> {
    let mut buf = Vec::new();
    input.take(65537).read_until(b'\n', &mut buf).ok()?;
    if buf.last() != Some(&b'\n') || buf.len() > 65536 {
        return None;
    }
    serde_json::from_slice(&buf).ok()
}

fn parse(v: Value) -> Option<Request> {
    let r: Request = serde_json::from_value(v).ok()?;
    (r.id > 0
        && !r.instance.is_empty()
        && r.instance.len() <= 64
        && (1..=5000).contains(&r.timeout_ms))
    .then_some(r)
}

impl Request {
    fn reply(&self, result: Result<Value>) -> bool {
        let mut data = json!({"id":self.id,"instance":self.instance});
        match result {
            Ok(v) => data["result"] = v,
            Err(e) => data["error"] = json!(e),
        }
        let mut text = data.to_string();
        if text.len() >= 65536 {
            text = json!({"id":self.id,"instance":self.instance,"error":"response_too_large"})
                .to_string();
        }
        let mut out = io::stdout().lock();
        writeln!(out, "{text}").and_then(|_| out.flush()).is_ok()
    }
}

fn dispatch<S: Service>(
    running: &mut Option<S>,
    applied: &mut Option<u64>,
    r: &Request,
) -> Result<Value> {
    let method = r.method.as_str();
    match method {
        "stop" => {
            drop(running.take());
            Ok(json!({"stopped":true}))
        }
        "validate" | "start" | "reload" => {
            let revision = r.params["revision"].as_u64().ok_or("revision")?;
            let cfg = serde_json::from_value(r.params["settings"].clone())
                .map_err(|_| "invalid_settings")?;
            S::validate(&cfg)?;
            if method == "validate" {
                return Ok(json!({"valid":true}));
            }
            if applied.is_some_and(|n| revision < n) {
                return Err("stale_revision");
            }
            match (method, running.as_mut()) {
                ("start", None) => *running = Some(S::start(cfg)?),
                ("reload", Some(s)) => s.reload(cfg)?,
                _ => return Err("wrong_phase"),
            }
            *applied = Some(revision);
            Ok(json!({"revision":revision,"ready":true,"applied":true}))
        }
        _ => running.as_mut().ok_or("not_ready")?.call(method, &r.params),
    }
}

pub fn run<S: Service>(name: &str, version: &str) -> std::process::ExitCode {
    use std::process::ExitCode;
    if std::env::args_os().nth(1).as_deref() != Some(std::ffi::OsStr::new("--managed")) {
        return ExitCode::FAILURE;
    }
    let Some(hello) = read(&mut io::stdin().lock()).and_then(parse) else {
        return ExitCode::FAILURE;
    };
    let identity = json!({"plugin":name,"version":version,"protocol":2});
    if hello.method != "hello" || hello.params != identity {
        hello.reply(Err("incompatible"));
        return ExitCode::FAILURE;
    }
    if !hello.reply(Ok(identity)) {
        return ExitCode::FAILURE;
    }
    let (tx, rx) = sync_channel(8);
    let client = Client::new(hello.instance.clone());
    let reader = client.clone();
    std::thread::spawn(move || {
        let mut input = io::stdin().lock();
        while let Some(value) = read(&mut input) {
            if value.get("call").is_some() {
                if reader.receive(value).is_none() {
                    break;
                }
                continue;
            }
            let Some(r) = parse(value) else { break };
            if tx.send((Instant::now(), r)).is_err() {
                break;
            }
        }
        reader.close();
    });
    let mut running: Option<S> = None;
    let mut revision = None;
    let mut last = hello.id;
    loop {
        let wait = running
            .as_ref()
            .and_then(S::next)
            .map(|t| t.saturating_duration_since(Instant::now()))
            .unwrap_or(Duration::from_secs(3600));
        let (arrival, r) = match rx.recv_timeout(wait) {
            Ok(item) => item,
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                if let Some(s) = running.as_mut() {
                    s.tick()
                }
                continue;
            }
        };
        let result = if r.instance != hello.instance {
            Err("wrong_instance")
        } else if r.id <= last {
            Err("stale_request")
        } else if arrival.elapsed() >= Duration::from_millis(r.timeout_ms) {
            Err("expired")
        } else {
            last = r.id;
            dispatch(&mut running, &mut revision, &r)
        };
        if matches!(r.method.as_str(), "start" | "reload") && result.is_ok() {
            if let Some(s) = running.as_mut() {
                s.connected(client.clone());
            }
        }
        let end = r.method == "stop" && result.is_ok();
        if !r.reply(result) || end {
            break;
        }
        if let Some(s) = running
            .as_mut()
            .filter(|s| s.next().is_some_and(|t| Instant::now() >= t))
        {
            s.tick()
        }
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_truncated_or_oversize() {
        let data = br#"{"id":1,"instance":"x","method":"hello","timeout_ms":100,"params":{}}"#;
        assert!(read(&mut &data[..]).is_none());
        assert!(read(&mut &[&data[..], b"\n"].concat()[..]).is_some());
        assert!(read(&mut &[&data[..], &[b' '; 65536], b"\n"].concat()[..]).is_none());
    }
}
