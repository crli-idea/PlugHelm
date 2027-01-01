#![cfg_attr(windows, windows_subsystem = "windows")]

mod probe;

use plughelm_protocol::{
    ACTION, EXIT, LIST, PROBE, Reply, START, WAIT,
    catalog::{self, Package},
    diagnostic,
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
            Ok(_) => {
                diagnostic::record("manager", "plugin_started", format!("id={}", app.id));
                ready = true;
            }
            Err(code @ ("already_running" | "session_lock" | "runtime_unavailable")) => {
                diagnostic::record(
                    "manager",
                    "plugin_start_blocked",
                    format!("id={} error={code}", app.id),
                );
                let _ = rt.finish();
                return Err(io::Error::other(code));
            }
            Err(code) => {
                diagnostic::record(
                    "manager",
                    "plugin_start_failed",
                    format!("id={} error={code}", app.id),
                );
            } // The Runtime reports each failed module through LIST.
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

/// 比较旧快照并仅提交完整的新清单。锁覆盖复核与替换，避免并发写丢失。
fn commit(root: &Path) -> io::Result<()> {
    use std::io::{Read, Write};
    #[derive(serde::Deserialize)]
    struct Change {
        expected: String,
        next: String,
    }
    let change: Change = serde_json::from_reader(io::stdin().take(16 * 1024 * 1024))?;
    let dir = root.join("data");
    if !dir.exists() {
        std::fs::create_dir(&dir)?;
    }
    if dir.canonicalize()? != dir || change.next.len() > 4194304 {
        return Err(io::Error::other("invalid_location"));
    }
    let lock = std::fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(".tree.lock"))?;
    lock.try_lock().map_err(io::Error::other)?;
    if catalog::read_tree(root).map_err(io::Error::other)? != change.expected {
        return Err(io::Error::other("tree_changed"));
    }
    let packages = catalog::parse(root, &change.next).map_err(io::Error::other)?;
    if packages
        .iter()
        .any(|p| matches!(p.status, "duplicate" | "invalid"))
    {
        return Err(io::Error::other("invalid_tree"));
    }
    let temp = dir.join(format!(".{}.pending", std::process::id()));
    let mut f = std::fs::File::create_new(&temp)?;
    let result = f
        .write_all(change.next.as_bytes())
        .and_then(|_| f.sync_all());
    drop(f);
    let result = result.and_then(|_| std::fs::rename(&temp, dir.join("plugin.yml")));
    if result.is_err() {
        let _ = std::fs::remove_file(temp);
    }
    result
}

/// 从程序目录发现包，按运行模式等待退出或转发请求，最后收回 Runtime。
fn run(root: &Path) -> io::Result<()> {
    if std::env::args_os().skip(1).eq(["--commit-tree"]) {
        return commit(root);
    }
    let standalone = standalone()?;
    diagnostic::record("manager", "start", format!("standalone={standalone}"));
    let packages = catalog::discover_packages(root).map_err(io::Error::other)?;
    let mut runtime = start(root, &packages, standalone)?;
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
                None => Runtime::spawn(root, standalone)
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
                catalog::listing(&mut catalog::discover_packages(root)?, |id| {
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

/// Resolve the installation root, record the final session result, and expose the process exit code.
fn main() -> io::Result<()> {
    let root = catalog::root()?;
    let result = run(&root);
    match &result {
        Ok(()) => diagnostic::record("manager", "stop", "ok"),
        Err(error) => diagnostic::record("manager", "stop", format!("error={error}")),
    }
    result
}
