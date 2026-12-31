use crate::window_thread::wide;
mod resize {
    include!(concat!(env!("OUT_DIR"), "/resize.rs"));
}
use crate::{
    shell::{self, DOUBLE, PRESS, RIGHT, SINGLE},
    window_thread,
};
use logic::{
    clicks::{Clicks, Decision},
    config::{Config, DEFAULTS},
    session::Menu,
};
use std::{io, path::PathBuf, ptr::null_mut, time::Instant};
use windows_sys::Win32::{
    Foundation::*,
    UI::{Input::KeyboardAndMouse::GetDoubleClickTime, WindowsAndMessaging::*},
};

pub const SETTINGS: u32 = WM_APP + 5;
pub const APPLY: u32 = WM_APP + 9;
pub const RESET: u32 = WM_APP + 13;
pub const TIMER: usize = 3;
pub struct Mouse {
    config: Config,
    dpi_file: PathBuf,
    clicks: Clicks,
    dialog: HWND,
    choices: Vec<String>,
}

impl Mouse {
    /// 载入鼠标配置并确定该窗口的私有缩放文件。
    pub fn load(path: PathBuf) -> io::Result<Self> {
        Ok(Self {
            dpi_file: path.with_file_name("data").join("window-dpi"),
            config: Config::load(path)?,
            clicks: Default::default(),
            dialog: null_mut(),
            choices: vec![],
        })
    }

    /// 将通知区域消息和定时器事件解析成已绑定动作及点击位置。
    pub fn resolve(&mut self, h: HWND, msg: u32, pos: usize) -> Option<(&str, usize)> {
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
        Some((&keys[key], at))
    }

    /// 显示设置错误，或清除上次的提示。
    fn feedback(&self, error: Option<&str>) {
        let controls = window_thread::Controls(self.dialog);
        if let Some(text) = error {
            controls.text(48, text);
        }
        controls.show(46, error.is_none());
        controls.show(48, error.is_some());
    }

    /// 返回供其他窗口继承的默认缩放值。
    pub fn default_dpi(&self) -> i32 {
        self.config.dpi
    }

    /// 把编辑控件恢复到默认选项，等待用户确认。
    pub fn reset(&self) {
        self.feedback(None);
        unsafe {
            SetDlgItemInt(self.dialog, 44, 0, 0);
            SendDlgItemMessageW(self.dialog, 49, CB_SETCURSEL, 0, 0);
            SendDlgItemMessageW(self.dialog, 50, BM_SETCHECK, 0, 0);
        }
        self.select(DEFAULTS);
    }

    /// 按动作键恢复三种鼠标手势的选中项。
    fn select(&self, keys: [&str; 3]) {
        for (i, key) in keys.into_iter().enumerate() {
            if let Some(index) = self.choices.iter().position(|id| id == key) {
                unsafe { SendDlgItemMessageW(self.dialog, 40 + i as i32, CB_SETCURSEL, index, 0) };
            }
        }
    }

    /// 用最新菜单填充下拉框，并保留下标对应的动作键。
    fn populate(&mut self, menus: Vec<Menu>) {
        let h = self.dialog;
        self.choices.clear();
        for id in 40..=42 {
            unsafe { SendDlgItemMessageW(h, id, CB_RESETCONTENT, 0, 0) };
        }
        // Unsorted combos share indices. Only double-click has the final "same" row.
        let add = |keys: &mut Vec<String>, key: String, label: &str| {
            let text = wide(label);
            for id in 40..=42 {
                if id == 41 || key != "same" {
                    unsafe { SendDlgItemMessageW(h, id, CB_ADDSTRING, 0, text.as_ptr() as _) };
                }
            }
            keys.push(key);
        };
        add(&mut self.choices, "open".into(), "打开管理界面");
        add(&mut self.choices, "menu".into(), "显示托盘菜单");
        add(&mut self.choices, "none".into(), "不执行操作");
        for (app, actions) in menus {
            for (key, label) in actions {
                add(&mut self.choices, key, &format!("{app}  ·  {label}"));
            }
        }
        for key in &self.config.keys {
            if key != "same" && !self.choices.contains(key) {
                add(&mut self.choices, key.clone(), &format!("不可用：{key}"));
            }
        }
        add(&mut self.choices, "same".into(), "跟随单击（单击立即响应）");
        self.select(self.config.keys.each_ref().map(String::as_str));
    }

    /// 打开或激活鼠标设置页，避免覆盖正在编辑的选项。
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
                let Ok(dlg) = window_thread::create_dialog(h, 201, Some(dialog)) else {
                    return shell::warn("无法打开鼠标设置");
                };
                self.dialog = dlg;
                resize::remember_dpi(self.dialog, self.dpi_file.clone());
            }
            resize::set_default(self.dialog, Some(self.config.dpi));
            resize::begin_dpi(self.dialog, GetDlgItem(self.dialog, 49));
            let caption = if self.config.dpi == 0 {
                "将当前 DPI 设为所有应用的默认值".to_owned()
            } else {
                format!("所有应用默认固定为 {} DPI", self.config.dpi)
            };
            window_thread::Controls(self.dialog).text(50, &caption);
            let fixed = self.config.dpi != 0;
            SendDlgItemMessageW(self.dialog, 50, BM_SETCHECK, fixed.into(), 0);
            self.feedback(None);
            self.populate(menus);
            SetDlgItemInt(self.dialog, 44, self.config.delay, 0);
            ShowWindow(self.dialog, SW_SHOW);
            SetForegroundWindow(self.dialog);
        }
    }
    /// 把对话框键盘消息交给可见的设置窗口。
    pub fn handle(&self, msg: &MSG) -> bool {
        unsafe {
            IsWindowVisible(self.dialog) != 0
                && (resize::input(self.dialog, msg) || IsDialogMessageW(self.dialog, msg) != 0)
        }
    }
    /// 读取并校验编辑值，保存成功后关闭设置页，失败时显示原因。
    pub fn apply(&mut self) {
        let h = self.dialog;
        if unsafe { IsWindowVisible(h) } == 0 {
            return;
        }
        let keys = std::array::from_fn(|i| {
            let n = unsafe { SendDlgItemMessageW(h, 40 + i as i32, CB_GETCURSEL, 0, 0) };
            self.choices
                .get(n as usize)
                .unwrap_or(&self.config.keys[i])
                .clone()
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

/// 处理设置控件命令并把需访问配置的操作交给所属线程。
unsafe extern "system" fn dialog(h: HWND, msg: u32, w: usize, l: isize) -> isize {
    unsafe {
        if resize::handle(h, msg, w, l) {
            return 1;
        }
        if msg == WM_COMMAND && w == 43 {
            PostMessageW(GetWindow(h, GW_OWNER), RESET, 0, 0);
            return 1;
        }
        window_thread::form_message(h, msg, w, APPLY)
    }
}
