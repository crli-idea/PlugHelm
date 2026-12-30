mod clicks;
mod config;
mod mouse;
mod session;
mod shell;

use session::Session;
use std::{
    io,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicI32, Ordering},
        mpsc,
    },
    thread,
};
use windows_sys::Win32::{Foundation::HWND, UI::WindowsAndMessaging::*};

const OPEN: u32 = WM_APP + 1;
const MENU: u32 = WM_APP + 2;
const RESTORE: u32 = WM_APP + 3;
const QUIT: u32 = WM_APP + 4;
const STOP: u32 = WM_APP + 12;

struct Worker {
    window: usize,
    dpi: Arc<AtomicI32>,
    thread: thread::JoinHandle<io::Result<()>>,
}
static APP: Mutex<(Option<Session>, Option<Worker>)> = Mutex::new((None, None));

fn run(
    session: Session,
    config: std::path::PathBuf,
    dpi: Arc<AtomicI32>,
    ready: mpsc::SyncSender<usize>,
) -> io::Result<()> {
    let mut clicks = mouse::Mouse::load(config)?;
    dpi.store(clicks.default_dpi(), Ordering::Release);
    let tray = shell::Tray::new()?;
    let h = tray.handle();
    tray.register();
    ready.send(h as usize).map_err(io::Error::other)?;
    drop(ready);
    let mut msg = MSG::default();
    loop {
        match unsafe { GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) } {
            -1 => return Err(io::Error::last_os_error()),
            0 => break,
            _ => {}
        }
        if msg.hwnd != h {
            if !clicks.handle(&msg) {
                unsafe {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            continue;
        }
        let mut action = None;
        if let Some((key, pos)) = clicks.resolve(h, msg.message, msg.wParam) {
            msg.wParam = pos;
            msg.message = match key.as_str() {
                "open" => OPEN,
                "menu" => MENU,
                "none" => continue,
                _ => {
                    action = Some(key);
                    WM_NULL
                }
            }
        }
        match msg.message {
            STOP => break,
            QUIT => {
                if !session.exit() {
                    shell::warn("当前会话由外部控制，请从启动方退出。")
                }
            }
            OPEN => {
                if let Err(e) = session.open() {
                    shell::warn(&format!("无法打开管理界面：{e}"))
                }
            }
            MENU => {
                let (available, menus) = session.menus().unwrap_or_else(|e| {
                    shell::warn(e);
                    (false, Vec::new())
                });
                action = tray.menu(msg.wParam, available, &menus);
            }
            mouse::SETTINGS => match session.menus() {
                Ok((_, menus)) => {
                    clicks.settings(h, menus);
                    dpi.store(clicks.default_dpi(), Ordering::Release);
                }
                Err(e) => shell::warn(e),
            },
            mouse::APPLY => {
                clicks.apply();
                dpi.store(clicks.default_dpi(), Ordering::Release);
            }
            mouse::RESET => clicks.reset(),
            RESTORE => tray.register(),
            WM_TIMER if msg.wParam == shell::ICON_TIMER => tray.register(),
            _ => unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            },
        }
        if let Some(key) = action
            && let Err(e) = session.invoke(&key)
        {
            shell::warn(e)
        }
    }
    Ok(())
}

impl Worker {
    fn start(session: Session, data: &str) -> Option<Self> {
        let dir = Path::new(data).parent()?.to_path_buf();
        let (tx, rx) = mpsc::sync_channel(1);
        let dpi = Arc::new(AtomicI32::new(0));
        let published = dpi.clone();
        let thread = thread::Builder::new()
            .spawn(move || run(session, dir.join("config.yml"), published, tx))
            .ok()?;
        if let Ok(window) = rx.recv() {
            Some(Self {
                window,
                thread,
                dpi,
            })
        } else {
            let _ = thread.join();
            None
        }
    }
    fn stop(self) -> bool {
        unsafe {
            let h = self.window as HWND;
            PostMessageW(h, WM_CANCELMODE, 0, 0);
            PostMessageW(h, STOP, 0, 0);
        }
        matches!(self.thread.join(), Ok(Ok(())))
    }
}

/// # Safety
/// Borrow the v1 context or UTF-8 payload only for the duration of this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn plughelm_v1(op: u32, data: *const u8, len: usize) -> i32 {
    let result = std::panic::catch_unwind(|| {
        if len > 65536 || (len > 0 && data.is_null()) {
            return false;
        }
        let Ok(mut state) = APP.lock() else {
            return false;
        };
        match op {
            4 if state.0.is_none() && len == size_of::<Session>() => {
                state.0 = Some(unsafe { data.cast::<Session>().read_unaligned() });
                true
            }
            1 if state.1.is_none() && len > 0 => {
                let Some(session) = state.0 else { return false };
                let Ok(dir) = std::str::from_utf8(unsafe { std::slice::from_raw_parts(data, len) })
                else {
                    return false;
                };
                state.1 = Worker::start(session, dir);
                state.1.is_some()
            }
            2 if len == 8 && unsafe { std::slice::from_raw_parts(data, len) } == b"settings" => {
                state.1.as_ref().is_some_and(|worker| unsafe {
                    PostMessageW(worker.window as HWND, mouse::SETTINGS, 0, 0) != 0
                })
            }
            5 if len == size_of::<session::Query>() => {
                state.1.as_ref().is_some_and(|worker| unsafe {
                    let query = data.cast::<session::Query>().read_unaligned();
                    query.respond(worker.dpi.load(Ordering::Acquire))
                })
            }
            3 => {
                state.0 = None;
                state.1.take().is_some_and(Worker::stop)
            }
            _ => false,
        }
    });
    i32::from(!matches!(result, Ok(true)))
}
