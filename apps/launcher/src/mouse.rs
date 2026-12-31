use crate::native::{self, resize};
use crate::window_thread::wide;
use crate::{
    shell::{self, DOUBLE, PRESS, RIGHT, SINGLE},
    window_thread,
};
use logic::{
    clicks::{Clicks, Decision},
    config::{Config, DEFAULTS},
    session::App,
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
    fn populate(&mut self, menus: Vec<App>) {
        let h = self.dialog;
        let choices = &mut self.choices;
        choices.clear();
        for id in 40..=42 {
            unsafe { SendDlgItemMessageW(h, id, CB_RESETCONTENT, 0, 0) };
        }
        // 三个下拉框共用下标，只有双击多出末尾的“跟随单击”。
        let add = |keys: &mut Vec<String>, key: String, label: &str| {
            let text = wide(label);
            for id in 40..=42 {
                if id == 41 || key != "same" {
                    unsafe { SendDlgItemMessageW(h, id, CB_ADDSTRING, 0, text.as_ptr() as _) };
                }
            }
            keys.push(key);
        };
        add(choices, "open".into(), "打开管理界面");
        add(choices, "menu".into(), "显示托盘菜单");
        add(choices, "none".into(), "不执行操作");
        for app in menus {
            for (key, label) in &app.actions {
                add(
                    choices,
                    app.route(key),
                    &format!("{}  ·  {label}", app.name),
                );
            }
        }
        for key in &self.config.keys {
            if key != "same" && !choices.contains(key) {
                add(choices, key.clone(), &format!("不可用：{key}"));
            }
        }
        add(choices, "same".into(), "跟随单击（单击立即响应）");
        self.select(self.config.keys.each_ref().map(String::as_str));
    }

    /// 打开或激活鼠标设置页，避免覆盖正在编辑的选项。
    pub fn settings(&mut self, h: HWND, menus: Vec<App>) {
        unsafe {
            let prepare = || {
                self.config
                    .reload()
                    .map_err(|e| io::Error::other(format!("无法读取 config.yml：{e}")))
            };
            let dlg = match window_thread::open_form(self.dialog, h, 201, Some(dialog), prepare) {
                Ok(Some(dlg)) => dlg,
                Ok(None) => return,
                Err(e) => return shell::warn(&e.to_string()),
            };
            if self.dialog.is_null() {
                resize::remember_dpi(dlg, self.dpi_file.clone());
            }
            self.dialog = dlg;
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
            window_thread::Controls(dlg).present(SW_SHOW);
        }
    }
    /// 把对话框键盘消息交给可见的设置窗口。
    pub fn handle(&self, msg: &MSG) -> bool {
        unsafe { IsWindowVisible(self.dialog) != 0 && native::input(self.dialog, msg) }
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
            return self.feedback(Some("双击间隔必须为整数。"));
        }
        let fixed = unsafe { SendDlgItemMessageW(h, 50, BM_GETCHECK, 0, 0) } != 0;
        let screen = unsafe { windows_sys::Win32::UI::HiDpi::GetDpiForWindow(h) } as i32;
        let edited = match self.config.apply(keys, delay, fixed, screen) {
            Ok(edited) => edited,
            Err(e) => return self.feedback(Some(&format!("未保存：{e}"))),
        };
        let result = unsafe { resize::save_dpi(h, GetDlgItem(h, 49)) };
        unsafe { resize::set_default(h, Some(self.config.dpi)) };
        if let Err(e) = result {
            let reason = match edited {
                true => "默认设置已保存，本窗口 DPI 未保存",
                false => "本窗口 DPI 未保存",
            };
            return self.feedback(Some(&format!("{reason}：{e}")));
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
