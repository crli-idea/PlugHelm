use logic::{Mode, Service, View};
use native::window_thread::{Controls, Ready, Task, WindowThread, pump, wide};
use plughelm_app::{Input, Instance, Resident, Session};
use std::{
    collections::BTreeMap,
    io,
    sync::{Arc, Mutex},
};
use windows_sys::Win32::{
    Foundation::*,
    UI::{Controls::*, HiDpi::*, WindowsAndMessaging::*},
};
pub mod native {
    include!(concat!(env!("OUT_DIR"), "/dialog.rs"));
}
const SHOW: u32 = WM_APP + 1;
const CLICK: u32 = WM_APP + 2;
const DONE: u32 = WM_APP + 3;
struct App {
    service: Service,
    window: Option<WindowThread>,
}
static APP: Mutex<Instance<App>> = Mutex::new(Instance::Idle);
plughelm_app::export!(APP);
impl Resident for App {
    /// 记录宿主提供的两个路径；按需打开窗口。
    fn start(host: Session, data: &str) -> Option<Self> {
        let (data, program) = plughelm_sdk::paths(data)?;
        Some(Self {
            service: Service {
                host,
                data: data.into(),
                program: program.into(),
            },
            window: None,
        })
    }
    /// 重复打开只激活同一窗口。
    fn handle(&mut self, input: Input<'_>) -> bool {
        let service = self.service.clone();
        matches!(input, Input::Action("settings"))
            && WindowThread::show(&mut self.window, SHOW, 0, move |ready| run(service, ready))
    }
    /// 等待任务与窗口线程退出后才允许卸载。
    fn stop(self) -> bool {
        self.window.is_none_or(WindowThread::close)
    }
}
/// 只转交按钮和页签变化，不在窗口过程中执行网络请求。
unsafe extern "system" fn dialog(h: HWND, m: u32, w: usize, l: isize) -> isize {
    unsafe {
        if (m == WM_COMMAND && l != 0 && w >> 16 == 0 && w > 2)
            || (m == WM_NOTIFY && w == 10 && l != 0 && (*(l as *const NMHDR)).code == TCN_SELCHANGE)
        {
            PostMessageW(h, CLICK, w, 0);
            return 1;
        }
        native::standard(h, m, w, l)
    }
}
struct Page {
    dialog: native::Dialog,
    service: Service,
    task: Task<Result<(View, String), String>>,
    changing: bool,
    view: Arc<View>,
    items: Vec<isize>,
    add: bool,
}
impl Page {
    /// 向当前窗口内的指定控件同步发送消息。
    fn send(&self, id: i32, m: u32, w: usize, l: isize) -> isize {
        unsafe { SendDlgItemMessageW(self.dialog.hwnd, id, m, w, l) }
    }
    /// 切换操作区域并阻止任务重入。
    fn buttons(&self) {
        let ui = Controls(self.dialog.hwnd);
        let idle = !self.task.busy();
        for id in [10, 11, 12, 13, 14, 15, 16, 17, 18] {
            ui.enable(id, idle);
        }
        for id in [12, 13, 19, 20] {
            ui.show(id, self.add);
        }
        ui.show(18, !self.add);
        for (id, title) in if self.add {
            [(14, "查询"), (16, "安装选中"), (17, "全部安装")]
        } else {
            [(14, "检查更新"), (16, "更新选中"), (17, "全部更新")]
        } {
            ui.text(id, title)
        }
    }
    /// 用完整节点标识映射父行；有独立安装包的节点才显示复选框。
    fn render(&mut self) {
        self.send(11, TVM_DELETEITEM, 0, TVI_ROOT);
        self.items.clear();
        let mut parents = BTreeMap::new();
        for row in &self.view.rows {
            let mut label = wide(&format!(
                "{}    {}    {}",
                row.name, row.version, row.status
            ));
            let mut item = TVINSERTSTRUCTW {
                hParent: row
                    .key
                    .rsplit_once('.')
                    .and_then(|(p, _)| parents.get(p).copied())
                    .unwrap_or(TVI_ROOT),
                hInsertAfter: TVI_LAST,
                Anonymous: TVINSERTSTRUCTW_0 {
                    item: TVITEMW {
                        mask: TVIF_TEXT | TVIF_STATE,
                        pszText: label.as_mut_ptr(),
                        stateMask: TVIS_STATEIMAGEMASK,
                        state: if row.selectable { 4096 } else { 0 },
                        ..Default::default()
                    },
                },
            };
            let h = self.send(11, TVM_INSERTITEMW, 0, &raw mut item as isize);
            parents.insert(row.key.as_str(), h);
            self.items.push(h);
        }
        for &h in self.items.iter().rev() {
            self.send(11, TVM_EXPAND, TVE_EXPAND as usize, h);
        }
    }
    /// 读取复选状态；全部更新只取版本不同或缺失的项目。
    fn selected(&self, all: bool) -> Vec<String> {
        self.view
            .rows
            .iter()
            .zip(&self.items)
            .filter(|(r, h)| {
                r.selectable
                    && if all {
                        self.add || r.changed
                    } else {
                        self.send(
                            11,
                            TVM_GETITEMSTATE,
                            **h as usize,
                            TVIS_STATEIMAGEMASK as isize,
                        ) & TVIS_STATEIMAGEMASK as isize
                            == 8192
                    }
            })
            .map(|(r, _)| r.key.clone())
            .collect()
    }
    /// 切换所有可单独操作的项目，保留只读成员。
    fn toggle(&self) {
        let check = self.selected(false).is_empty();
        for (row, &h) in self.view.rows.iter().zip(&self.items) {
            if row.selectable {
                let mut item = TVITEMW {
                    mask: TVIF_STATE,
                    hItem: h,
                    stateMask: TVIS_STATEIMAGEMASK,
                    state: if check { 8192 } else { 4096 },
                    ..Default::default()
                };
                self.send(11, TVM_SETITEMW, 0, &raw mut item as isize);
            }
        }
    }
    /// 展示本次选中的替换范围，取消时不创建任务。
    fn confirm(&self, id: usize, keys: &[String]) -> bool {
        if keys.is_empty() {
            self.dialog.set(21, "没有可操作的项目");
            return false;
        }
        if !self.add && id != 18 && !self.view.checked() {
            self.dialog.set(21, "请先检查更新");
            return false;
        }
        let action = if id == 18 {
            "卸载"
        } else if self.add {
            "安装"
        } else {
            "更新"
        };
        let message = wide(&format!(
            "{action}以下项目？组合包会替换整个程序子树，保留配置和数据。\n\n{}",
            keys.join("\n")
        ));
        unsafe {
            MessageBoxW(
                self.dialog.hwnd,
                message.as_ptr(),
                wide("确认操作").as_ptr(),
                MB_OKCANCEL | MB_ICONQUESTION,
            ) == IDOK
        }
    }
    /// 统一调度查询和变更；失败后保留窗口并报告具体错误。
    fn click(&mut self, id: usize) {
        if self.task.busy() {
            return;
        }
        if id == 10 {
            self.add = self.send(10, TCM_GETCURSEL, 0, 0) == 1;
            self.view = Arc::default();
            self.render();
            self.buttons();
            if self.add {
                self.dialog.set(21, "输入仓库地址后查询");
                return;
            }
        }
        if id == 15 {
            self.toggle();
            return;
        }
        if !matches!(id, 0 | 10 | 14 | 16..=18) {
            return;
        }
        let add = self.add;
        let input = self.dialog.text(12);
        let folder = self.dialog.text(13);
        let service = self.service.clone();
        let view = self.view.clone();
        let mut keys = self.selected(id == 17);
        if id == 18 {
            keys.retain(|k| k != logic::CORE);
        }
        if id == 14 && add && input.trim().is_empty() {
            self.dialog.set(21, "请输入仓库地址");
            return;
        }
        if id >= 16 && !self.confirm(id, &keys) {
            return;
        }
        self.changing = id >= 16;
        let result = self
            .task
            .launch(self.dialog.hwnd, DONE, (21, "正在处理…"), move || {
                let run = || {
                    if id >= 16 {
                        let mode = if id == 18 {
                            Mode::Remove
                        } else if add {
                            Mode::Install
                        } else {
                            Mode::Update
                        };
                        let restart = service.execute(
                            &view,
                            keys,
                            mode,
                            if add { folder.trim() } else { "" },
                        )?;
                        if restart {
                            return Ok((View::default(), "会话即将重启".into()));
                        }
                        return Ok((service.load(None)?, "操作已完成".into()));
                    }
                    let list =
                        service.load((id == 14).then_some(if add { input.trim() } else { "" }))?;
                    let note = format!(
                        "{} 项，{} 项可更新",
                        list.rows.len(),
                        list.rows.iter().filter(|r| r.changed).count()
                    );
                    Ok((list, note))
                };
                run().map_err(|e: logic::Error| format!("{e:#}"))
            });
        if result.is_err() {
            self.dialog.set(21, "无法启动任务")
        }
        self.buttons();
    }
    /// 操作完成后显示本地状态，查询失败不复用过期的远程选择。
    fn finish(&mut self) {
        if let Some(result) = self.task.finish() {
            match result {
                Ok((view, note)) => {
                    if self.add && self.changing {
                        self.send(10, TCM_SETCURSEL, 0, 0);
                        self.add = false;
                    }
                    self.view = Arc::new(view);
                    self.dialog.set(21, &note)
                }
                Err(msg) => {
                    self.view = Arc::default();
                    self.dialog.set(21, &msg)
                }
            }
            self.render();
            self.buttons();
        }
    }
}
/// 按需创建两个原生页签，关闭时隐藏，停止时回收所有窗口资源。
fn run(service: Service, ready: Ready) -> io::Result<()> {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let dialog = native::Dialog::new(101, Some(dialog)).map_err(io::Error::other)?;
        let h = dialog.hwnd;
        let mut page = Page {
            dialog,
            service,
            task: Task::default(),
            changing: false,
            view: Arc::default(),
            items: vec![],
            add: false,
        };
        Controls(h).tabs(10, &["已安装", "添加插件"]);
        let tree = GetDlgItem(h, 11);
        SetWindowLongW(
            tree,
            GWL_STYLE,
            GetWindowLongW(tree, GWL_STYLE) | TVS_CHECKBOXES as i32,
        );
        let result = pump(ready, h, |m| {
            if m.hwnd == h {
                match m.message {
                    SHOW => {
                        page.dialog.show();
                        if !page.add {
                            page.click(0)
                        }
                    }
                    CLICK => page.click(m.wParam),
                    DONE => page.finish(),
                    native::DISMISS => page.dialog.hide(),
                    _ => return native::input(h, m),
                }
                true
            } else {
                native::input(h, m)
            }
        });
        let images = page.send(11, TVM_SETIMAGELIST, TVSIL_STATE as usize, 0);
        if images != 0 {
            ImageList_Destroy(images as _);
        }
        result
    }
}
