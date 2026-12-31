use crate::window_thread::{module, wide};
use crate::{MENU, OPEN, QUIT, RESTORE};
use logic::session::App;
use std::{
    io,
    ptr::{null, null_mut},
    sync::OnceLock,
};
use windows_sys::{
    Win32::{
        Foundation::*,
        UI::{
            HiDpi::*,
            Input::KeyboardAndMouse::{GetKeyState, VK_SHIFT},
            Shell::*,
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

pub const PRESS: u32 = WM_APP + 11;
pub const SINGLE: u32 = WM_APP + 6;
pub const DOUBLE: u32 = WM_APP + 7;
pub const RIGHT: u32 = WM_APP + 8;
pub const ICON_TIMER: usize = 1;
const CALLBACK: u32 = WM_APP + 10;
const ID: u32 = 1;
const KEY_SELECT: u32 = NIN_SELECT | 1;
static TASKBAR_CREATED: OnceLock<u32> = OnceLock::new();

/// 把隐藏窗口收到的系统事件转给入口消息循环。
unsafe extern "system" fn window(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let action = match msg {
        CALLBACK if (l as u32 >> 16) == ID => match l as u32 & 0xffff {
            WM_LBUTTONDOWN => PRESS,
            NIN_SELECT => SINGLE,
            WM_LBUTTONDBLCLK => DOUBLE,
            KEY_SELECT => OPEN,
            WM_CONTEXTMENU
                if unsafe { GetKeyState(VK_SHIFT as i32) } < 0 || w as u32 == u32::MAX =>
            {
                MENU
            }
            WM_CONTEXTMENU => RIGHT,
            _ => return 0,
        },
        WM_CLOSE => QUIT,
        _ if TASKBAR_CREATED.get() == Some(&msg) => RESTORE,
        _ => return unsafe { DefWindowProcW(hwnd, msg, w, l) },
    };
    unsafe { PostMessageW(hwnd, action, w, 0) };
    0
}

pub struct Tray {
    icon: NOTIFYICONDATAW,
    instance: HINSTANCE,
}

impl Tray {
    /// 注册窗口类并创建接收通知区域事件的窗口和图标。
    pub fn new() -> io::Result<Self> {
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            let class = w!("PlugHelm.Tray");
            let instance = module()?;
            let mut tray = Self {
                icon: NOTIFYICONDATAW::default(),
                instance,
            };
            let wc = WNDCLASSW {
                lpfnWndProc: Some(window),
                lpszClassName: class,
                hInstance: instance,
                ..Default::default()
            };
            if RegisterClassW(&wc) == 0 {
                return Err(io::Error::last_os_error());
            }
            // A hidden top-level window receives Explorer's broadcast; HWND_MESSAGE does not.
            let hwnd = CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class,
                w!("PlugHelm"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                null_mut(),
                null_mut(),
                instance,
                null(),
            );
            if hwnd.is_null() {
                return Err(io::Error::last_os_error());
            }
            let icon = &mut tray.icon;
            icon.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
            icon.hWnd = hwnd;
            icon.uID = ID;
            icon.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP;
            icon.uCallbackMessage = CALLBACK;
            icon.Anonymous.uVersion = NOTIFYICON_VERSION_4;
            icon.hIcon = LoadImageW(
                instance,
                1usize as _,
                IMAGE_ICON,
                GetSystemMetrics(SM_CXSMICON),
                GetSystemMetrics(SM_CYSMICON),
                LR_SHARED,
            );
            if icon.hIcon.is_null() {
                return Err(io::Error::last_os_error());
            }
            for (dest, unit) in icon.szTip.iter_mut().zip("PlugHelm".encode_utf16()) {
                *dest = unit;
            }
            Ok(tray)
        }
    }

    /// 返回接收通知消息的窗口句柄。
    pub fn handle(&self) -> HWND {
        self.icon.hWnd
    }

    /// 更新或补注册通知图标并设置回调版本，失败时安排重试。
    pub fn register(&self) {
        unsafe {
            let hwnd = self.icon.hWnd;
            let present = Shell_NotifyIconW(NIM_MODIFY, &self.icon) != 0
                || Shell_NotifyIconW(NIM_ADD, &self.icon) != 0;
            if present && Shell_NotifyIconW(NIM_SETVERSION, &self.icon) != 0 {
                KillTimer(hwnd, ICON_TIMER);
            } else if SetTimer(hwnd, ICON_TIMER, 2000, None) == 0 {
                PostMessageW(hwnd, QUIT, 0, 0);
            }
        }
    }

    /// 在点击位置构造分组菜单，取回所选动作后释放菜单。
    pub fn menu(&self, pos: usize, enabled: bool, apps: Vec<App>) -> Option<String> {
        unsafe {
            let hwnd = self.icon.hWnd;
            let menu = CreatePopupMenu();
            if menu.is_null() {
                return None;
            }
            let state = if enabled { MF_STRING } else { MF_GRAYED };
            AppendMenuW(menu, state, OPEN as usize, w!("打开管理界面"));
            SetMenuDefaultItem(menu, OPEN, 0);
            let mut targets = Vec::new();
            for app in apps {
                let submenu = CreatePopupMenu();
                if submenu.is_null() {
                    continue;
                }
                for (key, label) in &app.actions {
                    let label = wide(&label.replace('&', "&&"));
                    if AppendMenuW(submenu, MF_STRING, 100 + targets.len(), label.as_ptr()) != 0 {
                        targets.push(app.route(key));
                    }
                }
                let title = wide(&app.name.replace('&', "&&"));
                if AppendMenuW(menu, MF_POPUP, submenu as usize, title.as_ptr()) == 0 {
                    DestroyMenu(submenu);
                }
            }
            AppendMenuW(menu, MF_SEPARATOR, 0, null());
            AppendMenuW(menu, MF_STRING, QUIT as usize, w!("退出 PlugHelm"));
            let mut at = crate::window_thread::mouse_point(pos);
            if at.x == -1 && at.y == -1 {
                GetCursorPos(&mut at);
            }
            SetForegroundWindow(hwnd);
            let flags = TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN | TPM_RIGHTALIGN;
            let command = TrackPopupMenu(menu, flags, at.x, at.y, 0, hwnd, null()) as u32;
            DestroyMenu(menu);
            PostMessageW(hwnd, WM_NULL, 0, 0);
            if let Some(index) = command.checked_sub(100)
                && (index as usize) < targets.len()
            {
                return Some(targets.swap_remove(index as usize));
            }
            if matches!(command, OPEN | QUIT) {
                PostMessageW(hwnd, command, 0, 0);
            } else {
                Shell_NotifyIconW(NIM_SETFOCUS, &self.icon);
            }
            None
        }
    }
}

impl Drop for Tray {
    /// 撤销通知图标并释放本实例持有的窗口资源。
    fn drop(&mut self) {
        unsafe {
            if !self.icon.hWnd.is_null() {
                Shell_NotifyIconW(NIM_DELETE, &self.icon);
                DestroyWindow(self.icon.hWnd);
            }
            UnregisterClassW(w!("PlugHelm.Tray"), self.instance);
        }
    }
}

/// 向用户显示入口操作失败的原因。
pub fn warn(message: &str) {
    let text = wide(message);
    unsafe {
        MessageBoxW(null_mut(), text.as_ptr(), w!("PlugHelm"), MB_ICONWARNING);
    }
}
