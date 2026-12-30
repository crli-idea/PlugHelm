//! Public native callback. Tokens identify a live instance, never an App-supplied ID.
use super::{Entry, invoke};
use plughelm_protocol::{
    ACTION, EXIT, LIST, PROBE, Reply,
    catalog::{self, Package},
};
use std::{
    collections::BTreeMap,
    hash::{BuildHasher, RandomState},
    sync::{
        Mutex, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

// Instance-only request; the Manager pipe never carries provider data.
const QUERY: u8 = 9;
const REVISE: u8 = 10;
static QUEUE: Mutex<Vec<plughelm_protocol::Revision>> = Mutex::new(Vec::new());
pub fn take_revisions() -> Reply {
    let changes = std::mem::take(&mut *QUEUE.lock().unwrap());
    if changes.is_empty() {
        return Ok(String::new());
    }
    serde_json::to_string(&changes).map_err(|_| "catalog_io")
}

#[repr(C)]
struct Query {
    name: *const u8,
    length: usize,
    output: *mut u8,
    capacity: usize,
    written: *mut usize,
}

type Request = unsafe extern "C" fn(u64, u32, *const u8, usize, *mut u8, usize) -> isize;
#[repr(C)]
pub struct Context {
    token: u64,
    request: Request,
}
struct Route {
    token: u64,
    entry: Entry,
    busy: Mutex<()>,
}
struct Registry {
    apps: Vec<Package>,
    routes: BTreeMap<String, Route>,
}
static LIVE: RwLock<Registry> = RwLock::new(Registry {
    apps: Vec::new(),
    routes: BTreeMap::new(),
});
static EXITING: AtomicBool = AtomicBool::new(false);
static CLOSED: AtomicBool = AtomicBool::new(false);

impl Context {
    pub fn new(id: &str) -> Self {
        Self {
            token: RandomState::new().hash_one(id),
            request,
        }
    }
    pub fn bind(&self, entry: Entry) -> Result<(), &'static str> {
        let rc = unsafe { entry(4, std::ptr::from_ref(self).cast(), size_of::<Self>()) };
        if rc == 0 {
            Ok(())
        } else {
            Err("context_failed")
        }
    }
    pub fn publish(self, mut app: Package, entry: Entry) {
        let mut registry = LIVE.write().unwrap();
        app.status = "ready";
        registry.routes.insert(
            app.id.clone(),
            Route {
                token: self.token,
                entry,
                busy: Mutex::new(()),
            },
        );
        registry.apps.push(app);
    }
}
pub fn failed(mut app: Package) {
    app.inactive("failed");
    // Keep failures visible but never give them a route.
    LIVE.write().unwrap().apps.push(app);
}
pub fn close() {
    CLOSED.store(true, Ordering::Release);
    let mut r = LIVE.write().unwrap();
    r.routes.clear();
    r.apps.clear();
}
pub fn wait() -> Reply {
    if !EXITING.load(Ordering::Acquire) {
        std::thread::park_timeout(Duration::from_secs(1));
    }
    Ok(if EXITING.load(Ordering::Acquire) {
        "exit"
    } else {
        "wait"
    }
    .into())
}

impl Registry {
    fn route(&self, id: &str) -> Option<(&Package, &Route)> {
        Some((
            self.apps
                .iter()
                .find(|p| p.status == "ready" && p.id == id)?,
            self.routes.get(id)?,
        ))
    }
    fn list(&self, caller: &Package) -> Reply {
        let grant = &caller.grant;
        let mut apps = catalog::listing(&catalog::root().map_err(|_| "catalog_io")?, &self.apps)?;
        for app in &mut apps {
            let call = grant.access.contains("call");
            app.actions
                .retain(|key, _| call && grant.calls.contains(&format!("{}/{key}", app.id)));
            app.provides
                .retain(|key, _| call && grant.bindings.get(key) == Some(&app.id));
        }
        catalog::encode(&apps)
    }
    fn query(&self, caller: &Package, data: &str) -> Reply {
        let name = data.strip_prefix('@').ok_or("not_authorized")?;
        let id = caller.grant.bindings.get(name).ok_or("not_authorized")?;
        let (target, route) = self.route(id).ok_or("unavailable")?;
        if !target.queries.contains(name) {
            return Err("unavailable");
        }
        let _guard = route.busy.try_lock().map_err(|_| "busy")?;
        let mut bytes = vec![0; 65536];
        let mut written = usize::MAX;
        let query = Query {
            name: name.as_ptr(),
            length: name.len(),
            output: bytes.as_mut_ptr(),
            capacity: bytes.len(),
            written: &mut written,
        };
        let rc = unsafe { (route.entry)(5, std::ptr::from_ref(&query).cast(), size_of::<Query>()) };
        if rc != 0 || written > bytes.len() {
            return Err("app_failed");
        }
        bytes.truncate(written);
        String::from_utf8(bytes).map_err(|_| "app_failed")
    }

    fn action(&self, caller: Option<&Package>, data: &str) -> Reply {
        let (id, key) = if let Some(cap) = data.strip_prefix('@') {
            let id = caller
                .and_then(|p| p.grant.bindings.get(cap))
                .ok_or("not_authorized")?;
            let key = self
                .route(id)
                .and_then(|(p, _)| p.provides.get(cap))
                .ok_or("unavailable")?;
            (id.as_str(), key.as_str())
        } else {
            if caller.is_some_and(|p| !p.grant.calls.contains(data)) {
                return Err("not_authorized");
            }
            data.split_once('/').ok_or("invalid_action")?
        };
        let (target, route) = self.route(id).ok_or("missing")?;
        if !target.actions.contains_key(key) {
            return Err("not_authorized");
        }
        let _guard = route.busy.try_lock().map_err(|_| "busy")?;
        // A synchronous cycle must revisit a busy target; never wait on its lock.
        invoke(route.entry, 2, key)
    }
    fn request(&self, token: u64, op: u8, data: &str) -> Reply {
        let (id, _) = self
            .routes
            .iter()
            .find(|(_, r)| r.token == token)
            .ok_or("stopped")?;
        let (caller, _) = self.route(id).ok_or("stopped")?;
        let access = &caller.grant.access;
        match op {
            REVISE if access.contains("revise") => {
                let change: plughelm_protocol::Change =
                    serde_json::from_str(data).map_err(|_| "invalid_action")?;
                if change.id == caller.id
                    || !caller.grant.targets.contains_key(&change.id)
                    || !catalog::key(&change.id)
                    || !change.id.contains('.')
                    || !matches!(
                        change.operation.as_str(),
                        "replace" | "rollback" | "remove" | "status"
                    )
                {
                    return Err("not_authorized");
                }
                let root = catalog::root().map_err(|_| "catalog_io")?;
                let cache = root.join(".revisions").join(&change.id);
                if change.operation == "status" {
                    let f = cache.join("result");
                    if !f.exists() {
                        return Ok(String::new());
                    }
                    if f.canonicalize().ok().as_ref() != Some(&f)
                        || !f.metadata().is_ok_and(|m| m.len() <= 16)
                    {
                        return Err("catalog_io");
                    }
                    let value = std::fs::read_to_string(f).map_err(|_| "catalog_io")?;
                    return match value.as_str() {
                        "ready" | "trial" | "restored" | "failed" | "applied" | "rejected" => {
                            Ok(value)
                        }
                        _ => Err("catalog_io"),
                    };
                }
                if change.operation == "rollback" {
                    let backup = cache.join("previous");
                    if backup.canonicalize().ok().as_ref() != Some(&backup) {
                        return Err("unavailable");
                    }
                    catalog::revision(&root, &backup, &change.id)?;
                }
                if change.operation == "replace" {
                    let home = caller
                        .entry
                        .as_ref()
                        .and_then(|e| e.parent())
                        .and_then(|a| a.parent())
                        .ok_or("not_authorized")?;
                    let stage = home.join("data").join("outbox").join(&change.id);
                    if stage.canonicalize().ok().as_ref() != Some(&stage) {
                        return Err("not_authorized");
                    }
                    catalog::revision(
                        &catalog::root().map_err(|_| "catalog_io")?,
                        &stage,
                        &change.id,
                    )?;
                }
                let mut queue = QUEUE.lock().unwrap();
                if queue.len() >= 32 || queue.iter().any(|x| x.change.id == change.id) {
                    return Err("busy");
                }
                queue.push(plughelm_protocol::Revision {
                    caller: caller.ticket(),
                    change,
                });
                if !serde_json::to_vec(&*queue).is_ok_and(|v| v.len() <= 65536) {
                    queue.pop();
                    return Err("catalog_too_large");
                }
                Ok(String::new())
            }
            LIST if access.contains("list") => self.list(caller),
            PROBE if access.contains("probe") => Ok(std::process::id().to_string()),
            QUERY if access.contains("call") => self.query(caller, data),
            ACTION if access.contains("call") => self.action(Some(caller), data),
            EXIT if access.contains("exit")
                && std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--run")) =>
            {
                EXITING.store(true, Ordering::Release);
                Ok(String::new())
            }
            _ => Err("not_authorized"),
        }
    }
}

pub fn action(data: &str) -> Reply {
    LIVE.try_read().map_err(|_| "busy")?.action(None, data)
}

unsafe extern "C" fn request(
    token: u64,
    op: u32,
    input: *const u8,
    len: usize,
    output: *mut u8,
    cap: usize,
) -> isize {
    if CLOSED.load(Ordering::Acquire)
        || len > 65536
        || cap > 65536
        || op > 255
        || (len > 0 && (!matches!(op as u8, ACTION | QUERY | REVISE) || input.is_null()))
        || (cap > 0 && output.is_null())
    {
        return -1;
    }
    let bytes = if len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(input, len) }
    };
    let Ok(text) = std::str::from_utf8(bytes) else {
        return -1;
    };
    let Ok(live) = LIVE.try_read() else { return -3 };
    let result = match live.request(token, op as u8, text) {
        Ok(result) if result.len() <= cap => result,
        Ok(_) | Err("catalog_too_large") => return -7,
        Err("not_authorized") => return -2,
        Err("busy") => return -3,
        Err("missing" | "unavailable" | "stopped") => return -4,
        Err("app_failed") => return -5,
        Err("catalog_io" | "invalid_policy") => return -6,
        Err(_) => return -1,
    };
    if !result.is_empty() {
        unsafe { std::ptr::copy_nonoverlapping(result.as_ptr(), output, result.len()) }
    }
    result.len() as isize
}
