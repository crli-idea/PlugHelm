#![cfg_attr(windows, windows_subsystem = "windows")]

mod router;
use libloading::Library;
use plughelm_protocol::{ACTION, EXIT, HELLO, LIST, Reply, START, WAIT, catalog, serve};
use std::{
    collections::BTreeMap,
    fs::{File, TryLockError},
    io,
    path::Path,
    process,
    sync::Mutex,
};

type Entry = unsafe extern "C" fn(u32, *const u8, usize) -> i32;
struct Instance {
    module: Library,
    entry: Entry,
}

impl Instance {
    fn start(package: &catalog::Package) -> Result<Self, &'static str> {
        let path = package.entry.as_ref().ok_or("not_authorized")?;
        let home = path
            .parent()
            .and_then(Path::parent)
            .ok_or("invalid_location")?;
        let data = home.join("data");
        if data.try_exists().map_err(|_| "invalid_location")?
            && data.canonicalize().ok().as_ref() != Some(&data)
        {
            return Err("invalid_location");
        }
        let data = data.to_str().ok_or("invalid_location")?;
        // Only the Runtime loads a module, after the independent local grant check.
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
        invoke(entry, 1, data)?;
        ctx.publish(package.clone(), entry);
        Ok(Self { module, entry })
    }
}

fn invoke(entry: Entry, op: u32, s: &str) -> Reply {
    if unsafe { entry(op, s.as_ptr(), s.len()) } == 0 {
        Ok(String::new())
    } else {
        Err("app_failed")
    }
}

// One owner for native handles. A failed STOP is quarantined until process exit.
#[derive(Default)]
struct Instances {
    running: BTreeMap<String, Instance>,
    blocked: std::collections::BTreeSet<String>,
}
static INSTANCES: std::sync::LazyLock<Mutex<Instances>> =
    std::sync::LazyLock::new(Default::default);
impl Instances {
    fn start(&mut self, root: &Path, pkg: &catalog::Package) -> Reply {
        if self.running.contains_key(&pkg.id) || self.blocked.contains(&pkg.id) {
            return Err("already_running");
        }
        pkg.verify_for_load(root)?;
        let instance = Instance::start(pkg).inspect_err(|_| router::failed(pkg.clone()))?;
        self.running.insert(pkg.id.clone(), instance);
        Ok(String::new())
    }
    fn stop(&mut self, id: &str) -> Reply {
        if self.blocked.contains(id) {
            return Err("cleanup_failed");
        }
        if let Some(instance) = self.running.remove(id)
            && invoke(instance.entry, 3, "").is_err()
        {
            std::mem::forget(instance.module);
            self.blocked.insert(id.to_owned());
            return Err("cleanup_failed");
        }
        Ok(String::new())
    }
}

fn lifecycle(token: u64, caller: &catalog::Package, id: &str, start: Option<bool>) -> Reply {
    let mut instances = INSTANCES.try_lock().map_err(|_| "busy")?;
    router::ensure_idle(token)?;
    let root = catalog::root().map_err(|_| "catalog_io")?;
    let apps = catalog::discover_packages(&root)?;
    if !instances.running.contains_key(&caller.id)
        || !apps
            .iter()
            .any(|p| p.entry == caller.entry && p.ticket() == caller.ticket())
    {
        return Err("not_authorized");
    }
    caller.verify_for_load(&root)?;
    let Some(start) = start else {
        return catalog::scope(&root, caller, id);
    };
    let path = caller.grant.targets.get(id).ok_or("not_authorized")?;
    let pkg = apps
        .iter()
        .find(|p| p.id == id && p.entry.is_some())
        .ok_or("not_authorized")?;
    let folder = root.join("plugins").join(path).join("app");
    if pkg.entry.as_deref().and_then(Path::parent) != Some(&folder) {
        return Err("not_authorized");
    }
    if start {
        instances.start(&root, pkg)
    } else {
        pkg.verify_for_load(&root)?;
        router::detach(id)?;
        instances.stop(id)
    }
}

fn finish() -> Reply {
    let mut apps = INSTANCES.lock().unwrap();
    router::close();
    for id in apps.running.keys().cloned().collect::<Vec<_>>() {
        let _ = apps.stop(&id);
    }
    if !apps.blocked.is_empty() {
        Err("cleanup_failed")
    } else {
        Ok(String::new())
    }
}

// Own the lease in the process that still runs App code if Manager disconnects.
// Never unlink a lock file: another process may already be holding the same file.
fn claim(root: &Path) -> Result<File, &'static str> {
    let lease = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(".plughelm.lock"))
        .map_err(|_| "session_lock")?;
    lease.try_lock().map_err(|e| match e {
        TryLockError::WouldBlock => "already_running",
        TryLockError::Error(_) => "session_lock",
    })?;
    Ok(lease)
}

fn main() -> io::Result<()> {
    let mut ready = false;
    let root = catalog::root()?;
    let mut session = None;
    let result = serve(|op, data| match op {
        HELLO if !ready => {
            ready = true;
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
                .find(|app| app.entry.is_some() && app.ticket() == data)
                .ok_or("not_authorized")?;
            INSTANCES.lock().unwrap().start(&root, pkg)
        }
        LIST => router::list(),
        ACTION => router::action(data),
        WAIT => router::wait(),
        EXIT => finish(),
        _ => Err("unsupported"),
    });
    finish().map_err(io::Error::other)?;
    result
}
