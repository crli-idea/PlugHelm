mod resize {
    include!(concat!(env!("OUT_DIR"), "/resize.rs"));
}
mod session;
mod settings;
mod tree;
mod view;

use session::{LIST, PROBE, Session};
use std::{
    os::windows::ffi::OsStrExt,
    ptr::null_mut,
    sync::{Mutex, mpsc},
    thread,
};
use windows_sys::Win32::{
    Foundation::*,
    System::LibraryLoader::*,
    UI::{Controls::*, Shell::ShellExecuteW, WindowsAndMessaging::*},
};

const CHOOSE: u32 = WM_APP + 1;
const DONE: u32 = WM_APP + 2;
const ACTION: u8 = 5;
const OPEN_SETTINGS: usize = 200;
type Reply = Result<String, &'static str>;

struct Task {
    op: u8,
    data: String,
    name: String,
}

const SHOW: u32 = WM_APP + 3;
const STOP: u32 = WM_APP + 4;
const DEFAULTS: u32 = WM_APP + 5;
const SETTINGS: u32 = WM_APP + 6;
const APPLY: u32 = WM_APP + 7;
static APP: Mutex<State> = Mutex::new(State {
    session: None,
    data: None,
    ui: None,
});
struct State {
    session: Option<Session>,
    data: Option<std::path::PathBuf>,
    ui: Option<(usize, thread::JoinHandle<()>)>,
}
impl State {
    fn show(&mut self, message: u32) -> bool {
        let Some(session) = self.session else {
            return false;
        };
        if self.ui.is_none() {
            let Some(data) = self.data.clone() else {
                return false;
            };
            let (tx, rx) = mpsc::sync_channel(1);
            let Ok(worker) = thread::Builder::new().spawn(move || run(session, data, tx)) else {
                return false;
            };
            let Ok(h) = rx.recv() else {
                let _ = worker.join();
                return false;
            };
            self.ui = Some((h, worker));
        }
        self.ui
            .as_ref()
            .is_some_and(|(h, _)| unsafe { PostMessageW(*h as HWND, message, 0, 0) != 0 })
    }
    fn stop(&mut self) -> bool {
        self.data = None;
        self.session = None;
        let Some((hwnd, worker)) = self.ui.take() else {
            return true;
        };
        unsafe {
            let popup = GetLastActivePopup(hwnd as HWND);
            if !popup.is_null() && popup != hwnd as HWND {
                PostMessageW(popup, WM_CLOSE, 0, 0);
            }
            PostMessageW(hwnd as HWND, STOP, 0, 0);
        }
        worker.join().is_ok()
    }
}

/// # Safety
/// The host lends the exact v1 context or the UTF-8 input for this call only.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn plughelm_v1(op: u32, data: *const u8, len: usize) -> i32 {
    let ok = std::panic::catch_unwind(|| {
        let Ok(mut app) = APP.lock() else {
            return false;
        };
        if len > 65536 || (data.is_null() && len != 0) {
            return false;
        }
        match op {
            4 if app.session.is_none() && len == size_of::<Session>() => {
                app.session = Some(unsafe { data.cast::<Session>().read_unaligned() });
                true
            }
            1 if app.data.is_none() && app.session.is_some() && len != 0 => {
                let Ok(path) =
                    std::str::from_utf8(unsafe { std::slice::from_raw_parts(data, len) })
                else {
                    return false;
                };
                app.data = Some(path.into());
                true
            }
            2 if app.data.is_some() && len != 0 => {
                match unsafe { std::slice::from_raw_parts(data, len) } {
                    b"show" => app.show(SHOW),
                    b"settings" => app.show(SETTINGS),
                    _ => false,
                }
            }
            3 if app.data.is_some() => app.stop(),
            _ => false,
        }
    });
    i32::from(!matches!(ok, Ok(true)))
}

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
            STOP => {
                DestroyWindow(h);
            }
            WM_DESTROY => PostQuitMessage(0),
            _ => return 0,
        }
    }
    1
}

fn open_folder() -> std::io::Result<()> {
    let path = std::env::current_exe()?.with_file_name("plugins");
    if !path.is_dir() {
        return Err(std::io::ErrorKind::NotFound.into());
    }
    let path: Vec<_> = path.as_os_str().encode_wide().chain([0]).collect();
    let opened = unsafe {
        ShellExecuteW(
            null_mut(),
            std::ptr::null(),
            path.as_ptr(),
            std::ptr::null(),
            std::ptr::null(),
            SW_SHOWNORMAL,
        )
    };
    if opened as isize > 32 {
        Ok(())
    } else {
        Err(std::io::Error::other("open folder"))
    }
}

fn run(session: Session, data: std::path::PathBuf, ready: mpsc::SyncSender<usize>) {
    let (h, instance) = unsafe {
        use windows_sys::Win32::UI::HiDpi::*;
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let mut instance = null_mut();
        if GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            run as *const u16,
            &mut instance,
        ) == 0
        {
            return;
        }
        InitCommonControls();
        let h = CreateDialogParamW(instance, 101usize as _, null_mut(), Some(dialog), 0);
        if h.is_null() {
            return;
        }
        resize::remember_dpi(h, data.join("window-dpi"));
        let icon = LoadIconW(instance, 1usize as _);
        for kind in [ICON_BIG, ICON_SMALL] {
            SendMessageW(h, WM_SETICON, kind as usize, icon as isize);
        }
        (h, instance)
    };
    let mut preferences = settings::Settings::new(h, instance, session);
    let (send, tasks) = mpsc::channel::<Task>();
    let (results, receive) = mpsc::channel();
    let target = h as usize;
    let worker = thread::spawn(move || {
        for task in tasks {
            let reply = session.request(task.op, &task.data);
            if results.send((task, reply)).is_err() {
                break;
            }
            unsafe { PostMessageW(target as HWND, DONE, 0, 0) };
        }
    });
    let mut page = view::Page::new(h);
    unsafe {
        if ready.send(h as usize).is_err() {
            DestroyWindow(h);
            return;
        }
        drop(ready);
        let mut m = MSG::default();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            if preferences.input(&m) || resize::input(h, &m) {
                continue;
            }
            match m.message {
                SETTINGS if m.hwnd == h => preferences.show(),
                APPLY if m.hwnd == h => preferences.apply(),
                DEFAULTS if m.hwnd == h => preferences.refresh(),
                SHOW if m.hwnd == h => {
                    preferences.refresh();
                    ShowWindow(h, SW_RESTORE);
                    SetForegroundWindow(h);
                    PostMessageW(h, CHOOSE, 20, 0);
                }
                DONE if m.hwnd == h => {
                    if let Ok((task, result)) = receive.try_recv() {
                        page.finish(task, result);
                    }
                }
                CHOOSE if m.hwnd == h => {
                    if let Some(task) = page.choose(m.wParam, m.lParam)
                        && send.send(task).is_err()
                    {
                        break;
                    }
                }
                WM_KEYDOWN
                    if IsWindowVisible(h) != 0
                        && (m.wParam == 0x74
                            || (m.wParam == 0x52
                                && windows_sys::Win32::UI::Input::KeyboardAndMouse::GetKeyState(17)
                                    < 0)) =>
                {
                    PostMessageW(h, CHOOSE, 20, 0);
                }
                _ if IsDialogMessageW(h, &m) == 0 => {
                    TranslateMessage(&m);
                    DispatchMessageW(&m);
                }
                _ => {}
            }
        }
    }
    drop(send);
    let _ = worker.join();
}
