mod controls;
mod ui;
use native::window_thread::WindowThread;
use plughelm_sdk::Input;

pub mod native {
    include!(concat!(env!("OUT_DIR"), "/dialog.rs"));
}

use logic::Service;
use plughelm_sdk::Session;
use std::{
    path::Path,
    sync::{Arc, Mutex},
};

enum App {
    Idle,
    Bound(Session),
    Running(Update),
}

struct Update {
    host: Session,
    state: Arc<Service>,
    window: Option<WindowThread>,
    health: Option<std::thread::JoinHandle<()>>,
}

impl Update {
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

    /// 先通知后台取消，再等待窗口和验证线程结束，避免卸载后继续回调。
    fn stop(&mut self) -> bool {
        self.state.cancel();
        let checked = self
            .health
            .take()
            .is_none_or(|worker| worker.join().is_ok());
        let closed = self.window.take().is_none_or(WindowThread::close);
        checked && closed
    }
}

static APP: Mutex<App> = Mutex::new(App::Idle);

/// 绑定更新实例，按请求显示更新页或停止并释放资源。
///
/// # Safety
/// 由 Runtime 提供本次调用有效的 v1 缓冲区；绑定的会话只可用至 STOP。
#[unsafe(no_mangle)]
pub unsafe extern "C" fn plughelm_v1(op: u32, data: *const u8, len: usize) -> i32 {
    plughelm_sdk::status(|| {
        let input = unsafe { Input::decode(op, data, len) }?;
        let mut app = APP.lock().ok()?;
        Some(match (input, &mut *app) {
            (Input::Bind(host), App::Idle) => {
                *app = App::Bound(host);
                true
            }
            (Input::Start(path), App::Bound(host)) => {
                *app = Update::start(*host, path).map_or(App::Idle, App::Running);
                matches!(*app, App::Running(_))
            }
            (Input::Action(name), App::Running(update)) => {
                ui::show(&mut update.window, &update.state, update.host, name)
            }
            (Input::Stop, App::Running(update)) => {
                let stopped = update.stop();
                *app = App::Idle;
                stopped
            }
            _ => false,
        })
    })
}
