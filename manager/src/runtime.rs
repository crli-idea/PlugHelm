use crate::{
    Result,
    config::{self, Config, revision},
    discovery::{Fields, Manifest},
    protocol::{Process, WAIT},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    cell::{Cell, RefCell},
    path::Path,
};
use tokio::{
    sync::{Mutex, Notify},
    time::timeout,
};

#[derive(Clone, Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
pub struct Request {
    pub id: u64,
    pub op: String,
    pub plugin: String,
    pub provider: String,
    pub revision: Option<u64>,
    pub command: String,
    pub version: Option<u32>,
    pub params: Value,
    pub patch: Fields,
}

#[derive(Default)]
pub struct Slot {
    router: std::rc::Rc<crate::router::Router>,
    pub identity: RefCell<Option<String>>,
    pub live: RefCell<Option<Manifest>>,
    state: Mutex<Instance>,
    last: RefCell<Option<String>>,
    stopping: Cell<bool>,
    pub cancel: Notify,
    epoch: Cell<u64>,
    queued: Cell<u8>,
}

#[derive(Default)]
pub struct Instance {
    process: Option<Process>,
    applied: Option<u64>,
    stopped: bool,
}

impl Slot {
    pub fn new(router: std::rc::Rc<crate::router::Router>) -> Self {
        Self {
            router,
            ..Self::default()
        }
    }
    pub fn check(&self, id: &str) -> Result<()> {
        if self.stopping.get() || self.identity.borrow().as_deref() != Some(id) {
            return Err("not_ready".into());
        }
        Ok(())
    }
    pub async fn lock_route(&self) -> Result<tokio::sync::MutexGuard<'_, Instance>> {
        if self.queued.get() >= 8 {
            return Err("busy".into());
        }
        struct Guard<'a>(&'a Cell<u8>);
        impl Drop for Guard<'_> {
            fn drop(&mut self) {
                self.0.set(self.0.get() - 1);
            }
        }
        self.queued.set(self.queued.get() + 1);
        let _guard = Guard(&self.queued);
        Ok(self.state.lock().await)
    }

    pub fn reap(&self) {
        if let Ok(mut state) = self.state.try_lock()
            && state.process.as_mut().is_some_and(Process::exited)
        {
            state.process = None;
            state.applied = None;
            self.identity.take();
            self.live.take();
            self.last.replace(Some("unexpected_exit".into()));
        }
    }

    pub fn status(&self) -> Value {
        self.reap();
        let Ok(state) = self.state.try_lock() else {
            return json!({"state":if self.stopping.get(){"stopping"}else{"busy"}});
        };
        let phase = if state.applied.is_some() {
            "ready"
        } else if state.process.is_some() {
            "cleanup_failed"
        } else {
            "stopped"
        };
        json!({"state":phase,"instance":state.process.as_ref().map(|p|&p.instance),"applied":state.applied,
            "pid":state.process.as_ref().and_then(|p|p.pid()),"running_version":self.live.borrow().as_ref().map(|m|&m.version),"error":self.last.borrow().as_ref()})
    }

    pub fn cancel(&self) {
        self.epoch.set(self.epoch.get() + 1);
        self.cancel.notify_waiters();
    }

    pub async fn execute(&self, root: &Path, selected: Result<Manifest>, req: &Request) -> Result<Value> {
        let stopping = matches!(req.op.as_str(), "stop" | "disable" | "restart");
        if stopping {
            self.cancel();
            self.stopping.set(true);
        } else if self.stopping.get() {
            return Err("stopping".into());
        } else if self.queued.get() >= 8 {
            return Err("busy".into());
        }
        let epoch = self.epoch.get();
        let mut state = if stopping {
            self.state.lock().await
        } else {
            self.queued.set(self.queued.get() + 1);
            let locked = timeout(WAIT, self.state.lock()).await;
            self.queued.set(self.queued.get() - 1);
            locked.map_err(|_| "queue_timeout")?
        };
        if epoch != self.epoch.get() {
            return Err("cancelled".into());
        }
        let result = self.handle(root, selected, req, &mut state).await;
        if stopping {
            self.stopping.set(false)
        }
        if state.process.as_ref().is_some_and(|p| p.broken) {
            let cleanup = state.finish(false).await;
            if state.process.is_some() {
                return cleanup;
            }
        }
        if state.process.is_none() {
            self.identity.take();
            self.live.take();
        }
        self.last.replace(match &result {
            Ok(v) => v["error"].as_str().map(String::from),
            Err(e) => Some(e.clone()),
        });
        result
    }

    async fn handle(&self, root: &Path, selected: Result<Manifest>, req: &Request, s: &mut Instance) -> Result<Value> {
        if req.op == "idle" {
            if !self.live.borrow().as_ref().is_some_and(|m| m.mode == "demand")
                || !s.process.as_ref().is_some_and(|p| req.params["instance"] == p.instance)
            {
                return Err("stale_instance".into());
            }
            return s.finish(true).await;
        }
        if req.op == "stop" {
            s.stopped = true;
            return s.finish(true).await;
        }
        let mut node = Config::load(root)?.node(&req.plugin)?;
        if matches!(req.op.as_str(), "enable" | "disable") {
            if req.revision != Some(revision(&node)) {
                return Err("conflict".into());
            }
            let enabled = req.op == "enable";
            if enabled {
                selected.as_ref().map_err(Clone::clone)?;
            }
            if (node["enabled"] == true) != enabled {
                let mut next = node.clone();
                next["enabled"] = json!(enabled);
                node = config::save(root, &req.plugin, &node, next)?;
            }
            s.stopped = !enabled;
            if !enabled {
                s.finish(true).await?;
            }
            return Ok(node);
        }
        if req.op == "restart" {
            s.finish(true).await?;
            self.identity.take();
            self.live.take();
        }
        let m = self.live.borrow().clone().map(Ok).unwrap_or(selected)?;
        if matches!(req.op.as_str(), "preview" | "commit" | "stage") {
            return s.edit(root, &m, req, node).await;
        }
        if node["enabled"] != true {
            return Err("disabled".into());
        }
        match req.op.as_str() {
            "reload" => return s.reload(&m, &node).await,
            "start" | "restart" => s.stopped = false,
            "call" if s.stopped => return Err("stopped".into()),
            "call" if m.commands.get(&req.command) != Some(&req.version.unwrap_or(1)) => {
                return Err("unsupported_command".into());
            }
            "call" if m.mode == "resident" && s.process.is_none() => return Err("not_ready".into()),
            "call" => {}
            _ => return Err("unknown_operation".into()),
        }
        if s.process.is_none() {
            let result = tokio::select! {
                _=self.cancel.notified()=>Err("cancelled".into()),
                result=s.start(root,&m,node,self.router.clone())=>result,
            };
            if let Err(e) = result {
                let cleanup = s.finish(false).await;
                if s.process.is_some() {
                    return cleanup;
                }
                return Err(e);
            }
            self.live.replace(Some(m.clone()));
            self.identity.replace(s.process.as_ref().map(|p| p.instance.clone()));
        }
        let p = s.process.as_mut().ok_or("not_ready")?;
        if s.applied.is_none() {
            return Err("cleanup_failed".into());
        }
        if req.op != "call" {
            return Ok(json!({"ready":true,"instance":p.instance,"revision":s.applied}));
        }
        let reply = tokio::select! {
            _=self.cancel.notified()=> Err("cancelled".into()),
            result=p.rpc(&req.command, req.params.clone())=>result,
        };
        if m.mode == "once" {
            s.finish(true).await?;
        }
        reply
    }
}

