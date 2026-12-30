mod resize {
    include!(concat!(env!("OUT_DIR"), "/resize.rs"));
}
use crate::{
    config::{Config, DEFAULTS},
    session::Menu,
    shell,
};
use std::{io, path::PathBuf, ptr::null_mut, time::Instant};
use windows_sys::Win32::{
    Foundation::*,
    UI::{Input::KeyboardAndMouse::GetDoubleClickTime, WindowsAndMessaging::*},
};

pub const SETTINGS: u32 = WM_APP + 5;
pub const SINGLE: u32 = WM_APP + 6;
pub const DOUBLE: u32 = WM_APP + 7;
pub const RIGHT: u32 = WM_APP + 8;
pub const APPLY: u32 = WM_APP + 9;
pub const RESET: u32 = WM_APP + 13;
pub const PRESS: u32 = WM_APP + 11;
pub const TIMER: usize = 3;
pub struct Mouse {
    config: Config,
    dpi_file: PathBuf,
    clicks: crate::clicks::Clicks,
    dialog: HWND,
    choices: Vec<(String, String)>,
}

impl Mouse {
    pub fn load(path: PathBuf) -> io::Result<Self> {
        Ok(Self {
            dpi_file: path.with_file_name("data").join("window-dpi"),
            config: Config::load(path)?,
            clicks: Default::default(),
            dialog: null_mut(),
            choices: vec![],
        })
    }

    pub fn resolve(&mut self, h: HWND, msg: u32, pos: usize) -> Option<(String, usize)> {
        use crate::clicks::Decision;
        let now = Instant::now();
        let clicks = &mut self.clicks;
        let keys = &self.config.keys;
        let system = unsafe { GetDoubleClickTime() };
        let (key, at) = match msg {
            PRESS => {
                clicks.press(now);
                return None;
            }
            SINGLE => match clicks.release(now, pos, keys, self.config.delay, system) {
                Decision::Ignore => return None,
                Decision::Single => (0, pos),
                Decision::Wait(delay) => {
                    if unsafe { SetTimer(h, TIMER, delay, None) } != 0 {
                        return None;
                    }
                    (0, clicks.expire()?)
                }
            },
            WM_TIMER if pos == TIMER => {
                unsafe {
                    KillTimer(h, TIMER);
                }
                (0, clicks.expire()?)
            }
            DOUBLE | RIGHT => {
                unsafe {
                    KillTimer(h, TIMER);
                }
                (clicks.interrupt(now, msg == DOUBLE, system)?, pos)
            }
            _ => return None,
        };
        Some((keys[key].clone(), at))
    }

    fn feedback(&self, error: Option<&str>) {
        unsafe {
            if let Some(text) = error {
                let label: Vec<_> = text.encode_utf16().chain([0]).collect();
                SetDlgItemTextW(self.dialog, 48, label.as_ptr());
            }
            for (id, on) in [(46, error.is_none()), (48, error.is_some())] {
                ShowWindow(
                    GetDlgItem(self.dialog, id),
                    if on { SW_SHOW } else { SW_HIDE },
                );
            }
        }
    }

    pub fn default_dpi(&self) -> i32 {
        self.config.dpi
    }

    pub fn reset(&self) {
        self.feedback(None);
        unsafe {
            SetDlgItemInt(self.dialog, 44, 0, 0);
            SendDlgItemMessageW(self.dialog, 49, CB_SETCURSEL, 0, 0);
            SendDlgItemMessageW(self.dialog, 50, BM_SETCHECK, 0, 0);
            for (i, key) in DEFAULTS.iter().enumerate() {
                let combo = GetDlgItem(self.dialog, 40 + i as i32);
                for index in 0..SendMessageW(combo, CB_GETCOUNT, 0, 0) {
                    let n = SendMessageW(combo, CB_GETITEMDATA, index as usize, 0);
                    if self
                        .choices
                        .get(n as usize)
                        .is_some_and(|(id, _)| id == key)
                    {
                        SendMessageW(combo, CB_SETCURSEL, index as usize, 0);
                        break;
                    }
                }
            }
        }
    }

