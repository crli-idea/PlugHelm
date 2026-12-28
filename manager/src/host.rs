use crate::{
    Result,
    config::{self, Config, revision},
    discovery::{self, Catalog, Manifest},
    protocol::frame,
    runtime::{Request, Slot},
};
use serde_json::{Value, json};
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    rc::Rc,
};
use tokio::{
    io::{self, BufReader},
    task::{JoinSet, LocalSet},
};

mod local;

struct Host {
    router: Rc<crate::router::Router>,
    root: PathBuf,
    catalog: RefCell<Catalog>,
    slots: RefCell<BTreeMap<String, Rc<Slot>>>,
}

impl Host {
    fn open(root: &Path) -> Result<Self> {
        let root = root.canonicalize().map_err(|_| "invalid_root")?;
        Ok(Self {
            catalog: RefCell::new(discovery::scan(&root)?),
            root,
            slots: RefCell::default(),
            router: Rc::default(),
        })
    }

    fn installed(&self, id: &str) -> Result<Manifest> {
        self.catalog.borrow().get(id).cloned().ok_or("missing_plugin")?
    }

    fn status(&self, cfg: &Config, id: &str) -> Value {
        let installed = self.installed(id);
        let node = cfg.node(id);
        let mut out = self
            .slots
            .borrow()
            .get(id)
            .map_or_else(|| json!({"state":"stopped"}), |s| s.status());
        out["id"] = json!(id);
        match installed {
            Ok(m) => out["installed"] = m.info(),
            Err(e) => out["unavailable"] = json!(e),
        }
        match node {
            Ok(n) => {
                out["enabled"] = json!(n["enabled"] == true);
                out["revision"] = json!(revision(&n));
                out["pending"] = json!(n.get("pending").is_some());
            }
            Err(e) => out["config_error"] = json!(e),
        }
        out
    }

    fn list(&self, cfg: &Config) -> Value {
        let all = self.catalog.borrow();
        let slots = self.slots.borrow();
        let names: BTreeSet<_> = all
            .keys()
            .chain(slots.keys())
            .chain(cfg.nodes().map(|(k, _)| k))
            .collect();
        Value::Array(names.into_iter().map(|k| self.status(cfg, k)).collect())
    }

    fn resolve(&self, cfg: &Config, req: &Request) -> Result<String> {
        let mut matches = Vec::new();
        for (id, _) in cfg.nodes().filter(|(_, n)| n["enabled"] == true) {
            let active = self.slots.borrow().get(id).and_then(|s| s.live.borrow().clone());
            let Some(m) = active.or_else(|| self.installed(id).ok()) else {
                continue;
            };
            if m.commands.get(&req.command) == Some(&req.version.unwrap_or(1)) {
                matches.push(id.clone())
            }
        }
        match matches.len() {
            0 => Err("no_provider".into()),
            1 => Ok(matches.remove(0)),
            _ => Err(format!("choose_provider:{}", matches.join(","))),
        }
    }

    async fn dispatch(&self, mut req: Request) -> Result<Value> {
        // A broken config must never block cleanup of an already managed process.
        if req.op == "stop" && discovery::valid(&req.plugin) {
            let slot = self.slots.borrow().get(&req.plugin).cloned();
            return match slot {
                Some(slot) => slot.execute(&self.root, self.installed(&req.plugin), &req).await,
                None => Ok(json!({"stopped":true})),
            };
        }
        let cfg = Config::load(&self.root)?;
        match req.op.as_str() {
            "refresh" => {
                self.catalog.replace(discovery::scan(&self.root)?);
                return Ok(self.list(&cfg));
            }
            "info" => {
                return Ok(
                    json!({"version":env!("CARGO_PKG_VERSION"),"protocol":2,"pid":std::process::id(),"daemon":std::env::args_os().next_back().is_some_and(|s|s=="daemon")}),
                );
            }
            "list" => return Ok(self.list(&cfg)),
            "call" if req.plugin.is_empty() => req.plugin = self.resolve(&cfg, &req)?,
            _ => {}
        }
        let id = &req.plugin;
        if !discovery::valid(id) {
            return Err("invalid_id".into());
        }
        let installed = self.installed(id);
        if req.op == "access" {
            return local::access(&self.root, &req, installed);
        }
        if matches!(req.op.as_str(), "grant" | "revoke") {
            return crate::router::authorize(&self.root, &req, installed, self.installed(&req.provider));
        }
        if req.op == "status" {
            return Ok(self.status(&cfg, id));
        }
        if req.op == "config" {
            return Ok(json!({"node":cfg.node(id)?,"defaults":installed.ok().map(|m|m.defaults)}));
        }
        if !self.slots.borrow().contains_key(id)
            && cfg.nodes().all(|(k, _)| k != id)
            && let Err(e) = &installed
        {
            return Err(e.clone());
        }
        let slot = self
            .slots
            .borrow_mut()
            .entry(id.clone())
            .or_insert_with(|| {
                let slot = Rc::new(Slot::new(self.router.clone()));
                self.router.slots.borrow_mut().insert(id.clone(), Rc::downgrade(&slot));
                slot
            })
            .clone();
        slot.reap();
        slot.execute(&self.root, installed, &req).await
    }
}

