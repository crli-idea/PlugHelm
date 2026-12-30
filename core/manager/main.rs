#![cfg_attr(windows, windows_subsystem = "windows")]

mod probe;

use plughelm_protocol::{
    ACTION, EXIT, LIST, PROBE, Reply, START, WAIT,
    catalog::{self, Package},
    serve,
};
use probe::Runtime;
use std::{io, path::Path};

fn start(root: &Path, packages: &[Package], standalone: bool) -> io::Result<Option<Runtime>> {
    let mut candidates = packages.iter().filter(|p| p.entry.is_some()).peekable();
    if candidates.peek().is_none() {
        return Ok(None);
    }
    let mut rt = Runtime::spawn(root)?;
    let mut ready = false;
    for app in candidates {
        match rt.call(START, &app.id) {
            Ok(_) => ready = true,
            Err(code @ ("already_running" | "session_lock" | "runtime_unavailable")) => {
                let _ = rt.finish();
                return Err(io::Error::other(code));
            }
            Err(_) => {} // The Runtime reports each failed module through LIST.
        }
    }
    if standalone && !ready {
        rt.finish().map_err(io::Error::other)?;
        return Err(io::Error::other("no_ready_apps"));
    }
    Ok(Some(rt))
}

fn main() -> io::Result<()> {
    let root = catalog::root()?;
    let standalone = std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--run"));
    let packages = catalog::discover_packages(&root).map_err(io::Error::other)?;
    let mut runtime = start(&root, &packages, standalone)?;
    if standalone {
        let Some(mut rt) = runtime else {
            return Ok(());
        };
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
                if let Some(rt) = &mut runtime
                    && rt.pid().is_ok()
                {
                    return rt.call(LIST, "");
                }
                // Without a live Runtime, the launch snapshot is only evidence of a lost session.
                catalog::listing(&root, |id| {
                    packages
                        .iter()
                        .find(|p| p.id == id && p.entry.is_some())
                        .map(|p| (p, "failed"))
                })
            }
            ACTION => runtime.as_mut().ok_or("unavailable")?.call(op, data),
            _ => Err("unsupported"),
        }
    });
    if let Some(mut rt) = runtime {
        rt.finish().map_err(io::Error::other)?;
    }
    result
}
