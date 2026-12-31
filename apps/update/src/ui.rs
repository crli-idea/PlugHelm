use crate::{
    controls::*,
    native::window_thread::{Controls, Ready, Task, pump},
    native::{self, Dialog, wide},
};

use logic::{Command, Items, Output, Service, source};
use std::sync::Arc;
use windows_sys::Win32::{
    Foundation::*,
    UI::{Input::KeyboardAndMouse::SetFocus, WindowsAndMessaging::*},
};

pub(super) const SHOW: u32 = WM_APP + 1;
const COMMAND: u32 = WM_APP + 2;
const DONE: u32 = WM_APP + 3;
/// 把按钮命令投递到消息循环，其余交由通用对话框处理。
unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> isize {
    if m == WM_COMMAND && BUTTONS.contains(&w) {
        unsafe {
            PostMessageW(h, COMMAND, w, 0);
        }
        return 1;
    }
    unsafe { native::standard(h, m, w, l) }
}

const BUTTONS: [usize; 7] = [CHECK, UPDATE, REMOVE, SEARCH, INSTALLED, INSTALL, ALL];

struct Window {
    worker: Task<Output>,
    dialog: Dialog,
    items: Arc<Items>,
}

impl Window {
    /// 显示指定页面并载入对应的操作内容。
    fn open(&mut self, state: &Arc<Service>, page: usize) {
        self.dialog.show();
        if page == SEARCH {
            unsafe {
                SetFocus(GetDlgItem(self.dialog.hwnd, 11));
            }
            self.dialog
                .set(15, "输入 GitHub 仓库链接，然后点击“查找插件”。");
        } else {
            self.submit(state, page)
        }
    }

    /// 用当前结果重建列表，逐项显示标识、版本和来源。
    fn display(&self) {
        let h = self.dialog.hwnd;
        unsafe { SendDlgItemMessageW(h, 10, LB_RESETCONTENT, 0, 0) };
        let add = |id: &str, version: &str, source: &str| {
            let text = wide(&format!("{id}     {version}     {source}"));
            unsafe { SendDlgItemMessageW(h, 10, LB_ADDSTRING, 0, text.as_ptr() as _) };
        };
        match self.items.as_ref() {
            Items::Installed(apps) => {
                for app in apps {
                    let v = if app.version.is_empty() {
                        "版本未知"
                    } else {
                        &app.version
                    };
                    add(&app.id, v, source(app).unwrap_or("本地"));
                }
            }
            Items::Search(rows) | Items::Updates(rows) => {
                for c in rows {
                    add(&c.info.id, &c.info.version.to_string(), &c.repo);
                }
            }
            Items::Empty => {}
        }
    }

    /// 根据任务状态和可用选择调整控件是否可用。
    fn enable(&self) {
        let ui = Controls(self.dialog.hwnd);
        let idle = !self.worker.busy();
        for id in BUTTONS.into_iter().chain([10, 11, 12]) {
            let enabled = idle && (id != ALL || self.items.can_update_all());
            ui.enable(id as i32, enabled);
        }
    }

    /// 将有效操作交给后台，保留未选择标记，由业务层拒绝错误目标。
    fn submit(&mut self, state: &Arc<Service>, key: usize) {
        if self.worker.busy() {
            return;
        }
        let h = self.dialog.hwnd;
        let preview = unsafe { SendDlgItemMessageW(h, 12, BM_GETCHECK, 0, 0) } == 1;
        let index = unsafe { SendDlgItemMessageW(h, 10, LB_GETCURSEL, 0, 0) } as usize;
        let command = match key {
            CHECK => Command::Check(preview),
            SEARCH => Command::Search(self.dialog.text(11), preview),
            ALL if self.items.can_update_all() => Command::All,
            INSTALL => Command::Install(index),
            REMOVE => Command::Remove(index),
            UPDATE => Command::Update(index),
            INSTALLED => Command::Installed,
            _ => return,
        };
        let items = self.items.clone();
        let state = state.clone();
        let work = move || state.execute_command(command, &items);
        let note = if key == CHECK {
            "正在检查更新…"
        } else {
            "正在处理，请稍候…"
        };
        match self.worker.launch(h, DONE, (15, note), work) {
            Ok(()) => self.enable(),
            Err(e) => self.dialog.set(15, &e.to_string()),
        }
    }

    /// 收取后台结果，显示反馈并重新启用可用操作。
    fn finish(&mut self) {
        let Some(job) = self.worker.finish() else {
            return;
        };
        let note = match job {
            Ok((rows, message)) => {
                self.items = Arc::new(rows);
                self.display();
                message
            }
            Err(e) => format!("操作失败：{e}"),
        };
        self.enable();
        self.dialog.set(15, &note);
    }
}

/// 在所属线程创建更新窗口，处理页面切换、命令及任务完成通知。
pub(super) fn run(state: Arc<Service>, host: crate::Session, ready: Ready) -> std::io::Result<()> {
    let dialog = unsafe { Dialog::new(101, Some(proc)) }.map_err(std::io::Error::other)?;
    let h = dialog.hwnd;
    let mut window = Window {
        dialog,
        items: Arc::default(),
        worker: Task::default(),
    };
    window.enable();
    unsafe {
        pump(ready, h, |msg| {
            match (msg.hwnd == h, msg.message) {
                (true, native::DISMISS) => window.dialog.hide(),
                (true, native::REFRESH_DPI) => {
                    window
                        .dialog
                        .set_default_dpi(plughelm_app::default_dpi(host).ok());
                }
                (true, DONE) => window.finish(),
                (true, COMMAND) => window.submit(&state, msg.wParam),
                (true, SHOW) => window.open(&state, msg.wParam),
                _ => return native::input(h, msg),
            }
            true
        })
    }
}
