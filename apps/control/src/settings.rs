use crate::{APPLY, DEFAULTS, Session, resize, window_thread};
use windows_sys::Win32::{Foundation::*, UI::WindowsAndMessaging::*};

#[derive(Default)]
pub struct Settings(HWND);

impl Settings {
    /// 查询默认缩放值并更新管理窗口的缩放偏好。
    pub fn refresh(&self, owner: HWND, session: Session) {
        let value = session
            .request(plughelm_sdk::QUERY, "@ui.dpi.v1")
            .and_then(|s| {
                s.parse::<i32>()
                    .ok()
                    .filter(|n| matches!(n, 0 | 48..=960))
                    .ok_or("无效的默认 DPI")
            });
        unsafe { resize::set_default(owner, value.ok()) };
        if self.0.is_null() {
            return;
        }
        let info = match value {
            Ok(0) => "默认设置：跟随系统".into(),
            Ok(n) => format!("默认设置：固定为 {n} DPI"),
            Err(e) => format!("默认设置不可用（{e}）。继承时暂时跟随系统。"),
        };
        window_thread::Controls(self.0).text(42, &info);
    }

    /// 首次打开时创建设置页，再次打开时复用窗口。
    pub fn show(&mut self, owner: HWND, session: Session) {
        unsafe {
            if self.0.is_null() {
                let Ok(h) = window_thread::create_dialog(owner, 102, Some(dialog)) else {
                    return warn(owner, "无法打开管理窗口设置");
                };
                self.0 = h;
            }
            if IsWindowVisible(self.0) == 0 {
                self.refresh(owner, session);
                resize::begin_dpi(owner, GetDlgItem(self.0, 41));
                ShowWindow(self.0, SW_SHOW);
            }
            SetForegroundWindow(self.0);
        }
    }

    /// 保存可见设置页的缩放选择，失败时保留编辑内容。
    pub fn apply(&self, owner: HWND) {
        unsafe {
            if IsWindowVisible(self.0) != 0 {
                if let Err(e) = resize::save_dpi(owner, GetDlgItem(self.0, 41)) {
                    return warn(self.0, &format!("未保存：{e}"));
                }
                ShowWindow(self.0, SW_HIDE);
            }
        }
    }

    /// 让可见的设置页优先处理键盘导航。
    pub fn input(&self, msg: &MSG) -> bool {
        unsafe { IsWindowVisible(self.0) != 0 && IsDialogMessageW(self.0, msg) != 0 }
    }
}

/// 在设置页上提示读取或保存错误。
fn warn(owner: HWND, text: &str) {
    let title = windows_sys::w!("管理窗口设置");
    let text = window_thread::wide(text);
    unsafe { MessageBoxW(owner, text.as_ptr(), title, MB_ICONWARNING) };
}

/// 处理缩放设置页的确认、取消和关闭消息。
unsafe extern "system" fn dialog(h: HWND, msg: u32, w: WPARAM, _: LPARAM) -> isize {
    unsafe {
        match msg {
            WM_ACTIVATE if w as u16 != 0 => {
                PostMessageW(GetWindow(h, GW_OWNER), DEFAULTS, 0, 0);
                0
            }
            WM_COMMAND if w == 43 => {
                SendDlgItemMessageW(h, 41, CB_SETCURSEL, 0, 0);
                1
            }
            _ => window_thread::form_message(h, msg, w, APPLY),
        }
    }
}
