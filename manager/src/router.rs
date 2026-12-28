//! Calls initiated by a plugin can only reach an already running, approved instance.
use crate::{
    Result,
    config::{self, Config},
    discovery::{Manifest, valid},
    runtime::{Request, Slot},
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    path::Path,
    rc::{Rc, Weak},
};
use tokio::time::{Duration, Instant, timeout_at};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Call {
    pub call: u64,
    pub instance: String,
    pub command: String,
    pub version: u32,
    pub params: Value,
    pub timeout_ms: u64,
}

type Edges = BTreeMap<(String, String), usize>;

#[derive(Default)]
pub struct Router {
    pub slots: RefCell<BTreeMap<String, Weak<Slot>>>,
    waiting: RefCell<Edges>,
}

struct Edge<'a>(&'a Router, (String, String));
impl Drop for Edge<'_> {
    fn drop(&mut self) {
        let mut edges = self.0.waiting.borrow_mut();
        if let Some(n) = edges.get_mut(&self.1) {
            *n -= 1;
            if *n == 0 {
                edges.remove(&self.1);
            }
        }
    }
}

impl Router {
    fn edge(&self, from: &str, to: &str) -> Result<Edge<'_>> {
        let mut edges = self.waiting.borrow_mut();
        let mut todo = vec![(to, 0)];
        let mut seen = std::collections::BTreeSet::new();
        while let Some((id, depth)) = todo.pop() {
            if id == from {
                return Err("cycle".into());
            }
            if depth >= 8 {
                return Err("hop_limit".into());
            }
            if !seen.insert(id) {
                continue;
            }
            for (a, b) in edges.keys() {
                if a == id {
                    todo.push((b, depth + 1))
                }
            }
        }
        let key = (from.to_string(), to.to_string());
        *edges.entry(key.clone()).or_default() += 1;
        Ok(Edge(self, key))
    }

    fn slot(&self, id: &str) -> Result<Rc<Slot>> {
        self.slots
            .borrow()
            .get(id)
            .and_then(Weak::upgrade)
            .ok_or("not_ready".into())
    }

    pub async fn forward(&self, root: &Path, source: &Manifest, r: &Call) -> Result<Value> {
        let deadline = Instant::now() + Duration::from_millis(r.timeout_ms);
        if source.uses.get(&r.command) != Some(&r.version) {
            return Err("undeclared".into());
        }
        let origin = self.slot(&source.id)?;
        origin.check(&r.instance)?;
        let (id, target, instance) = self.resolve(root, source, r)?;
        let _edge = self.edge(&source.id, &id)?;
        let replies = async {
            let mut state = target.lock_route().await?;
            origin.check(&r.instance)?;
            target.check(&instance)?;
            if self.resolve(root, source, r)?.2 != instance {
                return Err("stale_instance".into());
            }
            state.forward(r, deadline).await
        };
        tokio::select! {
            _=origin.cancel.notified()=>Err("cancelled".into()),
            _=target.cancel.notified()=>Err("cancelled".into()),
            v=timeout_at(deadline,replies)=>v.map_err(|_|"timeout")?
        }
    }

    fn resolve(&self, root: &Path, source: &Manifest, r: &Call) -> Result<(String, Rc<Slot>, String)> {
        let cfg = Config::load(root)?;
        let node = cfg.node(&source.id)?;
        let grant = &node["grants"][&r.command];
        if node["enabled"] != true || grant["version"] != r.version {
            return Err("denied".into());
        }
        let id = grant["provider"].as_str().ok_or("denied")?;
        if cfg.node(id)?["enabled"] != true {
            return Err("disabled".into());
        }
        let slot = self.slot(id)?;
        let instance = slot.identity.borrow().clone().ok_or("not_ready")?;
        if slot.live.borrow().as_ref().and_then(|m| m.commands.get(&r.command)) != Some(&r.version) {
            return Err("unsupported_command".into());
        }
        Ok((id.into(), slot, instance))
    }
}

// Only the user management channel can change grants, never a child pipe.
pub fn authorize(root: &Path, req: &Request, source: Result<Manifest>, provider: Result<Manifest>) -> Result<Value> {
    let old = Config::load(root)?.node(&req.plugin)?;
    if req.revision != Some(config::revision(&old)) {
        return Err("conflict".into());
    }
    if !valid(&req.command) {
        return Err("invalid_command".into());
    }
    let mut next = old.clone();
    let grants = next
        .as_object_mut()
        .unwrap()
        .entry("grants")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .ok_or("invalid_grants")?;
    if req.op == "grant" {
        let v = req.version.unwrap_or(1);
        if source?.uses.get(&req.command) != Some(&v) || provider?.commands.get(&req.command) != Some(&v) {
            return Err("unsupported_command".into());
        }
        grants.insert(req.command.clone(), json!({"provider":req.provider,"version":v}));
    } else {
        grants.remove(&req.command);
    }
    config::save(root, &req.plugin, &old, next)
}