    pub fn settings(&mut self, h: HWND, menus: Vec<Menu>) {
        unsafe {
            if IsWindowVisible(self.dialog) != 0 {
                SetForegroundWindow(self.dialog);
                return;
            }
            if let Err(e) = self.config.reload() {
                shell::warn(&format!("无法读取 config.yml：{e}"));
                return;
            }
            if self.dialog.is_null() {
                let Ok(module) = shell::module() else { return };
                self.dialog = create_settings(module, h);
                if self.dialog.is_null() {
                    shell::warn("无法打开鼠标设置");
                    return;
                }
                resize::remember_dpi(self.dialog, self.dpi_file.clone());
            }
            resize::set_default(self.dialog, Some(self.config.dpi));
            resize::begin_dpi(self.dialog, GetDlgItem(self.dialog, 49));
            let caption = if self.config.dpi == 0 {
                "将当前 DPI 设为所有应用的默认值".to_owned()
            } else {
                format!("所有应用默认固定为 {} DPI", self.config.dpi)
            };
            let label: Vec<_> = caption.encode_utf16().chain([0]).collect();
            SetDlgItemTextW(self.dialog, 50, label.as_ptr());
            SendDlgItemMessageW(
                self.dialog,
                50,
                BM_SETCHECK,
                (self.config.dpi != 0) as usize,
                0,
            );
            self.feedback(None);
            self.choices = vec![
                ("open".into(), "打开管理界面".into()),
                ("menu".into(), "显示托盘菜单".into()),
                ("none".into(), "不执行操作".into()),
            ];
            for (app, actions) in menus {
                for (key, name) in actions {
                    self.choices.push((key, format!("{app}  ·  {name}")));
                }
            }
            for key in &self.config.keys {
                if key != "same" && !self.choices.iter().any(|(id, _)| id == key) {
                    self.choices.push((key.clone(), format!("不可用：{key}")));
                }
            }
            self.choices
                .push(("same".into(), "跟随单击（单击立即响应）".into()));
            for (i, key) in self.config.keys.iter().enumerate() {
                let combo = GetDlgItem(self.dialog, 40 + i as i32);
                SendMessageW(combo, CB_RESETCONTENT, 0, 0);
                for (choice, (id, label)) in self.choices.iter().enumerate() {
                    if i != 1 && id == "same" {
                        continue;
                    }
                    let text: Vec<_> = label.encode_utf16().chain([0]).collect();
                    let index = SendMessageW(combo, CB_ADDSTRING, 0, text.as_ptr() as isize);
                    SendMessageW(combo, CB_SETITEMDATA, index as usize, choice as isize);
                    if id == key {
                        SendMessageW(combo, CB_SETCURSEL, index as usize, 0);
                    }
                }
            }
            SetDlgItemInt(self.dialog, 44, self.config.delay, 0);
            ShowWindow(self.dialog, SW_SHOW);
            SetForegroundWindow(self.dialog);
        }
    }
    pub fn handle(&self, msg: &MSG) -> bool {
        unsafe {
            IsWindowVisible(self.dialog) != 0
                && (resize::input(self.dialog, msg) || IsDialogMessageW(self.dialog, msg) != 0)
        }
    }
    pub fn apply(&mut self) {
        let h = self.dialog;
        if unsafe { IsWindowVisible(h) } == 0 {
            return;
        }
        let keys = std::array::from_fn(|i| {
            let n = unsafe { SendDlgItemMessageW(h, 40 + i as i32, CB_GETCURSEL, 0, 0) };
            let choice =
                unsafe { SendDlgItemMessageW(h, 40 + i as i32, CB_GETITEMDATA, n as usize, 0) };
            self.choices
                .get(choice as usize)
                .map_or_else(|| self.config.keys[i].clone(), |p| p.0.clone())
        });
        let mut ok = 0;
        let delay = unsafe { GetDlgItemInt(h, 44, &mut ok, 0) };
        if ok == 0 {
            self.feedback(Some("双击间隔必须为整数。"));
            return;
        }
        let dpi = if unsafe { SendDlgItemMessageW(h, 50, BM_GETCHECK, 0, 0) } == 0 {
            0
        } else if self.config.dpi > 0 {
            self.config.dpi
        } else {
            unsafe { windows_sys::Win32::UI::HiDpi::GetDpiForWindow(h) as i32 }
        };
        let edited =
            self.config.keys != keys || self.config.delay != delay || self.config.dpi != dpi;
        if edited && let Err(e) = self.config.save(keys, delay, dpi) {
            self.feedback(Some(&format!("未保存：{e}")));
            return;
        }
        let result = unsafe { resize::save_dpi(h, GetDlgItem(h, 49)) };
        unsafe { resize::set_default(h, Some(dpi)) };
        if let Err(e) = result {
            let saved = if edited {
                "默认设置已保存，"
            } else {
                ""
            };
            self.feedback(Some(&format!("{saved}本窗口 DPI 未保存：{e}")));
            return;
        }
        unsafe {
            ShowWindow(h, SW_HIDE);
        }
    }
}

unsafe fn create_settings(module: HMODULE, owner: HWND) -> HWND {
    unsafe {
        let dlg = CreateDialogParamW(module, 201usize as _, owner, Some(dialog), 0);
        if !dlg.is_null() {
            let icon = LoadIconW(module, 1usize as _);
            for kind in [ICON_BIG, ICON_SMALL] {
                SendMessageW(dlg, WM_SETICON, kind as usize, icon as isize);
            }
        }
        dlg
    }
}

unsafe extern "system" fn dialog(h: HWND, msg: u32, w: usize, l: isize) -> isize {
    unsafe {
        if resize::handle(h, msg, w, l) {
            return 1;
        }
        match msg {
            WM_INITDIALOG => return 1,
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
                PostMessageW(GetWindow(h, GW_OWNER), RESET, 0, 0);
            }
            _ => return 0,
        }
        1
    }
}
