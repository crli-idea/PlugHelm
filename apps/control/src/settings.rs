use crate::{APPLY, DEFAULTS, Session, resize};
use windows_sys::Win32::{Foundation::*, UI::WindowsAndMessaging::*};

pub struct Settings {
    owner: HWND,
    module: HINSTANCE,
    session: Session,
    dialog: HWND,
}

impl Settings {
    pub fn new(owner: HWND, module: HINSTANCE, session: Session) -> Self {
        Self {
            owner,
            module,
            session,
            dialog: std::ptr::null_mut(),
        }
    }

    pub fn refresh(&self) {
        let value = self.session.request(9, "@ui.dpi.v1").and_then(|s| {
            s.parse::<i32>()
                .ok()
                .filter(|n| matches!(n, 0 | 48..=960))
                .ok_or("无效的默认 DPI")
        });
        unsafe { resize::set_default(self.owner, value.ok()) };
        if self.dialog.is_null() {
            return;
        }
        let info = match value {
            Ok(0) => "默认设置：跟随系统".into(),
            Ok(n) => format!("默认设置：固定为 {n} DPI"),
            Err(e) => format!("默认设置不可用（{e}）。继承时暂时跟随系统。"),
        };
        let text: Vec<_> = info.encode_utf16().chain([0]).collect();
        unsafe { SetDlgItemTextW(self.dialog, 42, text.as_ptr()) };
    }

    pub fn show(&mut self) {
        unsafe {
            if self.dialog.is_null() {
                self.dialog =
                    CreateDialogParamW(self.module, 102usize as _, self.owner, Some(dialog), 0);
                if self.dialog.is_null() {
                    MessageBoxW(
                        self.owner,
                        windows_sys::w!("无法打开管理窗口设置"),
                        windows_sys::w!("PlugHelm"),
                        MB_ICONWARNING,
                    );
                    return;
                }
                for kind in [ICON_SMALL, ICON_BIG] {
                    let icon = SendMessageW(self.owner, WM_GETICON, kind as usize, 0);
                    SendMessageW(self.dialog, WM_SETICON, kind as usize, icon);
                }
            }
            if IsWindowVisible(self.dialog) == 0 {
                self.refresh();
                resize::begin_dpi(self.owner, GetDlgItem(self.dialog, 41));
                ShowWindow(self.dialog, SW_SHOW);
            }
            SetForegroundWindow(self.dialog);
        }
    }

    pub fn apply(&self) {
        unsafe {
            if IsWindowVisible(self.dialog) == 0 {
                return;
            }
            if let Err(e) = resize::save_dpi(self.owner, GetDlgItem(self.dialog, 41)) {
                let text: Vec<_> = format!("未保存：{e}").encode_utf16().chain([0]).collect();
                MessageBoxW(
                    self.dialog,
                    text.as_ptr(),
                    windows_sys::w!("管理窗口设置"),
                    MB_ICONWARNING,
                );
                return;
            }
            ShowWindow(self.dialog, SW_HIDE);
        }
    }

    pub fn input(&self, msg: &MSG) -> bool {
        unsafe { IsWindowVisible(self.dialog) != 0 && IsDialogMessageW(self.dialog, msg) != 0 }
    }
}

// The owner handles persistence on its message loop and destroys its owned dialog on exit.
unsafe extern "system" fn dialog(h: HWND, msg: u32, w: WPARAM, _: LPARAM) -> isize {
    unsafe {
        match msg {
            WM_INITDIALOG => return 1,
            WM_ACTIVATE if w & 0xffff != 0 => {
                PostMessageW(GetWindow(h, GW_OWNER), DEFAULTS, 0, 0);
                return 0;
            }
            WM_CLOSE => {
                ShowWindow(h, SW_HIDE);
            }
            WM_COMMAND if w == IDCANCEL as usize => {
                ShowWindow(h, SW_HIDE);
            }
            WM_COMMAND if w == IDOK as usize => {
                PostMessageW(GetWindow(h, GW_OWNER), APPLY, 0, 0);
            }
            WM_COMMAND if w == 43 => {
                SendDlgItemMessageW(h, 41, CB_SETCURSEL, 0, 0);
            }
            _ => return 0,
        }
    }
    1
}
