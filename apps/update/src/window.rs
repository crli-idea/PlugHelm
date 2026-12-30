use crate::{
    Reports, Result, resize,
    service::{Job, Lookup, Session, Work},
    settings::{Settings, Source, address},
    source::{Choice, Discovery},
};
use std::{
    path::PathBuf,
    ptr::null_mut,
    sync::{Arc, atomic::Ordering, mpsc},
};
use windows_sys::Win32::{
    Foundation::*,
    System::LibraryLoader::*,
    UI::{Controls::*, HiDpi::*, WindowsAndMessaging::*},
};
pub const SHOW: u32 = WM_APP + 1;
pub const CLOSE: u32 = WM_APP + 2;
pub const CHANGED: u32 = WM_APP + 12;
pub const RESULT: u32 = WM_APP + 3;
const CLICK: u32 = WM_APP + 4;
const DEFAULTS: u32 = WM_APP + 5;
const FOUND: u32 = WM_APP + 6;
struct Search {
    source: String,
    id: String,
    rx: mpsc::Receiver<Result<Discovery>>,
}
unsafe extern "system" fn proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    unsafe {
        if resize::needs_default(m, w) {
            PostMessageW(h, DEFAULTS, 0, 0);
        }
        let handled = resize::handle(h, m, w, l);
        if m == WM_SIZE {
            columns(GetDlgItem(h, 10));
        }
        if handled {
            return 1;
        }
        match m {
            WM_INITDIALOG => return 1,
            WM_CLOSE | WM_COMMAND if m == WM_CLOSE || w == 2 => {
                ShowWindow(h, SW_HIDE);
            }
            WM_NOTIFY if w == 10 && l != 0 && (*(l as *const NMHDR)).code == LVN_ITEMCHANGED => {
                let n = &*(l as *const NMLISTVIEW);
                if n.uOldState & LVIS_SELECTED == 0 && n.uNewState & LVIS_SELECTED != 0 {
                    PostMessageW(h, CLICK, 10, 0);
                }
            }
            WM_COMMAND if matches!(w, 11 | 16 | 20..=24 | 28 | 35..=37) => {
                PostMessageW(h, CLICK, w, 0);
            }
            _ => return 0,
        }
    }
    1
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn columns(list: HWND) {
    unsafe {
        let mut bounds = RECT::default();
        if GetClientRect(list, &mut bounds) != 0 {
            let width = bounds.right as isize;
            SendMessageW(list, LVM_SETCOLUMNWIDTH, 0, width * 49 / 100);
            SendMessageW(list, LVM_SETCOLUMNWIDTH, 1, width * 21 / 100);
            SendMessageW(list, LVM_SETCOLUMNWIDTH, 2, width * 30 / 100);
        }
    }
}

fn setup_list(list: HWND) {
    unsafe {
        SetWindowTheme(list, windows_sys::core::w!("Explorer"), std::ptr::null());
        SendMessageW(
            list,
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            0,
            (LVS_EX_CHECKBOXES | LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER | LVS_EX_LABELTIP) as _,
        );
        for (i, title) in ["应用", "版本", "更新"].iter().enumerate() {
            let mut text = wide(title);
            let column = LVCOLUMNW {
                mask: LVCF_TEXT,
                pszText: text.as_mut_ptr(),
                ..Default::default()
            };
            SendMessageW(list, LVM_INSERTCOLUMNW, i, &column as *const _ as _);
        }
    }
}

