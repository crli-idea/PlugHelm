//! Public native callback. Tokens identify a live instance, never an App-supplied ID.
use super::{
    Entry, Instance,
    instances::{self, Registry, registry},
    invoke,
};
use plughelm_protocol::{ACTION, EXIT, LIST, PROBE, Reply, catalog::Package, standalone};
use std::{
    hash::{BuildHasher, RandomState},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

// Instance-only request; the Manager pipe never carries provider data.
const QUERY: u8 = 9;
const STOP_INSTANCE: u8 = 12;
const START_INSTANCE: u8 = 13;
const SESSION_INFO: u8 = 14;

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
    pub token: u64,
    request: Request,
}
impl Context {
    /// 为新实例生成独立的调用标记并绑定请求回调。
    pub fn new(id: &str) -> Self {
        Self {
            token: RandomState::new().hash_one(id),
            request,
        }
    }
    /// 通过模块入口传入当前实例的上下文，检查绑定结果。
    pub fn bind(&self, entry: Entry) -> Result<(), &'static str> {
        let rc = unsafe { entry(4, std::ptr::from_ref(self).cast(), size_of::<Self>()) };
        if rc == 0 {
            Ok(())
        } else {
            Err("context_failed")
        }
    }
}
static EXITING: AtomicBool = AtomicBool::new(false);

/// 短暂等待退出信号，使管理端能定期重新检查会话。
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

/// 解析查询能力名，把请求交给唯一匹配的提供方。
fn query(data: &str) -> Reply {
    let name = data.strip_prefix('@').ok_or("invalid_action")?;
    let route = provider(&*registry()?, |app| app.queries.contains(name))?
        .1
        .clone();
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

/// 在就绪实例中选择唯一提供方，缺失或歧义时返回错误。
fn provider(
    apps: &Registry,
    matches: impl Fn(&Package) -> bool,
) -> Result<(&Package, &Arc<Instance>), &'static str> {
    let mut candidates = apps
        .values()
        .filter_map(|(p, s)| Some((p, s.active()?)))
        .filter(|(p, _)| matches(p));
    let provider = candidates.next().ok_or("unavailable")?;
    if candidates.next().is_some() {
        return Err("ambiguous");
    }
    Ok(provider)
}

/// 按能力或实例动作定位目标，持有实例引用并在锁外调用。
pub fn action(data: &str) -> Reply {
    let (instance, key) = {
        let apps = registry()?;
        if let Some(cap) = data.strip_prefix('@') {
            let (app, target) = provider(&apps, |p| p.provides.contains_key(cap))?;
            (target.clone(), app.provides[cap].clone())
        } else {
            let (id, key) = data.split_once('/').ok_or("invalid_action")?;
            let (app, state) = apps.get(id).ok_or("missing")?;
            let target = state.active().ok_or("missing")?;
            if !app.actions.contains_key(key) {
                return Err("invalid_action");
            }
            (target.clone(), key.to_owned())
        }
    };
    let _guard = instance.busy.try_lock().map_err(|_| "busy")?;
    invoke(instance.entry, 2, &key)
}

/// 验证调用标记并固定调用方的生命周期，防止调用期间被卸载。
fn pin_caller(token: u64, op: u8, data: &str) -> Result<Arc<Instance>, &'static str> {
    let apps = registry()?;
    for (id, (_, state)) in apps.iter() {
        // A suspended launcher must still be able to refresh the list or exit.
        let caller = if matches!(op, LIST | EXIT) {
            state.loaded()
        } else {
            state.active()
        };
        if let Some(instance) = caller
            && instance.token == token
        {
            if matches!(op, STOP_INSTANCE | START_INSTANCE) && id == data {
                return Err("invalid_action");
            }
            return Ok(instance.clone());
        }
    }
    Err("stopped")
}

/// 构造当前管理端和运行端的进程信息。
fn session_info() -> Reply {
    let manager = std::env::var("PH_MANAGER_PID")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
        .ok_or("unavailable")?;
    let info = serde_json::json!({
        "manager": manager,
        "executable": std::env::var("PH_MANAGER_EXE").map_err(|_|"unavailable")?,
        "runtime": std::process::id(),
        "standalone": standalone(),
        "lease": super::LEASE,
    });
    Ok(info.to_string())
}

/// 在调用方有效期间按操作码分派请求。
fn dispatch(token: u64, op: u8, data: &str) -> Reply {
    let _pin = pin_caller(token, op, data)?;
    match op {
        LIST => instances::list(),
        PROBE => Ok(std::process::id().to_string()),
        SESSION_INFO => session_info(),
        QUERY => query(data),
        ACTION => action(data),
        STOP_INSTANCE => instances::stop(data),
        START_INSTANCE => {
            let apps = instances::rescan()?;
            let pkg = apps.iter().find(|p| p.id == data).ok_or("missing")?;
            if pkg.entry.is_none() {
                return Err(pkg.status);
            }
            instances::start(pkg)
        }
        EXIT if standalone() => {
            EXITING.store(true, Ordering::Release);
            Ok(String::new())
        }
        _ => Err("unsupported"),
    }
}

/// 校验 ABI 参数和缓冲区容量，将实例请求与回复转换为有界字节串。
unsafe extern "C" fn request(
    token: u64,
    op: u32,
    input: *const u8,
    len: usize,
    output: *mut u8,
    cap: usize,
) -> isize {
    if len > 65536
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
        Err("cleanup_failed") => return -8,
        Err(_) => return -1,
    };
    if !result.is_empty() {
        unsafe { std::ptr::copy_nonoverlapping(result.as_ptr(), output, result.len()) }
    }
    result.len() as isize
}