pub fn list(root: &Path) -> Result<Value> {
    Ok(Host::open(root)?.list(&Config::load(root)?))
}

pub async fn once(root: &Path, text: &str) -> Result<Value> {
    let req: Request = serde_json::from_str(text).map_err(|_| "invalid_request")?;
    let _guard = match req.op.as_str() {
        "list" | "config" | "preview" | "status" => None,
        "enable" | "disable" | "access" | "grant" | "revoke" | "commit" | "stage" => Some(config::lock(root)?),
        _ => return Err("use_serve".into()),
    };
    Host::open(root)?.dispatch(req).await
}

fn reply(id: u64, result: Result<Value>) {
    let frame = match result {
        Ok(v) => json!({"id":id,"result":v}),
        Err(e) => json!({"id":id,"error":e}),
    };
    println!("{}", frame)
}

pub async fn serve(root: &Path, local: bool, daemon: bool) -> Result<()> {
    let _guard = config::lock(root)?;
    let host = Rc::new(Host::open(root)?);
    LocalSet::new().run_until(session(host, local, daemon)).await
}

async fn session(host: Rc<Host>, local: bool, daemon: bool) -> Result<()> {
    let mut server = if local {
        Some(local::Server::new(&host.root)?)
    } else {
        None
    };
    let (shutdown, mut closed) = tokio::sync::mpsc::channel(1);
    let mut tasks = JoinSet::new();
    for (id, _) in Config::load(&host.root)?.nodes().filter(|(_, v)| v["enabled"] == true) {
        if host.installed(id).is_ok_and(|m| m.mode == "resident") {
            let req = Request {
                op: "start".into(),
                plugin: id.clone(),
                ..Default::default()
            };
            let h = host.clone();
            tasks.spawn_local(async move {
                if let Err(e) = h.dispatch(req).await {
                    eprintln!("startup: {e}")
                }
            });
        }
    }
    tokio::task::yield_now().await;
    let exit = tokio::select! {
        result=accept(&host,&mut tasks), if !daemon=>result,
        result=local::listen(server.as_mut(),host.clone(),shutdown.clone()),if server.is_some()=>result.map(|_|None),
        _=closed.recv()=>Ok(None),
    };
    drop(server);
    // Never re-read potentially broken configuration to stop an already owned child.
    let mut cleanup = JoinSet::new();
    for (id, slot) in host.slots.borrow().iter() {
        slot.cancel();
        let slot = slot.clone();
        let req = Request {
            op: "stop".into(),
            plugin: id.clone(),
            ..Default::default()
        };
        let root = host.root.clone();
        cleanup.spawn_local(async move { slot.execute(&root, Err("shutdown".into()), &req).await });
    }
    let mut failed = false;
    while let Some(res) = cleanup.join_next().await {
        failed |= !matches!(res, Ok(Ok(_)))
    }
    while let Some(res) = tasks.join_next().await {
        failed |= res.is_err()
    }
    let result = if failed {
        Err("cleanup_failed".into())
    } else {
        Ok(json!({"exited":true}))
    };
    if let Some(id) = exit? {
        reply(id, result.clone())
    }
    result.map(drop)
}

async fn accept(host: &Rc<Host>, tasks: &mut JoinSet<()>) -> Result<Option<u64>> {
    let mut input = BufReader::new(io::stdin());
    let mut buf = Vec::new();
    loop {
        tokio::select! {
            read = frame(&mut input, &mut buf) => if !read? {return Ok(None)},
            _ = tokio::time::sleep(std::time::Duration::from_secs(1)), if !host.slots.borrow().is_empty() => {
                for slot in host.slots.borrow().values() {slot.reap();}
                continue;
            }
        }
        let req = serde_json::from_slice::<Request>(&buf);
        buf.clear();
        let Ok(req) = req else {
            reply(0, Err("invalid_request".into()));
            continue;
        };
        if req.op == "exit" {
            return Ok(Some(req.id));
        }
        while let Some(result) = tasks.try_join_next() {
            result.map_err(|_| "task_failed")?;
        }
        if tasks.len() >= 128 {
            reply(req.id, Err("busy".into()));
            continue;
        }
        let h = host.clone();
        tasks.spawn_local(async move { reply(req.id, h.dispatch(req).await) });
        tokio::task::yield_now().await;
    }
}
