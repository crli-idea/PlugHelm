#![cfg_attr(windows, windows_subsystem = "windows")]

mod instances;
mod router;
use libloading::Library;
use plughelm_protocol::{
    ACTION, EXIT, HELLO, LIST, Reply, START, WAIT, catalog, diagnostic, serve,
};
use std::{
    fs::{File, TryLockError},
    io,
    path::Path,
    process,
    sync::Mutex,
};

type Entry = unsafe extern "C" fn(u32, *const u8, usize) -> i32;
const LEASE: &str = ".plughelm.lock";
struct Instance {
    _module: Library,
    token: u64,
    busy: Mutex<()>,
    entry: Entry,
}

impl Instance {
    /// 重新核对包后加载入口，绑定实例上下文并启动。
    fn start(package: &catalog::Package) -> Result<Self, &'static str> {
        let path = package.entry.as_ref().ok_or("missing")?;
        let root = catalog::root().map_err(|_| "invalid_location")?;
        let mut dir = root.clone();
        for part in package
            .data
            .strip_prefix(&root)
            .map_err(|_| "invalid_location")?
        {
            dir.push(part);
            if !dir.exists() {
                std::fs::create_dir(&dir).map_err(|_| "invalid_location")?;
            }
            if dir.canonicalize().ok().as_ref() != Some(&dir) {
                return Err("invalid_location");
            }
        }
        let program = path
            .parent()
            .and_then(Path::to_str)
            .ok_or("invalid_location")?;
        let data = format!("{}\0{program}", dir.to_str().ok_or("invalid_location")?);
        package.verify_for_load()?;
        let module = unsafe { Library::new(path) }.map_err(|_| "load_failed")?;
        let entry = unsafe {
            *module
                .get::<Entry>(b"plughelm_v1\0")
                .map_err(|_| "invalid_abi")?
        };
        let ctx = router::Context::new(&package.id);
        if package.context {
            ctx.bind(entry)?;
        }
        invoke(entry, 1, &data)?;
        Ok(Self {
            _module: module,
            entry,
            token: ctx.token,
            busy: Mutex::new(()),
        })
    }
}

/// 通过统一入口调用模块，把返回码转换成运行时结果。
fn invoke(entry: Entry, op: u32, s: &str) -> Reply {
    if unsafe { entry(op, s.as_ptr(), s.len()) } == 0 {
        Ok(String::new())
    } else {
        Err("app_failed")
    }
}

// Never unlink a lock file: another process may already be holding the same file.
/// 由实际执行模块的进程持有会话锁，避免管理端断开后出现第二个运行实例。
fn claim(root: &Path) -> Result<File, &'static str> {
    let lease = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(LEASE))
        .map_err(|_| "session_lock")?;
    lease.try_lock().map_err(|e| match e {
        TryLockError::WouldBlock => "already_running",
        TryLockError::Error(_) => "session_lock",
    })?;
    Ok(lease)
}

/// 完成握手并处理管理命令，在会话结束时清理已加载的模块。
fn main() -> io::Result<()> {
    let mut ready = false;
    let root = catalog::root()?;
    diagnostic::write(&root, "runtime", "start", &format!("pid={}", process::id()));
    let mut session = None;
    let result = serve(|op, data| match op {
        HELLO if !ready => {
            ready = true;
            diagnostic::write(&root, "runtime", "handshake", "ok");
            Ok(process::id().to_string())
        }
        HELLO => Err("already_ready"),
        _ if !ready => Err("not_ready"),
        START => {
            if session.is_none() {
                session = Some((claim(&root)?, catalog::discover_packages(&root)?));
            }
            let (_, packages) = session.as_ref().unwrap();
            let pkg = packages
                .iter()
                .find(|p| p.entry.is_some() && p.id == data)
                .ok_or("missing")?;
            instances::start(pkg)
        }
        LIST => instances::list(),
        ACTION => router::action(data),
        WAIT => router::wait(),
        EXIT => instances::finish(),
        _ => Err("unsupported"),
    });
    let cleanup = instances::finish();
    diagnostic::write(
        &root,
        "runtime",
        "stop",
        &format!("protocol={result:?} cleanup={cleanup:?}"),
    );
    cleanup.map_err(io::Error::other)?;
    result
}