struct View {
    ids: Vec<String>,
    h: HWND,
    session: Session,
    tx: mpsc::SyncSender<Work>,
    reports: Arc<Reports>,
    home: PathBuf,
    cfg: Settings,
    loaded: bool,
    apps: std::collections::BTreeMap<String, crate::service::App>,
    selected: String,
    confirm: Option<(usize, String)>,
    search: Option<Search>,
    choices: Vec<Choice>,
    repository: String,
}
impl View {
    fn text(&self, id: i32) -> String {
        let mut buf = [0u16; 2048];
        let n = unsafe { GetDlgItemTextW(self.h, id, buf.as_mut_ptr(), buf.len() as _) };
        String::from_utf16_lossy(&buf[..n as usize]).trim().into()
    }
    fn set(&self, id: i32, s: &str) {
        unsafe {
            SetDlgItemTextW(self.h, id, wide(s).as_ptr());
        }
    }
    fn select(&mut self, id: String) -> Result<()> {
        self.confirm = None;
        self.selected = id;
        let adding = self.selected.is_empty();
        self.search = None;
        self.choices.clear();
        self.repository.clear();
        unsafe {
            SendMessageW(GetDlgItem(self.h, 29), CB_RESETCONTENT, 0, 0);
        }
        self.set(29, "");
        self.set(
            20,
            if adding {
                "读取仓库"
            } else {
                "检查更新"
            },
        );
        self.set(
            16,
            if adding {
                "下载安装"
            } else {
                "保存设置"
            },
        );
        unsafe {
            ShowWindow(
                GetDlgItem(self.h, 24),
                if adding { SW_HIDE } else { SW_SHOWNA },
            );
        }
        self.set(25, if adding { "仓库" } else { "地址" });
        self.set(31, if adding { "插件" } else { "应用 ID" });
        unsafe {
            for i in [17, 30, 29, 31] {
                ShowWindow(
                    GetDlgItem(self.h, i),
                    if adding == matches!(i, 29 | 31) {
                        SW_SHOWNA
                    } else {
                        SW_HIDE
                    },
                );
            }
            ShowWindow(
                GetDlgItem(self.h, 21),
                if adding { SW_HIDE } else { SW_SHOWNA },
            );
        }
        let cfg = self
            .cfg
            .sources
            .get(&self.selected)
            .cloned()
            .unwrap_or_default();
        let default = self.apps.get(&self.selected).and_then(|a| a.declared());
        let platform = self.apps.get(&self.selected).is_some_and(|a| a.platform());
        let custom = !adding && !platform && !cfg.source.is_empty();
        unsafe {
            for i in [14, 15, 16, 22, 23, 24] {
                let enabled = !platform && (!adding || !matches!(i, 22 | 23));
                windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow(
                    GetDlgItem(self.h, i),
                    enabled.into(),
                );
            }
        }
        let display = if platform {
            default.clone().unwrap_or_default()
        } else {
            cfg.resolve(self.apps.get(&self.selected))
        };
        self.set(12, &display.source);
        self.set(
            19,
            default
                .as_ref()
                .map_or("应用未提供更新来源。", |s| s.source.as_str()),
        );
        self.set(
            27,
            if display.source.is_empty() {
                "未指定来源"
            } else if display.public_key.is_empty() {
                "普通 ZIP"
            } else {
                "签名包"
            },
        );
        unsafe {
            CheckDlgButton(self.h, 24, custom.into());
        }
        self.source_mode();
        self.set(14, &cfg.interval_hours.to_string());
        unsafe {
            CheckDlgButton(self.h, 15, cfg.automatic.into());
        }
        let current = self.apps.get(&self.selected);
        self.set(17, current.map_or(&self.selected, |a| &a.name));
        self.set(
            30,
            match current.map(|a| a.status.as_str()) {
                Some("ready") => "运行中",
                Some("disabled") => "未启用",
                Some("failed") => "启动失败",
                Some("untrusted") => "未授权",
                Some("restart") => "待重启",
                Some(_) => "不可用",
                None => "未安装",
            },
        );
        self.set(32, if adding { "" } else { &self.selected });
        self.set(
            21,
            if current.is_some() {
                "安装更新"
            } else {
                "安装应用"
            },
        );
        self.result();
        Ok(())
    }
    fn result(&self) {
        if self.selected.is_empty() {
            self.set(18, "粘贴仓库链接或目录，点击「读取仓库」。");
            return;
        }
        let history = self.reports.messages.lock().unwrap();
        self.set(
            18,
            history.get(&self.selected).map_or_else(
                || crate::packages::outcome(&self.home, &self.selected),
                |r| r.message.as_str(),
            ),
        );
    }
    fn results(&self) {
        let history = self.reports.messages.lock().unwrap();
        self.set(
            38,
            history
                .get("")
                .map_or("勾选应用后可批量更新。", |r| &r.message),
        );
        let list = unsafe { GetDlgItem(self.h, 10) };
        for (i, id) in self.ids.iter().enumerate() {
            let Some(report) = history.get(id) else {
                continue;
            };
            let mut text = wide(&report.status);
            let item = LVITEMW {
                iSubItem: 2,
                pszText: text.as_mut_ptr(),
                ..Default::default()
            };
            unsafe {
                SendMessageW(list, LVM_SETITEMTEXTW, i, &item as *const _ as _);
            }
        }
    }
    fn batch(&self, button: usize) -> Result<()> {
        if !self.loaded {
            return Err("请先刷新应用列表。");
        }
        let list = unsafe { GetDlgItem(self.h, 10) };
        let checked = if button == 36 {
            let mut ids = std::collections::BTreeSet::new();
            for (i, id) in self.ids.iter().enumerate() {
                let state =
                    unsafe { SendMessageW(list, LVM_GETITEMSTATE, i, LVIS_STATEIMAGEMASK as _) };
                if state >> 12 == 2 && self.apps.contains_key(id) {
                    ids.insert(id.clone());
                }
            }
            if ids.is_empty() {
                return Err("请先勾选要更新的已安装应用。");
            }
            Some(ids)
        } else {
            None
        };
        if button != 35
            && !self.selected.is_empty()
            && !self.apps.get(&self.selected).is_some_and(|a| a.platform())
            && self
                .cfg
                .sources
                .get(&self.selected)
                .cloned()
                .unwrap_or_default()
                != self.draft()?
        {
            return Err("请先保存当前更新设置。");
        }
        self.tx
            .try_send(Work::Batch {
                install: button != 35,
                checked,
            })
            .map_err(|_| "任务队列繁忙。")?;
        self.set(38, "已提交批量任务…");
        Ok(())
    }
    fn refresh(&mut self) -> Result<()> {
        self.loaded = false;
        self.cfg = Settings::load(&self.home)?;
        self.apps = self
            .session
            .list()?
            .into_iter()
            .map(|app| (app.id.clone(), app))
            .collect();
        let mut ids: std::collections::BTreeSet<_> = self.apps.keys().cloned().collect();
        ids.extend(self.cfg.sources.keys().cloned());
        self.loaded = true;
        self.ids = ids.into_iter().collect();
        let index = self
            .ids
            .iter()
            .position(|id| id == &self.selected)
            .unwrap_or(0);
        unsafe {
            let list = GetDlgItem(self.h, 10);
            SendMessageW(list, LVM_DELETEALLITEMS, 0, 0);
            for (i, id) in self.ids.iter().enumerate() {
                let app = self.apps.get(id);
                let status = app.map_or("未安装", |a| a.version.as_str());
                for (col, value) in [
                    app.map_or(id.as_str(), |a| {
                        if a.platform() {
                            "主程序和更新器"
                        } else {
                            a.name.as_str()
                        }
                    }),
                    status,
                ]
                .iter()
                .enumerate()
                {
                    let mut text = wide(value);
                    let item = LVITEMW {
                        mask: LVIF_TEXT,
                        iItem: i as _,
                        iSubItem: col as _,
                        pszText: text.as_mut_ptr(),
                        ..Default::default()
                    };
                    SendMessageW(
                        list,
                        if col == 0 {
                            LVM_INSERTITEMW
                        } else {
                            LVM_SETITEMTEXTW
                        },
                        i,
                        &item as *const _ as _,
                    );
                }
            }
            columns(list);
            let state = LVITEMW {
                stateMask: LVIS_SELECTED | LVIS_FOCUSED,
                state: LVIS_SELECTED | LVIS_FOCUSED,
                ..Default::default()
            };
            SendMessageW(list, LVM_SETITEMSTATE, index, &state as *const _ as _);
            SendMessageW(list, LVM_ENSUREVISIBLE, index, 0);
        }
        self.results();
        self.select(self.ids.get(index).cloned().unwrap_or_default())
    }
    fn custom(&self) -> bool {
        unsafe { IsDlgButtonChecked(self.h, 24) == BST_CHECKED }
    }
    fn source_mode(&self) {
        let custom = self.selected.is_empty() || self.custom();
        for id in [12, 25, 26, 19, 27, 33, 34] {
            let visible = custom == matches!(id, 12 | 25 | 26);
            unsafe {
                ShowWindow(
                    GetDlgItem(self.h, id),
                    if visible { SW_SHOWNA } else { SW_HIDE },
                );
            }
        }
    }
    fn draft(&self) -> Result<Source> {
        let custom = self.custom();
        Ok(Source {
            source: if custom || self.selected.is_empty() {
                address(&self.text(12))?
            } else {
                String::new()
            },
            public_key: if custom {
                self.cfg
                    .sources
                    .get(&self.selected)
                    .cloned()
                    .unwrap_or_default()
                    .resolve(self.apps.get(&self.selected))
                    .public_key
            } else {
                String::new()
            },
            interval_hours: self.text(14).parse().map_err(|_| "检查周期应为整数。")?,
            automatic: unsafe { IsDlgButtonChecked(self.h, 15) == BST_CHECKED },
        })
    }

