//! Optional user-facing transport. Never accept access policy changes from a socket.
use super::{Config, Host, Manifest, Request, Result, config, discovery, frame};
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    rc::Rc,
};
use tokio::{
    io::{AsyncWriteExt, BufReader},
    sync::mpsc,
    task::JoinSet,
    time::{Duration, timeout},
};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(super) use windows::Server;
#[cfg(windows)]
use windows::{Channel, identity};
#[cfg(unix)]
mod unix;
#[cfg(unix)]
pub(super) use unix::Server;
#[cfg(unix)]
use unix::{Channel, identity};

fn permitted_op(op: &str) -> bool {
    matches!(
        op,
        "list"
            | "info"
            | "status"
            | "config"
            | "preview"
            | "enable"
            | "disable"
            | "start"
            | "stop"
            | "idle"
            | "restart"
            | "reload"
            | "call"
            | "stage"
            | "commit"
            | "refresh"
            | "exit"
    )
}
pub(super) fn access(root: &Path, req: &Request, manifest: Result<Manifest>) -> Result<Value> {
    let before = Config::load(root)?.node(&req.plugin)?;
    if req.revision != Some(config::revision(&before)) {
        return Err("conflict".into());
    }
    let mut node = before.clone();
    if req.patch.is_empty() {
        node.as_object_mut().unwrap().remove("access");
    } else {
        for (op, targets) in &req.patch {
            if !permitted_op(op)
                || !targets.as_array().is_some_and(|a| {
                    a.iter().all(|t| {
                        t.as_str()
                            .is_some_and(|s| s == "*" || s.split('/').all(discovery::valid))
                    })
                })
            {
                return Err("invalid_access".into());
            }
        }
        let entry = manifest?.executable()?;
        node["access"] = json!({"entry":entry.strip_prefix(root).map_err(|_|"invalid_entry")?,"allow":req.patch});
    }
    config::save(root, &req.plugin, &before, node)
}

fn authorize(host: &Host, path: &Path, req: &Request) -> Result<()> {
    if !permitted_op(&req.op) || (req.op == "call" && req.plugin.is_empty()) {
        return Err("denied".into());
    }
    let cfg = Config::load(&host.root)?;
    let mut items = cfg.nodes().filter(|(_, n)| {
        n["enabled"] == true && n["access"]["entry"].as_str().is_some_and(|p| host.root.join(p) == path)
    });
    let (id, node) = items.next().ok_or("denied")?;
    if items.next().is_some() || host.installed(id)?.executable()? != path {
        return Err("denied".into());
    }
    if req.op == "idle" && id != &req.plugin {
        return Err("denied".into());
    }
    let allowed = node["access"]["allow"][&req.op].as_array().ok_or("denied")?;
    let matches = |target: &str| allowed.iter().any(|v| v == "*" || v == target);
    let target = &req.plugin;
    let granted = match req.op.as_str() {
        "call" => {
            discovery::valid(target) && discovery::valid(&req.command) && matches(&format!("{target}/{}", req.command))
        }
        "list" | "info" | "refresh" | "exit" => matches("*"),
        "stage" | "commit" | "preview" => {
            matches(target) || (!req.patch.is_empty() && req.patch.keys().all(|k| matches(&format!("{target}/{k}"))))
        }
        _ => matches(target),
    };
    if granted { Ok(()) } else { Err("denied".into()) }
}

async fn handle(host: Rc<Host>, mut io: Channel, shutdown: mpsc::Sender<()>) -> Result<()> {
    let mut buf = Vec::new();
    if !timeout(Duration::from_secs(3), frame(&mut BufReader::new(&mut io), &mut buf))
        .await
        .map_err(|_| "timeout")??
    {
        return Ok(());
    }
    let req: Request = serde_json::from_slice(&buf).map_err(|_| "invalid_request")?;
    let id = req.id;
    let exit = req.op == "exit";
    let auth = identity(&io).and_then(|path: PathBuf| authorize(&host, &path, &req));
    let idle = req.op == "idle" && auth.is_ok();
    let result = if idle {
        Ok(json!({"accepted":true}))
    } else {
        match auth {
            Err(e) => Err(e),
            Ok(()) if exit => Ok(json!({"closing":true})),
            Ok(()) => {
                let intent = matches!(req.op.as_str(), "enable" | "disable");
                host.dispatch(req.clone()).await.map(|value| {
                    if intent {
                        json!({"enabled":value["enabled"],"revision":value["revision"]})
                    } else {
                        value
                    }
                })
            }
        }
    };
    let close = exit && result.is_ok();
    let mut out = match result {
        Ok(v) => json!({"id":id,"result":v}),
        Err(e) => json!({"id":id,"error":e}),
    }
    .to_string();
    out.push('\n');
    timeout(Duration::from_secs(3), io.write_all(out.as_bytes()))
        .await
        .map_err(|_| "write_timeout")?
        .map_err(|_| "write")?;
    if idle {
        host.dispatch(req).await?;
    }
    if close {
        shutdown.send(()).await.map_err(|_| "closed")?
    }
    Ok(())
}

pub(super) async fn listen(server: Option<&mut Server>, host: Rc<Host>, shutdown: mpsc::Sender<()>) -> Result<()> {
    let server = server.ok_or("local_disabled")?;
    let mut tasks = JoinSet::new();
    let mut reap = tokio::time::interval(Duration::from_secs(1));
    loop {
        tokio::select! {
            _=reap.tick()=>{for slot in host.slots.borrow().values(){slot.reap();}}
            channel=server.accept(),if tasks.len()<32=>{
                tasks.spawn_local(handle(host.clone(),channel.map_err(|_|"local_accept")?,shutdown.clone()));
            }
            Some(result)=tasks.join_next(), if !tasks.is_empty()=>{
                if let Err(e)=result.map_err(|_|"local_task")? {eprintln!("local: {e}");}
            }
        }
    }
}
