use crate::{OPEN_SETTINGS, open_folder};
use logic::session::App;
use plughelm_sdk::{ACTION, LIST, PROBE};
use windows_sys::Win32::{
    Foundation::*,
    System::SystemInformation::GetLocalTime,
    UI::{Controls::*, WindowsAndMessaging::*},
};

use crate::window_thread::{Controls, wide};

const APPS: isize = 0;
const HISTORY: isize = 1;

type Reply = Result<String, &'static str>;

struct Task {
    op: u8,
    data: String,
    name: String,
}

pub struct Page {
    ui: Controls,
    apps: Vec<App>,
    tree: crate::tree::Tree,
    offset: usize,
    tab: isize,
    worker: crate::window_thread::Task<(Task, Reply)>,
}

impl Page {
    /// 绑定管理页控件并初始化列表、分页和任务状态。
    pub fn new(h: HWND) -> Self {
        let page = Self {
            ui: Controls(h),
            apps: vec![],
            tree: crate::tree::Tree::attach(unsafe { GetDlgItem(h, 10) }),
            offset: 0,
            tab: APPS,
            worker: Default::default(),
        };
        for (i, label) in ["应用管理", "活动记录"].iter().enumerate() {
            let mut name = wide(label);
            let mut item = TCITEMW {
                mask: TCIF_TEXT,
                pszText: name.as_mut_ptr(),
                ..Default::default()
            };
            page.list(24, TCM_INSERTITEMW, i, &raw mut item as isize);
        }
        page.render();
        page
    }
    /// 向指定列表控件发送消息并取回结果。
    fn list(&self, id: i32, msg: u32, w: usize, l: isize) -> isize {
        unsafe { SendDlgItemMessageW(self.ui.0, id, msg, w, l) }
    }
    /// 从当前树节点取得对应的应用记录。
    fn selected(&self) -> Option<&App> {
        self.apps.get(self.tree.selected()?)
    }
    /// 为操作消息附加本地时间并显示在记录列表。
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
        self.ui.enable(31, true);
        self.ui.text(15, message);
    }
    /// 用新清单重建应用树，优先按标识保留原来的选择。
    fn catalog(&mut self, data: &str) -> Result<String, &'static str> {
        let old = self.selected().map(|a| a.id.clone());
        self.apps = App::parse(data)?;
        let select = self
            .apps
            .iter()
            .position(|a| Some(&a.id) == old.as_ref())
            .unwrap_or_default();
        self.tree
            .rebuild(self.apps.iter().map(|a| (a.name(), &a.groups)), select);
        self.offset = 0;
        Ok(format!("共 {} 个应用", self.apps.len()))
    }

    /// 根据当前标签页切换控件并更新详情。
    fn render(&self) {
        for id in [10, 11, 12, 13, 14, 16, 18, 20, 21, 22] {
            self.ui.show(id, self.tab == APPS);
        }
        for id in [30, 31] {
            self.ui.show(id, self.tab == HISTORY);
        }
        self.ui.enable(31, self.list(30, LB_GETCOUNT, 0, 0) > 0);
        for id in [20, 22] {
            self.ui.enable(id, !self.worker.busy());
        }
        self.details();
    }

    /// 根据选中的分组或应用及任务状态刷新右侧内容。
    fn details(&self) {
        let app = self.selected();
        self.ui.text(18, app.map_or("", App::status));
        let version = app
            .filter(|a| !a.version.is_empty())
            .map(|a| format!("版本 {}", a.version));
        self.ui.text(16, version.as_deref().unwrap_or_default());
        if let Some(a) = app {
            self.ui.text(11, "应用信息");
            self.ui.text(13, a.name());
            self.ui.text(14, &a.id);
            let caption = match a.actions().next() {
                Some(_) => "应用操作",
                None => "暂无可用操作",
            };
            self.ui.text(12, caption);
        } else if let Some(path) = self.tree.group() {
            self.ui.text(11, "分组信息");
            let names: Vec<_> = path.iter().map(|(_, s)| s.as_str()).collect();
            let count = self
                .apps
                .iter()
                .filter(|a| a.groups.starts_with(path))
                .count();
            self.ui.text(13, names.last().unwrap_or(&"应用组"));
            self.ui.text(14, &names.join("  /  "));
            self.ui.text(12, &format!("组内有 {count} 个应用"));
        } else {
            self.ui.text(11, "应用信息");
            let status = if self.worker.busy() {
                "正在读取应用…"
            } else {
                "暂无可用应用"
            };
            self.ui.text(13, status);
            self.ui.text(14, "添加应用后刷新列表。");
            self.ui.text(12, "");
        }
        self.buttons(app);
    }

    /// 将当前页的可用动作绑定到按钮，隐藏多余按钮。
    fn buttons(&self, app: Option<&App>) {
        let mut actions = app.into_iter().flat_map(App::actions).skip(self.offset);
        for id in 100..=105 {
            let action = actions.next();
            if let Some((_, name)) = action {
                self.ui.text(id, &name.replace('&', "&&"));
            }
            self.ui.enable(id, !self.worker.busy());
            self.ui.show(id, self.tab == APPS && action.is_some());
        }
        let more = actions.next().is_some();
        self.ui
            .show(23, self.tab == APPS && (more || self.offset != 0));
        let label = if more {
            "下一页 ›"
        } else {
            "返回首页"
        };
        self.ui.text(23, label);
    }

    /// 把控件操作解析为后台任务，忙碌或选择无效时拒绝提交。
    fn request(&self, id: usize, row: isize) -> Option<Task> {
        if self.worker.busy() {
            return None;
        }
        let (op, data, name) = match id {
            20 => (LIST, String::new(), "刷新应用".to_owned()),
            22 => (PROBE, String::new(), "检查运行器".to_owned()),
            OPEN_SETTINGS | 100..=105 if self.tab == APPS => {
                let app = self.selected()?;
                let (key, label) = if id == OPEN_SETTINGS {
                    if row != self.tree.current() || app.status != "ready" {
                        return None;
                    }
                    let Some(settings) = app.settings() else {
                        self.ui.text(15, "此应用未提供设置入口");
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
        Some(Task { op, data, name })
    }

    /// 处理本地导航，或将需要宿主响应的操作交给后台执行。
    pub fn submit(&mut self, session: crate::Session, id: usize, row: isize) {
        match id {
            10 => self.offset = 0,
            21 => self.record(if open_folder().is_ok() {
                "已请求打开应用目录"
            } else {
                "无法打开应用目录"
            }),
            23 => {
                let Some(app) = self.selected() else { return };
                let pages = app.actions().count().div_ceil(6).max(1);
                self.offset = (self.offset + 6) % (pages * 6);
            }
            24 => self.tab = self.list(24, TCM_GETCURSEL, 0, 0),
            25 => unsafe {
                let text = windows_sys::w!("PlugHelm 应用管理\nWindows 原生界面  ·  会话 v1");
                let title = windows_sys::w!("关于 PlugHelm");
                MessageBoxW(self.ui.0, text, title, MB_ICONINFORMATION);
            },
            31 => {
                self.list(30, LB_RESETCONTENT, 0, 0);
                self.ui.text(15, "已清空活动记录");
            }
            _ => {
                let Some(task) = self.request(id, row) else {
                    return;
                };
                self.ui.text(15, &format!("{}…", task.name));
                let run = move || {
                    let reply = session.request(task.op, &task.data);
                    (task, reply)
                };
                let sent = self.worker.submit(self.ui.0 as usize, crate::DONE, run);
                if sent.is_err() {
                    self.record("后台任务失败，请重试");
                }
            }
        }
        self.render();
    }

    /// 取回已完成的任务，更新清单或显示错误并恢复交互。
    pub fn complete(&mut self) {
        let Some(result) = self.worker.take() else {
            return;
        };
        let Ok((task, reply)) = result else {
            self.record("后台任务失败，请重试");
            self.render();
            return;
        };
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
