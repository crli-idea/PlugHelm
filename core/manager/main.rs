#![cfg_attr(windows, windows_subsystem = "windows")]

mod probe;

use plughelm_protocol::{
    ACTION, EXIT, LIST, PROBE, Reply, START, WAIT,
    catalog::{self, Package},
    serve,
};
use probe::Runtime;
use std::{io, path::Path};

/// 只在存在有效入口时创建共享 Runtime，逐个启动候选实例。
fn start(root: &Path, packages: &[Package], standalone: bool) -> io::Result<Option<Runtime>> {
    let mut candidates = packages.iter().filter(|p| p.entry.is_some()).peekable();
    if candidates.peek().is_none() {
        return Ok(None);
    }
    let mut rt = Runtime::spawn(root, standalone)?;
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

/// 已发布的 Windows 控制端用双向管道启动且不传参数，普通桌面启动没有这对管道。
#[cfg(windows)]
fn has_control_pipes() -> bool {
    use std::os::windows::io::{AsRawHandle, RawHandle};
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileType(handle: RawHandle) -> u32;
    }
    const FILE_TYPE_PIPE: u32 = 3;
    [io::stdin().as_raw_handle(), io::stdout().as_raw_handle()]
        .into_iter()
        .all(|handle| unsafe { GetFileType(handle) } == FILE_TYPE_PIPE)
}

/// 默认常驻；显式控制端通过标准输入输出收发协议帧。
fn standalone() -> io::Result<bool> {
    let mut args = std::env::args_os().skip(1);
    match (args.next(), args.next()) {
        #[cfg(windows)]
        (None, None) if has_control_pipes() => Ok(false),
        (None, None) => Ok(true),
        (Some(arg), None) if arg == "--run" => Ok(true),
        (Some(arg), None) if arg == "--stdio" => Ok(false),
        _ => Err(io::Error::other("usage: plughelm [--run | --stdio]")),
    }
}

/// 从程序目录发现包，按运行模式等待退出或转发请求，最后收回 Runtime。
fn main() -> io::Result<()> {
    let root = catalog::root()?;
    let standalone = standalone()?;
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
                None => Runtime::spawn(&root, standalone)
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
                catalog::listing(&mut catalog::discover_packages(&root)?, |id| {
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
