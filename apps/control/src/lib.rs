mod resize {
    include!(concat!(env!("OUT_DIR"), "/resize.rs"));
}
mod settings;
mod tree;
mod view;

use plughelm_sdk::Session;
use std::{os::windows::ffi::OsStrExt, ptr::null_mut, sync::Mutex};
use windows_sys::Win32::{
    Foundation::*,
    UI::{Controls::*, Shell::ShellExecuteW, WindowsAndMessaging::*},
};

const CHOOSE: u32 = WM_APP + 1;
const DONE: u32 = WM_APP + 2;
const OPEN_SETTINGS: usize = 200;
const SHOW: u32 = WM_APP + 3;
const DEFAULTS: u32 = WM_APP + 5;
const SETTINGS: u32 = WM_APP + 6;
const APPLY: u32 = WM_APP + 7;
pub mod window_thread {
    include!(concat!(env!("OUT_DIR"), "/window_thread.rs"));
}
use plughelm_sdk::Input;
use window_thread::{Ready, WindowThread, pump};

enum App {
    Idle,
    Bound(Session),
    Running {
        host: Session,
        data: std::path::PathBuf,
        window: Option<WindowThread>,
    },
}
static APP: Mutex<App> = Mutex::new(App::Idle);

/// 处理管理窗口的绑定、启动、显示和停止请求。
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
                *app = App::Running {
                    host: *host,
                    data: path.into(),
                    window: None,
                };
                true
            }
            (Input::Action(action), App::Running { host, data, window }) => {
                let message = match action {
                    "show" => SHOW,
                    "settings" => SETTINGS,
                    _ => return None,
                };
                let (host, data) = (*host, data.clone());
                WindowThread::show(window, message, 0, move |ready| run(host, data, ready))
            }
            (Input::Stop, App::Running { window, .. }) => {
                let closed = window.take().is_none_or(WindowThread::close);
                *app = App::Idle;
                closed
            }
            _ => false,
        })
    })
}

/// 将管理窗口的控件通知转交给所属线程处理。
unsafe extern "system" fn dialog(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> isize {
    unsafe {
        if resize::handle(h, msg, w, l) {
            return 1;
        }
        match msg {
            WM_INITDIALOG => return 1,
            WM_ACTIVATE if w & 0xffff != 0 => {
                PostMessageW(h, DEFAULTS, 0, 0);
                return 0;
            }
            WM_NOTIFY if w == 24 && l != 0 && (*(l as *const NMHDR)).code == TCN_SELCHANGE => {
                PostMessageW(h, CHOOSE, 24, 0);
                return 0;
            }
            WM_COMMAND if w == IDCANCEL as usize => {
                PostMessageW(h, WM_CLOSE, 0, 0);
            }
            WM_NOTIFY if w == 10 && l != 0 => {
                tree::notify(h, l);
                return 0;
            }
            WM_COMMAND if l != 0 && w >> 16 == 0 => {
                PostMessageW(h, CHOOSE, w, 0);
            }
            WM_CLOSE => {
                ShowWindow(h, SW_HIDE);
            }
            _ => return 0,
        }
    }
    1
}

/// 使用系统默认程序打开安装目录下的应用文件夹。
fn open_folder() -> std::io::Result<()> {
    let path = std::env::current_exe()?.with_file_name("plugins");
    if !path.is_dir() {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    let path: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let none = std::ptr::null();
    let result =
        unsafe { ShellExecuteW(null_mut(), none, path.as_ptr(), none, none, SW_SHOWNORMAL) };
    if result as isize <= 32 {
        return Err(std::io::Error::other("open folder"));
    }
    Ok(())
}

/// 识别刷新快捷键 F5 和 Ctrl+R。
fn refresh_key(key: usize) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VK_CONTROL, VK_F5, VK_R};
    key == VK_F5 as usize || (key == VK_R as usize && unsafe { GetKeyState(VK_CONTROL as i32) } < 0)
}

/// 在窗口所属线程创建管理页，处理用户输入和异步结果直至停止。
fn run(session: Session, data: std::path::PathBuf, ready: Ready) -> std::io::Result<()> {
    use windows_sys::Win32::UI::HiDpi::*;
    let h = unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        InitCommonControls();
        let h = window_thread::create_dialog(null_mut(), 101, Some(dialog))?;
        resize::remember_dpi(h, data.join("window-dpi"));
        h
    };
    let mut preferences = settings::Settings::default();
    let mut page = view::Page::new(h);
    let result = unsafe {
        pump(ready, h, |m| {
            if preferences.input(m) || resize::input(h, m) {
                return true;
            }
            match m.message {
                SETTINGS if m.hwnd == h => preferences.show(h, session),
                APPLY if m.hwnd == h => preferences.apply(h),
                DEFAULTS if m.hwnd == h => preferences.refresh(h, session),
                SHOW if m.hwnd == h => {
                    preferences.refresh(h, session);
                    ShowWindow(h, SW_RESTORE);
                    SetForegroundWindow(h);
                    PostMessageW(h, CHOOSE, 20, 0);
                }
                DONE if m.hwnd == h => page.complete(),
                CHOOSE if m.hwnd == h => page.submit(session, m.wParam, m.lParam),
                WM_KEYDOWN if IsWindowVisible(h) != 0 && refresh_key(m.wParam) => {
                    PostMessageW(h, CHOOSE, 20, 0);
                }
                _ => return IsDialogMessageW(h, m) != 0,
            }
            true
        })
    };
    drop(page);
    unsafe {
        DestroyWindow(h);
    }
    result
}
