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
pub mod window_thread {
    include!(concat!(env!("OUT_DIR"), "/window_thread.rs"));
}
use plughelm_sdk::{ACTION, EXIT, Input, Session};
use window_thread::{Ready, WindowThread, pump};

struct Worker {
    window: WindowThread,
    dpi: Arc<AtomicI32>,
}
enum App {
    Idle,
    Bound(Session),
    Running(Worker),
}
static APP: Mutex<App> = Mutex::new(App::Idle);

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

impl Worker {
    /// 定位本实例配置，启动入口线程并共享当前默认缩放值。
    fn start(session: Session, data: &str) -> Option<Self> {
        let config = Path::new(data).parent()?.join("config.yml");
        let dpi = Arc::new(AtomicI32::new(0));
        let published = dpi.clone();
        let window = WindowThread::spawn(move |ready| run(session, config, published, ready))?;
        Some(Self { window, dpi })
    }
}

/// 处理入口实例的生命周期、设置动作和缩放查询。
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
                *app = Worker::start(*host, path).map_or(App::Idle, App::Running);
                matches!(*app, App::Running(_))
            }
            (Input::Action("settings"), App::Running(worker)) => {
                worker.window.post(mouse::SETTINGS, 0)
            }
            (Input::Query("ui.dpi.v1", reply), App::Running(worker)) => {
                reply.write(&worker.dpi.load(Ordering::Acquire).to_string())
            }
            (Input::Stop, App::Running(_)) => {
                let App::Running(worker) = std::mem::replace(&mut *app, App::Idle) else {
                    unreachable!()
                };
                worker.window.close()
            }
            _ => false,
        })
    })
}
