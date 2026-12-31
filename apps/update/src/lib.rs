use plughelm_app::{Input, Instance, Resident, Session};
mod controls;
mod ui;
use native::window_thread::WindowThread;

pub mod native {
    include!(concat!(env!("OUT_DIR"), "/dialog.rs"));
}

use logic::Service;
use std::{
    path::Path,
    sync::{Arc, Mutex},
};

struct Update {
    host: Session,
    state: Arc<Service>,
    window: Option<WindowThread>,
    health: Option<std::thread::JoinHandle<()>>,
}

impl Resident for Update {
    /// 建立更新服务并接手可能存在的重启验证任务。
    fn start(host: Session, data: &str) -> Option<Self> {
        let state = Arc::new(Service::new(host, Path::new(data)).ok()?);
        let health = state.check_startup().ok()?;
        Some(Self {
            host,
            state,
            window: None,
            health,
        })
    }

    /// 只把用户动作转给更新窗口，拒绝未声明的查询。
    fn handle(&mut self, input: Input<'_>) -> bool {
        use controls::*;
        let page = match input {
            Input::Action("settings" | "uninstall") => INSTALLED,
            Input::Action("install") => SEARCH,
            Input::Action("check" | "update") => CHECK,
            _ => return false,
        };
        let (state, host) = (self.state.clone(), self.host);
        WindowThread::show(&mut self.window, ui::SHOW, page, move |ready| {
            ui::run(state, host, ready)
        })
    }
    /// 先通知后台取消，再等待窗口和验证线程结束，避免卸载后继续回调。
    fn stop(self) -> bool {
        self.state.cancel();
        let checked = self.health.is_none_or(|worker| worker.join().is_ok());
        let closed = self.window.is_none_or(WindowThread::close);
        checked && closed
    }
}

static APP: Mutex<Instance<Update>> = Mutex::new(Instance::Idle);

plughelm_app::export!(APP);
