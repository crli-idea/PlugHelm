#![cfg_attr(windows, windows_subsystem = "windows")]

mod probe;

use plughelm_protocol::{
    ACTION, EXIT, LIST, PROBE, Reply, START, WAIT,
    catalog::{self, Package},
    serve,
};
use probe::Runtime;
use std::{io, path::Path};

fn start(root: &Path, packages: &mut [Package], standalone: bool) -> io::Result<Option<Runtime>> {
    let mut candidates: Vec<_> = packages.iter_mut().filter(|p| p.entry.is_some()).collect();
    if standalone {
        candidates.sort_by_key(|p| !p.grant.access.contains("exit"));
        if !candidates
            .first()
            .is_some_and(|p| p.grant.access.contains("exit"))
        {
            return Err(io::Error::other("no_exit_provider"));
        }
    } else if candidates.is_empty() {
        return Ok(None);
    }
    let mut rt = Runtime::spawn(root)?;
    let mut can_run = !standalone;
    for app in candidates {
        let exit = app.grant.access.contains("exit");
        if !can_run && !exit {
            break;
        }
        match rt.call(START, &app.ticket()) {
            Ok(_) => {
                app.status = "ready";
                can_run |= exit;
            }
            Err(code @ ("already_running" | "session_lock" | "runtime_unavailable")) => {
                let _ = rt.finish();
                return Err(io::Error::other(code));
            }
            Err(_) => app.inactive("failed"),
        }
    }
    if !can_run {
        rt.finish().map_err(io::Error::other)?;
        return Err(io::Error::other("no_ready_exit_provider"));
    }
    Ok(Some(rt))
}

fn main() -> io::Result<()> {
    let root = catalog::root()?;
    let standalone = std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--run"));
    let mut packages = catalog::scan(&root);
    let mut runtime = match &mut packages {
        Ok(apps) => start(&root, apps, standalone)?,
        Err(code) if standalone => return Err(io::Error::other(*code)),
        Err(_) => None,
    };
    if standalone {
        let mut rt = runtime.unwrap();
        let mut reply = rt.call(WAIT, "");
        while reply.as_deref() == Ok("wait") {
            reply = rt.call(WAIT, "");
        }
        rt.finish().map_err(io::Error::other)?;
        return reply.map(|_| ()).map_err(io::Error::other);
    }
    let result = serve(|op, data| -> Reply {
        match op {
            EXIT => {
                if let Some(mut rt) = runtime.take() {
                    rt.finish()?;
                }
                Ok(String::new())
            }
            PROBE => match runtime.as_mut() {
                Some(rt) => rt.pid(),
                None => Runtime::spawn(&root)
                    .map_err(|_| "runtime_unavailable")?
                    .finish(),
            },
            LIST => {
                let apps = packages.as_mut().map_err(|e| *e)?;
                if let Some(rt) = &mut runtime {
                    if rt.pid().is_ok() {
                        return rt.call(LIST, "");
                    }
                    for app in apps.iter_mut().filter(|p| p.status == "ready") {
                        app.inactive("failed");
                    }
                }
                catalog::encode(&catalog::listing(&root, apps)?)
            }
            ACTION => runtime.as_mut().ok_or("not_authorized")?.call(op, data),
            _ => Err("unsupported"),
        }
    });
    if let Some(mut rt) = runtime {
        rt.finish().map_err(io::Error::other)?;
    }
    result
}
