#![cfg_attr(windows, windows_subsystem = "windows")]

mod router;
use libloading::Library;
use plughelm_protocol::{ACTION, EXIT, HELLO, Reply, START, WAIT, catalog, serve};
use std::{
    collections::BTreeMap,
    fs::{File, TryLockError},
    io,
    path::Path,
    process,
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

fn finish(apps: &mut BTreeMap<String, Instance>) -> Reply {
    router::close();
    let mut failed = false;
    for (_, app) in std::mem::take(apps) {
        if invoke(app.entry, 3, "").is_err() {
            // Never unload code with outstanding callbacks.
            std::mem::forget(app.module);
            failed = true;
        }
    }
    if failed {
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
    let mut apps = BTreeMap::new();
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
            if apps.contains_key(&pkg.id) {
                return Err("already_running");
            }
            pkg.verify_for_load(&root)?;
            let instance = Instance::start(pkg).inspect_err(|_| router::failed(pkg.clone()))?;
            apps.insert(pkg.id.clone(), instance);
            Ok(String::new())
        }
        ACTION => router::action(data),
        WAIT => router::wait(),
        EXIT => finish(&mut apps).and_then(|_| router::take_revisions()),
        _ => Err("unsupported"),
    });
    finish(&mut apps).map_err(io::Error::other)?;
    result
}
