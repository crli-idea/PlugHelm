//! Owns native modules and their lifecycle. Never call a plugin while holding LIVE.
use super::{Instance, invoke};
use plughelm_protocol::{
    Reply,
    catalog::{self, Package},
};
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

// The table owns each module. A temporary Arc pins a caller or target until its call returns.
pub(super) enum State {
    Ready(Arc<Instance>),
    Changing,
    Stopped,
    Failed,
    Quarantined { _pinned: Arc<Instance> },
}
impl State {
    /// 把内部生命周期状态映射为可对外报告的状态。
    fn status(&self) -> &'static str {
        match self {
            Self::Ready(_) => "ready",
            Self::Changing => "busy",
            Self::Stopped => "stopped",
            Self::Failed => "failed",
            Self::Quarantined { .. } => "cleanup_failed",
        }
    }
    /// 仅在实例就绪时借出其共享引用。
    pub(super) fn active(&self) -> Option<&Arc<Instance>> {
        if let Self::Ready(instance) = self {
            Some(instance)
        } else {
            None
        }
    }
    /// 判断实例是否在变更中，或仍有调用持有模块引用。
    fn busy(&self) -> bool {
        matches!(self, Self::Changing) || self.active().is_some_and(|p| Arc::strong_count(p) != 1)
    }
}

pub(super) type Registry = BTreeMap<String, (Package, State)>;
static LIVE: Mutex<Registry> = Mutex::new(BTreeMap::new());
static CLOSED: AtomicBool = AtomicBool::new(false);

/// 锁定实例表，关闭开始后拒绝新请求。
pub(super) fn registry() -> Result<MutexGuard<'static, Registry>, &'static str> {
    let apps = LIVE.lock().unwrap();
    if CLOSED.load(Ordering::Acquire) {
        Err("stopped")
    } else {
        Ok(apps)
    }
}

/// 先占用实例位置，再在锁外启动模块，最后提交启动结果。
pub fn start(pkg: &Package) -> Reply {
    {
        let mut apps = registry()?;
        match apps.get(&pkg.id).map(|(_, state)| state) {
            Some(State::Quarantined { .. }) => return Err("cleanup_failed"),
            Some(State::Ready(_)) => return Err("already_running"),
            Some(State::Changing) => return Err("busy"),
            _ => {}
        }
        apps.insert(pkg.id.clone(), (pkg.clone(), State::Changing));
    }
    // Loading, invoking and unloading native code must happen outside the table lock.
    let (state, result) = match Instance::start(pkg) {
        Ok(instance) => (State::Ready(Arc::new(instance)), Ok(String::new())),
        Err(error) => (State::Failed, Err(error)),
    };
    LIVE.lock().unwrap().get_mut(&pkg.id).unwrap().1 = state;
    result
}

/// 拒绝卸载在用实例；锁外停止失败时隔离模块，避免释放仍在执行的代码。
pub(super) fn stop(id: &str) -> Reply {
    let instance = {
        let mut apps = LIVE.lock().unwrap();
        let (_, state) = apps.get_mut(id).ok_or("missing")?;
        if state.busy() {
            return Err("busy");
        }
        if matches!(state, State::Quarantined { .. }) {
            return Err("cleanup_failed");
        }
        let instance = state.active().ok_or("missing")?.clone();
        *state = State::Changing;
        instance
    };
    let result = invoke(instance.entry, 3, "");
    let state = if result.is_ok() {
        drop(instance);
        State::Stopped
    } else {
        // STOP failed: its workers may still execute code from this module.
        State::Quarantined { _pinned: instance }
    };
    LIVE.lock().unwrap().get_mut(id).unwrap().1 = state;
    result.map_err(|_| "cleanup_failed")
}

/// 关闭新请求入口，等待在途调用结束后逐个停止实例。
pub fn finish() -> Reply {
    CLOSED.store(true, Ordering::Release);
    let ids = loop {
        let apps = LIVE.lock().unwrap();
        if !apps.values().any(|(_, state)| state.busy()) {
            break apps
                .iter()
                .filter(|(_, (_, state))| state.active().is_some())
                .map(|(id, _)| id.clone())
                .collect::<Vec<_>>();
        }
        drop(apps);
        std::thread::sleep(Duration::from_millis(5));
    };
    for id in ids {
        let _ = stop(&id);
    }
    if LIVE
        .lock()
        .unwrap()
        .values()
        .any(|(_, s)| matches!(s, State::Quarantined { .. }))
    {
        return Err("cleanup_failed");
    }
    Ok(String::new())
}

/// 列举及重新启动都使用当前磁盘清单，不能复用会话启动时的快照。
pub(super) fn rescan() -> Result<Vec<Package>, &'static str> {
    catalog::discover_packages(&catalog::root().map_err(|_| "catalog_io")?)
}

/// 在获取实例表锁之前完成磁盘扫描，再合并运行状态。
pub fn list() -> Reply {
    let packages = rescan()?;
    let apps = registry()?;
    catalog::listing(packages, |id| {
        apps.get(id).map(|(pkg, state)| (pkg, state.status()))
    })
}
