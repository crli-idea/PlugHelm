use plughelm_app::{Input, Instance, Resident, Session};
mod mouse;
mod shell;

use logic::session::{VIEW, menus};
use std::{
    io,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicI32, Ordering},
    },
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const OPEN: u32 = WM_APP + 1;
const MENU: u32 = WM_APP + 2;
const RESTORE: u32 = WM_APP + 3;
const QUIT: u32 = WM_APP + 4;
pub mod native {
    include!(concat!(env!("OUT_DIR"), "/dialog.rs"));
}
use native::window_thread;
use plughelm_sdk::{ACTION, EXIT};
use window_thread::{Ready, WindowThread, pump};

struct Worker {
    window: WindowThread,
    dpi: Arc<AtomicI32>,
}
static APP: Mutex<Instance<Worker>> = Mutex::new(Instance::Idle);

/// 执行绑定的动作或弹出菜单，将失败原因反馈给用户。
fn dispatch(session: Session, tray: &shell::Tray, key: &str, pos: usize) {
    let result = match key {
        "none" => return,
        "open" => session.request(ACTION, &format!("@{VIEW}")),
        "menu" => {
            let (available, rows) = menus(session).unwrap_or_else(|e| {
                shell::warn(e);
                (false, Vec::new())
            });
            let Some(selected) = tray.menu(pos, available, rows) else {
                return;
            };
            session.request(ACTION, &selected)
        }
        _ => session.request(ACTION, key),
    };
    if let Err(e) = result {
        shell::warn(e);
    }
}

/// 在入口线程维护通知图标，处理鼠标、计时器和设置窗口消息。
fn run(
    session: Session,
    config: std::path::PathBuf,
    dpi: Arc<AtomicI32>,
    ready: Ready,
) -> io::Result<()> {
    let mut clicks = mouse::Mouse::load(config)?;
    dpi.store(clicks.default_dpi(), Ordering::Release);
    let tray = shell::Tray::new()?;
    let h = tray.handle();
    tray.register();
    unsafe {
        pump(ready, h, |msg| {
            if msg.hwnd != h {
                return clicks.handle(msg);
            }
            if let Some((key, at)) = clicks.resolve(h, msg.message, msg.wParam) {
                dispatch(session, &tray, key, at);
                return true;
            }
            match msg.message {
                OPEN => dispatch(session, &tray, "open", msg.wParam),
                MENU => dispatch(session, &tray, "menu", msg.wParam),
                QUIT => {
                    if session.request(EXIT, "").is_err() {
                        shell::warn("当前会话由外部控制，请从启动方退出。")
                    }
                }
                mouse::SETTINGS => match menus(session) {
                    Ok((_, menus)) => clicks.settings(h, menus),
                    Err(e) => shell::warn(e),
                },
                mouse::APPLY => clicks.apply(),
                mouse::RESET => clicks.reset(),
                RESTORE => tray.register(),
                WM_TIMER if msg.wParam == shell::ICON_TIMER => tray.register(),
                _ => return false,
            }
            if matches!(msg.message, mouse::SETTINGS | mouse::APPLY) {
                dpi.store(clicks.default_dpi(), Ordering::Release);
            }
            true
        })
    }
}

impl Resident for Worker {
    /// 定位本实例配置，启动入口线程并共享当前默认缩放值。
    fn start(session: Session, data: &str) -> Option<Self> {
        let config = Path::new(data).parent()?.join("config.yml");
        let dpi = Arc::new(AtomicI32::new(0));
        let published = dpi.clone();
        let window = WindowThread::spawn(move |ready| run(session, config, published, ready))?;
        Some(Self { window, dpi })
    }
    /// 设置动作交给托盘线程，缩放查询直接读取它发布的快照。
    fn handle(&mut self, input: Input<'_>) -> bool {
        match input {
            Input::Action("settings") => self.window.post(mouse::SETTINGS, 0),
            Input::Query("ui.dpi.v1", reply) => {
                reply.write(&self.dpi.load(Ordering::Acquire).to_string())
            }
            _ => false,
        }
    }
    /// 等待入口线程销毁通知图标和设置页。
    fn stop(self) -> bool {
        self.window.close()
    }
}

plughelm_app::export!(APP);
