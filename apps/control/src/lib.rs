use plughelm_app::{Input, Instance, Resident, Session};
pub mod native {
    include!(concat!(env!("OUT_DIR"), "/dialog.rs"));
}
use native::{REFRESH_DPI as DEFAULTS, window_thread};
mod settings;
mod tree;
mod view;

use std::{os::windows::ffi::OsStrExt, ptr::null_mut, sync::Mutex};
use windows_sys::Win32::{
    Foundation::*,
    UI::{Controls::*, Shell::ShellExecuteW, WindowsAndMessaging::*},
};

const CHOOSE: u32 = WM_APP + 1;
const DONE: u32 = WM_APP + 2;
const OPEN_SETTINGS: usize = 200;
const SHOW: u32 = WM_APP + 3;
const SETTINGS: u32 = WM_APP + 6;
const APPLY: u32 = WM_APP + 7;
use window_thread::{Ready, WindowThread, pump};

struct Control {
    host: Session,
    data: std::path::PathBuf,
    window: Option<WindowThread>,
}
impl Resident for Control {
    /// 只记录会话和数据目录，首次打开才创建窗口。
    fn start(host: Session, data: &str) -> Option<Self> {
        Some(Self {
            host,
            data: plughelm_sdk::paths(data)?.0.to_owned(),
            window: None,
        })
    }
    /// 在同一个窗口线程打开管理页或设置页。
    fn handle(&mut self, input: Input<'_>) -> bool {
        let message = match input {
            Input::Action("show") => SHOW,
            Input::Action("settings") => SETTINGS,
            _ => return false,
        };
        let (host, data) = (self.host, self.data.clone());
        WindowThread::show(&mut self.window, message, 0, move |ready| {
            run(host, data, ready)
        })
    }
    /// 未打开窗口时直接结束，否则等待窗口销毁。
    fn stop(self) -> bool {
        self.window.is_none_or(WindowThread::close)
    }
}
static APP: Mutex<Instance<Control>> = Mutex::new(Instance::Idle);

plughelm_app::export!(APP);

/// 将管理窗口的控件通知转交给所属线程处理。
unsafe extern "system" fn dialog(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> isize {
    unsafe {
        match msg {
            WM_NOTIFY if w == 24 && l != 0 && (*(l as *const NMHDR)).code == TCN_SELCHANGE => {
                PostMessageW(h, CHOOSE, 24, 0);
                return 0;
            }
            WM_NOTIFY if w == 10 && l != 0 => {
                tree::notify(h, l);
                return 0;
            }
            WM_COMMAND if l != 0 && w >> 16 == 0 && w != IDCANCEL as usize => {
                PostMessageW(h, CHOOSE, w, 0);
            }
            _ => return native::standard(h, msg, w, l),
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
    let main = unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        native::Dialog::new(101, Some(dialog)).map_err(std::io::Error::other)?
    };
    let h = main.hwnd;
    unsafe { native::resize::remember_dpi(h, data.join("window-dpi")) };
    let mut preferences = settings::Settings::default();
    let mut page = view::Page::new(h);
    unsafe {
        pump(ready, h, |m| {
            if preferences.input(m) {
                return true;
            }
            match (m.hwnd == h, m.message) {
                (true, native::DISMISS) => main.hide(),
                (true, SETTINGS) => preferences.show(h, session),
                (true, APPLY) => preferences.apply(h),
                (true, DEFAULTS) => preferences.refresh(h, session),
                (true, SHOW) => {
                    main.show();
                    PostMessageW(h, CHOOSE, 20, 0);
                }
                (true, DONE) => page.complete(),
                (true, CHOOSE) => page.submit(session, m.wParam, m.lParam),
                (_, WM_KEYDOWN) if main.visible() && refresh_key(m.wParam) => {
                    PostMessageW(h, CHOOSE, 20, 0);
                }
                _ => return native::input(h, m),
            }
            true
        })
    }
}