impl Instance {
    pub async fn forward(&mut self, r: &crate::router::Call, deadline: tokio::time::Instant) -> Result<Value> {
        let p = self.process.as_mut().ok_or("not_ready")?;
        if self.applied.is_none() || p.broken {
            return Err("not_ready".into());
        }
        p.request(&r.command, r.params.clone(), deadline).await
    }
    async fn start(
        &mut self,
        root: &Path,
        m: &Manifest,
        mut node: Value,
        router: std::rc::Rc<crate::router::Router>,
    ) -> Result<()> {
        self.process = Some(Process::spawn(m, root, router)?);
        let p = self.process.as_mut().unwrap();
        p.hello(m).await?;
        if let Some(pending) = node.get("pending") {
            if !pending["settings"].is_object()
                || pending["base"] != node["settings"]
                || pending["version"] != m.version
            {
                return Err("pending_conflict".into());
            }
            let mut next = node.clone();
            next["settings"] = pending["settings"].clone();
            next.as_object_mut().unwrap().remove("pending");
            next["revision"] = json!(revision(&node).checked_add(1).ok_or("revision_overflow")?);
            p.validate(&config::params(m, &next)).await?;
            node = config::save(root, &m.id, &node, next)?;
        } else {
            p.validate(&config::params(m, &node)).await?;
        }
        self.applied = Some(p.apply("start", config::params(m, &node)).await?);
        Ok(())
    }

    async fn finish(&mut self, graceful: bool) -> Result<Value> {
        self.applied = None;
        if let Some(p) = &mut self.process {
            let result = p.finish(graceful).await;
            if p.exited() {
                self.process = None;
            }
            result?;
        }
        Ok(json!({"stopped":true}))
    }

    async fn reload(&mut self, m: &Manifest, node: &Value) -> Result<Value> {
        let p = self.process.as_mut().ok_or("not_ready")?;
        let input = config::params(m, node);
        p.validate(&input).await?;
        self.applied = Some(p.apply("reload", input).await?);
        Ok(json!({"applied":self.applied}))
    }

    async fn edit(&mut self, root: &Path, m: &Manifest, req: &Request, node: Value) -> Result<Value> {
        let rev = revision(&node);
        if req.op != "preview" && req.revision != Some(rev) {
            return Err("conflict".into());
        }
        let settings = config::merged(m, &node, &req.patch);
        let mut next = node.clone();
        let new_rev = rev.checked_add(1).ok_or("revision_overflow")?;
        if req.op == "stage" {
            next["pending"] = json!({"base":node["settings"],"version":m.version,"settings":settings});
        } else {
            let verified = if let Some(p) = &mut self.process {
                p.validate(&json!({"revision":new_rev,"settings":settings})).await?;
                true
            } else {
                !m.validate
            };
            if req.op == "preview" {
                return Ok(json!({"settings":settings,"verified":verified,"revision":rev}));
            }
            if !verified {
                return Err("validation_required".into());
            }
            next["settings"] = settings;
            next.as_object_mut().unwrap().remove("pending");
        }
        let saved = config::save(root, &m.id, &node, next)?;
        let mut reply =
            json!({"saved":revision(&saved),"pending":saved.get("pending").is_some(),"applied":self.applied});
        if req.op == "commit"
            && let Some(p) = &mut self.process
        {
            match p.apply("reload", config::params(m, &saved)).await {
                Ok(n) => {
                    self.applied = Some(n);
                    reply["applied"] = json!(n);
                }
                Err(e) => reply["error"] = json!(e),
            }
        }
        Ok(reply)
    }
}
