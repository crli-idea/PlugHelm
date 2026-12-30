use crate::session::App;
use crate::{ACTION, LIST, OPEN_SETTINGS, PROBE, Reply, Task, open_folder};
use windows_sys::Win32::{
    Foundation::*,
    System::SystemInformation::GetLocalTime,
    UI::{Controls::*, Input::KeyboardAndMouse::EnableWindow, WindowsAndMessaging::*},
};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

const APPS: isize = 0;
const HISTORY: isize = 1;

pub struct Page {
    h: HWND,
    apps: Vec<App>,
    tree: crate::tree::Tree,
    offset: usize,
    tab: isize,
    busy: bool,
}

impl Page {
    pub fn new(h: HWND) -> Self {
        let page = Self {
            h,
            apps: vec![],
            tree: crate::tree::Tree::attach(unsafe { GetDlgItem(h, 10) }),
            offset: 0,
            tab: APPS,
            busy: false,
        };
        for (i, label) in ["应用管理", "活动记录"].iter().enumerate() {
            let mut name = wide(label);
            let mut item = TCITEMW {
                mask: TCIF_TEXT,
                pszText: name.as_mut_ptr(),
                ..Default::default()
            };
            page.list(
                24,
                TCM_INSERTITEMW,
                i,
                std::ptr::from_mut(&mut item) as isize,
            );
        }
        page.render();
        page
    }
    fn text(&self, id: i32, s: &str) {
        unsafe {
            SetDlgItemTextW(self.h, id, wide(s).as_ptr());
        }
    }
    fn show(&self, id: i32, on: bool) {
        unsafe {
            ShowWindow(GetDlgItem(self.h, id), if on { SW_SHOW } else { SW_HIDE });
        }
    }
    fn enable(&self, id: i32, on: bool) {
        unsafe {
            EnableWindow(GetDlgItem(self.h, id), on as i32);
        }
    }
    fn list(&self, id: i32, msg: u32, w: usize, l: isize) -> isize {
        unsafe { SendDlgItemMessageW(self.h, id, msg, w, l) }
    }
    fn selected(&self) -> Option<&App> {
        self.apps.get(self.tree.selected()?)
    }
    fn record(&self, message: &str) {
        let mut t = SYSTEMTIME::default();
        unsafe { GetLocalTime(&mut t) };
        let row = wide(&format!(
            "{:02}:{:02}:{:02}    {message}",
            t.wHour, t.wMinute, t.wSecond
        ));
        self.list(30, LB_INSERTSTRING, 0, row.as_ptr() as isize);
        if self.list(30, LB_GETCOUNT, 0, 0) > 100 {
            self.list(30, LB_DELETESTRING, 100, 0);
        }
        self.list(30, LB_SETTOPINDEX, 0, 0);
        self.enable(31, true);
        self.text(15, message);
    }
    fn catalog(&mut self, data: &str) -> Result<String, &'static str> {
        let old = self.selected().map(|a| a.id.clone());
        self.apps = App::parse(data)?;
        let select = self
            .apps
            .iter()
            .position(|a| Some(&a.id) == old.as_ref())
            .unwrap_or_default();
        self.tree.rebuild(
            self.apps.iter().map(|a| (a.name(), a.groups.clone())),
            select,
        );
        self.offset = 0;
        Ok(format!("共 {} 个应用", self.apps.len()))
    }

    fn render(&self) {
        for id in [10, 11, 12, 13, 14, 16, 18, 20, 21, 22] {
            self.show(id, self.tab == APPS);
        }
        for id in [30, 31] {
            self.show(id, self.tab == HISTORY);
        }
        self.enable(31, self.list(30, LB_GETCOUNT, 0, 0) > 0);
        for id in [20, 22] {
            self.enable(id, !self.busy);
        }
        self.details();
    }

    fn details(&self) {
        let selected = self.selected();
        let count = selected.map_or(0, |a| a.actions().count());
        self.text(
            16,
            &selected
                .filter(|a| !a.version.is_empty())
                .map(|a| format!("版本 {}", a.version))
                .unwrap_or_default(),
        );
        self.text(18, selected.map_or("", App::status));
        self.text(
            11,
            if self.tree.group().is_some() {
                "分组信息"
            } else {
                "应用信息"
            },
        );
        if let Some(app) = selected {
            self.text(13, app.name());
            self.text(14, &app.id);
            self.text(
                12,
                if count == 0 {
                    "暂无可用操作"
                } else {
                    "应用操作"
                },
            );
        } else if let Some(path) = self.tree.group() {
            self.text(13, path.last().map_or("应用组", |(_, name)| name));
            self.text(
                14,
                &path
                    .iter()
                    .map(|(_, name)| name.as_str())
                    .collect::<Vec<_>>()
                    .join("  /  "),
            );
            let total = self
                .apps
                .iter()
                .filter(|a| a.groups.starts_with(path))
                .count();
            self.text(12, &format!("组内有 {total} 个应用"));
        } else {
            self.text(
                13,
                if self.busy {
                    "正在读取应用…"
                } else {
                    "暂无可用应用"
                },
            );
            self.text(14, "添加应用后刷新列表。");
            self.text(12, "");
        }
        self.buttons(selected, count);
    }
    fn buttons(&self, selected: Option<&App>, count: usize) {
        for i in 0..6 {
            let id = 100 + i;
            let action = selected.and_then(|a| a.actions().nth(self.offset + i as usize));
            if let Some((_, name)) = action {
                self.text(id, &name.replace('&', "&&"));
            }
            self.enable(id, !self.busy);
            self.show(id, self.tab == APPS && action.is_some());
        }
        self.show(23, self.tab == APPS && count > 6);
        self.text(
            23,
            if self.offset + 6 < count {
                "下一页 ›"
            } else {
                "返回首页"
            },
        );
    }

    pub fn choose(&mut self, id: usize, row: isize) -> Option<Task> {
        let (op, data, name) = match id {
            10 => {
                self.offset = 0;
                self.render();
                return None;
            }
            20 => (LIST, String::new(), "刷新应用".to_owned()),
            21 => {
                self.record(if open_folder().is_ok() {
                    "已请求打开应用目录"
                } else {
                    "无法打开应用目录"
                });
                return None;
            }
            22 => (PROBE, String::new(), "检查运行器".to_owned()),
            23 => {
                self.offset += 6;
                if self.offset >= self.selected()?.actions().count() {
                    self.offset = 0;
                }
                self.render();
                return None;
            }
            24 => {
                self.tab = self.list(24, TCM_GETCURSEL, 0, 0);
                self.render();
                return None;
            }
            25 => {
                unsafe {
                    MessageBoxW(
                        self.h,
                        wide("PlugHelm 应用管理\nWindows 原生界面  ·  会话 v1").as_ptr(),
                        wide("关于 PlugHelm").as_ptr(),
                        MB_ICONINFORMATION,
                    );
                }
                return None;
            }
            31 => {
                self.list(30, LB_RESETCONTENT, 0, 0);
                self.enable(31, false);
                self.text(15, "已清空活动记录");
                return None;
            }
            OPEN_SETTINGS | 100..=105 if self.tab == APPS && !self.busy => {
                let app = self.selected()?;
                let (key, label) = if id == OPEN_SETTINGS {
                    if row != self.tree.current() || app.status != "ready" {
                        return None;
                    }
                    let Some(settings) = app.settings() else {
                        self.text(15, "此应用未提供设置入口或未授权");
                        return None;
                    };
                    settings
                } else {
                    app.actions().nth(self.offset + id - 100)?
                };
                (ACTION, format!("{}/{key}", app.id), label.clone())
            }
            _ => return None,
        };
        if self.busy {
            return None;
        }
        self.busy = true;
        self.text(15, &format!("{name}…"));
        self.render();
        Some(Task { op, data, name })
    }

    pub fn finish(&mut self, task: Task, reply: Reply) {
        self.busy = false;
        let result = reply.and_then(|res| match task.op {
            LIST => self.catalog(&res),
            PROBE => Ok(format!("检查通过   ·   运行器 PID {}", res)),
            _ => Ok(format!("{}   ·   已完成", task.name)),
        });
        match result {
            Ok(msg) => self.record(&msg),
            Err(e) => {
                if task.op == LIST {
                    let _ = self.catalog("[]");
                }
                self.record(&format!("{} · {e}", task.name));
            }
        }
        self.render();
    }
}