    fn lookup(&mut self, id: String) -> Result<()> {
        let source = address(&self.text(12))?;
        let choice = if id.is_empty() {
            None
        } else {
            if self.repository != source {
                return Err("仓库已更改，请重新读取。");
            }
            Some(
                self.choices
                    .iter()
                    .find(|c| c.label == id)
                    .ok_or("请先选择插件。")?
                    .clone(),
            )
        };
        let (tx, rx) = mpsc::channel();
        let reports = self.reports.clone();
        self.tx
            .try_send(Work::Lookup(Lookup {
                source: source.clone(),
                choice,
                done: Box::new(move |result| {
                    if tx.send(result).is_ok() {
                        reports.post(FOUND);
                    }
                }),
            }))
            .map_err(|_| "任务队列繁忙。")?;
        self.search = Some(Search { source, id, rx });
        self.set(
            18,
            if self.text(29).is_empty() {
                "正在读取发布信息…"
            } else {
                "正在下载并核对 SHA-256…"
            },
        );
        Ok(())
    }
    fn found(&mut self) -> Result<()> {
        let Some(q) = self.search.as_ref() else {
            return Ok(());
        };
        let Ok(reply) = q.rx.try_recv() else {
            return Ok(());
        };
        let q = self.search.take().unwrap();
        if !self.selected.is_empty()
            || self.custom()
            || address(&self.text(12))? != q.source
            || (!q.id.is_empty() && self.text(29) != q.id)
        {
            return Err("输入已变化，请重新读取。");
        }
        match reply? {
            Discovery::Choices(ids) => {
                self.repository = q.source;
                self.choices = ids
                    .into_iter()
                    .filter(|c| c.ordinary || !self.ids.contains(&c.label))
                    .collect();
                let list = unsafe { GetDlgItem(self.h, 29) };
                let mut count = 0;
                unsafe {
                    SendMessageW(list, CB_RESETCONTENT, 0, 0);
                    for choice in &self.choices {
                        SendMessageW(list, CB_ADDSTRING, 0, wide(&choice.label).as_ptr() as _);
                        count += 1;
                    }
                    if count == 0 {
                        return Err("该仓库里的插件都已添加。");
                    }
                    SendMessageW(list, CB_SETCURSEL, 0, 0);
                }
                self.set(18, &format!("可添加 {count} 项，选好后点击「下载安装」。"));
            }
            Discovery::Verified(public, package) => {
                let id = package.release.id.clone();
                if self.ids.contains(&id) {
                    return Err("该插件已在列表中，请直接更新。");
                }
                let mut draft = self.draft()?;
                draft.public_key = public;
                self.save(id, draft.clone())?;
                self.tx
                    .try_send(Work::Install(draft, package))
                    .map_err(|_| "队列繁忙，请重试安装。")?;
                self.set(18, "正在提交安装…");
            }
        }
        Ok(())
    }
    fn save(&mut self, id: String, draft: Source) -> Result<()> {
        self.cfg.save(&self.home, &id, draft)?;
        self.tx
            .try_send(Work::Reschedule)
            .map_err(|_| "已保存，任务队列繁忙。")?;
        self.selected = id;
        self.refresh()?;
        self.set(18, "更新设置已保存。");
        Ok(())
    }
    fn click(&mut self, w: usize) -> Result<()> {
        let id = if self.selected.is_empty() {
            self.text(29)
        } else {
            self.selected.clone()
        };
        let prior = self.confirm.take();
        match w {
            10 => {
                let i = unsafe {
                    SendMessageW(
                        GetDlgItem(self.h, 10),
                        LVM_GETNEXTITEM,
                        usize::MAX,
                        LVNI_SELECTED as _,
                    )
                };
                if let Some(next) = self.ids.get(i as usize)
                    && next != &self.selected
                {
                    return self.select(next.clone());
                }
                return Ok(());
            }
            28 => {
                unsafe {
                    let item = LVITEMW {
                        stateMask: LVIS_SELECTED,
                        ..Default::default()
                    };
                    SendMessageW(
                        GetDlgItem(self.h, 10),
                        LVM_SETITEMSTATE,
                        usize::MAX,
                        &item as *const _ as _,
                    );
                }
                self.select(String::new())?;
                unsafe {
                    windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(GetDlgItem(
                        self.h, 12,
                    ));
                }
                return Ok(());
            }
            20 if self.selected.is_empty() => return self.lookup(String::new()),
            11 => return self.refresh(),
            35..=37 => return self.batch(w),
            24 => {
                self.source_mode();
                return Ok(());
            }
            _ => {}
        }
        if w == 16 && self.selected.is_empty() && !self.custom() && id.is_empty() {
            return self.lookup(String::new());
        }
        if !self.loaded || id.is_empty() {
            return Err("请刷新并选择应用。");
        }
        if w == 16 {
            let draft = self.draft()?;
            if self.selected.is_empty() {
                return self.lookup(id);
            }
            let effective = draft.resolve(self.apps.get(&id));
            if effective.source.is_empty() {
                return Err("请使用自定义来源，填写受信任的发布地址。");
            }
            return self.save(id, draft);
        }
        if id != self.selected {
            return Err("请从列表中选择应用，或为新应用保存来源。");
        }
        if (w == 20 || w == 21)
            && !self.apps.get(&id).is_some_and(|a| a.platform())
            && self.cfg.sources.get(&id).cloned().unwrap_or_default() != self.draft()?
        {
            return Err("请先保存更新设置。");
        }
        if matches!(w, 22 | 23) && prior != Some((w, id.clone())) {
            self.confirm = Some((w, id.clone()));
            self.set(
                18,
                &format!(
                    "再次点击确认{} {id}。保留个人配置和数据。",
                    if w == 22 { "回滚" } else { "卸载" }
                ),
            );
            return Ok(());
        }
        let job = match w {
            20 => Job::Check,
            21 => Job::Install,
            22 => Job::Rollback,
            23 => Job::Remove,
            _ => return Err("无效操作。"),
        };
        self.tx
            .try_send(Work::One(id, job))
            .map_err(|_| "任务队列繁忙。")?;
        self.set(18, "正在处理…");
        Ok(())
    }
}
pub fn run(
    session: Session,
    data: PathBuf,
    tx: mpsc::SyncSender<Work>,
    reports: Arc<Reports>,
    ready: mpsc::SyncSender<()>,
) {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let mut module = null_mut();
        if GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            proc as *const u16,
            &mut module,
        ) == 0
        {
            return;
        }
        InitCommonControls();
        let h = CreateDialogParamW(module, 101usize as _, null_mut(), Some(proc), 0);
        if h.is_null() {
            return;
        }
        reports.hwnd.store(h as usize, Ordering::Release);
        setup_list(GetDlgItem(h, 10));
        let mut view = View {
            ids: Vec::new(),
            h,
            session,
            tx,
            reports,
            home: data.parent().unwrap().into(),
            cfg: Settings::default(),
            loaded: false,
            apps: Default::default(),
            selected: String::new(),
            confirm: None,
            search: None,
            choices: vec![],
            repository: String::new(),
        };
        let mut m = MSG::default();
        if ready.send(()).is_ok() {
            while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
                if resize::input(h, &m) {
                    continue;
                }
                match m.message {
                    CLOSE if m.hwnd == h => break,
                    DEFAULTS if m.hwnd == h => resize::set_default(h, session.dpi()),
                    SHOW if m.hwnd == h => {
                        if IsWindowVisible(h) == 0
                            && let Err(e) = view.refresh()
                        {
                            view.set(18, e);
                        }
                        let opening = IsWindowVisible(h) == 0;
                        if opening || IsIconic(h) != 0 {
                            ShowWindow(h, SW_RESTORE);
                        }
                        if opening {
                            windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus(GetDlgItem(
                                h, 10,
                            ));
                        }
                        SetForegroundWindow(h);
                    }
                    CHANGED if m.hwnd == h && view.confirm.is_none() && IsWindowVisible(h) != 0 => {
                        if !view.selected.is_empty()
                            && view.draft().is_ok_and(|d| {
                                d == view
                                    .cfg
                                    .sources
                                    .get(&view.selected)
                                    .cloned()
                                    .unwrap_or_default()
                            })
                        {
                            if let Err(e) = view.refresh() {
                                view.set(18, e);
                            }
                        } else {
                            view.results();
                            if !view.selected.is_empty() {
                                view.result();
                            }
                        }
                    }
                    RESULT if m.hwnd == h && view.confirm.is_none() && IsWindowVisible(h) != 0 => {
                        view.results();
                        if !view.selected.is_empty() {
                            view.result()
                        }
                    }
                    FOUND if m.hwnd == h && IsWindowVisible(h) != 0 => {
                        if let Err(e) = view.found() {
                            view.set(18, e);
                        }
                    }
                    CLICK if m.hwnd == h && IsWindowVisible(h) != 0 => {
                        if let Err(e) = view.click(m.wParam) {
                            view.set(18, e);
                        }
                    }
                    _ if IsDialogMessageW(h, &m) == 0 => {
                        TranslateMessage(&m);
                        DispatchMessageW(&m);
                    }
                    _ => {}
                }
            }
        }
        view.reports.hwnd.store(0, Ordering::Release);
        DestroyWindow(h);
    }
}
