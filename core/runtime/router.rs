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
const STOP_INSTANCE: u8 = 12;
const START_INSTANCE: u8 = 13;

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
    apps: BTreeMap<String, (Package, Option<Route>)>,
}
static LIVE: RwLock<Registry> = RwLock::new(Registry {
    apps: BTreeMap::new(),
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
    pub fn publish(self, app: Package, entry: Entry) {
        let route = Route {
            token: self.token,
            entry,
            busy: Mutex::new(()),
        };
        LIVE.write()
            .unwrap()
            .apps
            .insert(app.id.clone(), (app, Some(route)));
    }
}
pub fn failed(app: Package) {
    LIVE.write()
        .unwrap()
        .apps
        .insert(app.id.clone(), (app, None));
}
pub fn close() {
    CLOSED.store(true, Ordering::Release);
    LIVE.write().unwrap().apps.clear();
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
        let (app, route) = self.apps.get(id)?;
        Some((app, route.as_ref()?))
    }
    fn list(&self) -> Reply {
        let root = catalog::root().map_err(|_| "catalog_io")?;
        catalog::listing(&root, |id| {
            self.apps
                .get(id)
                .map(|(app, route)| (app, if route.is_some() { "ready" } else { "failed" }))
        })
    }
    fn provider(
        &self,
        matches: impl Fn(&Package) -> bool,
    ) -> Result<(&Package, &Route), &'static str> {
        let mut candidates = self
            .apps
            .values()
            .filter_map(|(p, r)| Some((p, r.as_ref()?)))
            .filter(|(p, _)| matches(p));
        let provider = candidates.next().ok_or("unavailable")?;
        if candidates.next().is_some() {
            return Err("ambiguous");
        }
        Ok(provider)
    }
    fn query(&self, data: &str) -> Reply {
        let name = data.strip_prefix('@').ok_or("invalid_action")?;
        let (_, route) = self.provider(|app| app.queries.contains(name))?;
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

    fn action(&self, data: &str) -> Reply {
        let (route, key) = if let Some(cap) = data.strip_prefix('@') {
            let (app, route) = self.provider(|app| app.provides.contains_key(cap))?;
            (route, app.provides[cap].as_str())
        } else {
            let (id, key) = data.split_once('/').ok_or("invalid_action")?;
            let (target, route) = self.route(id).ok_or("missing")?;
            if !target.actions.contains_key(key) {
                return Err("invalid_action");
            }
            (route, key)
        };
        let _guard = route.busy.try_lock().map_err(|_| "busy")?;
        // A synchronous cycle must revisit a busy target; never wait on its lock.
        invoke(route.entry, 2, key)
    }
    fn caller(&self, token: u64) -> Result<&str, &'static str> {
        self.apps
            .iter()
            .find_map(|(id, (_, route))| (route.as_ref()?.token == token).then_some(id.as_str()))
            .ok_or("stopped")
    }
}

pub fn list() -> Reply {
    LIVE.try_read().map_err(|_| "busy")?.list()
}

// Never unload a DLL from its own callback or while an action is in flight.
pub fn prepare(token: u64, id: &str, start: bool) -> Reply {
    let mut live = LIVE.try_write().map_err(|_| "busy")?;
    if live.caller(token)? == id {
        return Err("invalid_action");
    }
    if !start {
        live.route(id).ok_or("missing")?;
        live.apps.remove(id);
    }
    Ok(String::new())
}

fn dispatch(token: u64, op: u8, data: &str) -> Reply {
    if matches!(op, STOP_INSTANCE | START_INSTANCE) {
        return super::lifecycle(token, data, op == START_INSTANCE);
    }
    let live = LIVE.try_read().map_err(|_| "busy")?;
    live.caller(token)?;
    match op {
        LIST => live.list(),
        PROBE => Ok(std::process::id().to_string()),
        QUERY => live.query(data),
        ACTION => live.action(data),
        EXIT if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--run")) => {
            EXITING.store(true, Ordering::Release);
            Ok(String::new())
        }
        _ => Err("unsupported"),
    }
}

pub fn action(data: &str) -> Reply {
    LIVE.try_read().map_err(|_| "busy")?.action(data)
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
        || (len > 0
            && (!matches!(op as u8, ACTION | QUERY | STOP_INSTANCE | START_INSTANCE)
                || input.is_null()))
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
    let result = match dispatch(token, op as u8, text) {
        Ok(result) if result.len() <= cap => result,
        Ok(_) | Err("catalog_too_large") => return -7,
        Err("ambiguous") => return -2,
        Err("busy") => return -3,
        Err("missing" | "unavailable" | "stopped") => return -4,
        Err("app_failed") => return -5,
        Err("catalog_io") => return -6,
        Err(_) => return -1,
    };
    if !result.is_empty() {
        unsafe { std::ptr::copy_nonoverlapping(result.as_ptr(), output, result.len()) }
    }
    result.len() as isize
}
