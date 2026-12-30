use crate::{
    Reports, Result, resize,
    service::{Job, Session, Work},
    settings::{Settings, Source},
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
pub const RESULT: u32 = WM_APP + 3;
const CLICK: u32 = WM_APP + 4;
const DEFAULTS: u32 = WM_APP + 5;
unsafe extern "system" fn proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    unsafe {
        if resize::needs_default(m, w) {
            PostMessageW(h, DEFAULTS, 0, 0);
        }
        if resize::handle(h, m, w, l) {
            return 1;
        }
        match m {
            WM_INITDIALOG => return 1,
            WM_CLOSE | WM_COMMAND if m == WM_CLOSE || w == 2 => {
                ShowWindow(h, SW_HIDE);
            }
            WM_COMMAND if w as u16 == 10 && w >> 16 == CBN_SELCHANGE as usize => {
                PostMessageW(h, CLICK, 10, 0);
            }
            WM_COMMAND if matches!(w, 11 | 16 | 20..=24) => {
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
struct View {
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
    fn select(&mut self) -> Result<()> {
        self.confirm = None;
        self.selected = self.text(10);
        let cfg = self
            .cfg
            .sources
            .get(&self.selected)
            .cloned()
            .unwrap_or_default();
        let default = self.apps.get(&self.selected).and_then(|a| a.declared());
        let custom = !cfg.source.is_empty();
        let display = cfg.resolve(self.apps.get(&self.selected));
        self.set(12, &display.source);
        self.set(13, &display.public_key);
        self.set(
            19,
            default
                .as_ref()
                .map_or("应用未提供更新来源。", |s| s.source.as_str()),
        );
        self.set(
            27,
            match default {
                Some(s) if s.public_key.is_empty() => "开发包 · 仅检查发布状态，未附带验证公钥。",
                Some(_) => "来自已验证的应用清单，更新时自动校验签名。",
                None => "可使用自定义来源添加受信任的本地包。",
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
        let info = match current {
            Some(a) => format!(
                "{}   ·   {}   ·   {}",
                a.name,
                a.version,
                match a.status.as_str() {
                    "ready" => "运行中",
                    "disabled" => "未启用",
                    "failed" => "启动失败",
                    "untrusted" => "未授权",
                    "restart" => "等待重启",
                    _ => "不可用",
                }
            ),
            None => "未安装。新应用安装后默认不启用。".into(),
        };
        self.set(17, &info);
        self.result();
        Ok(())
    }
    fn result(&self) {
        let history = self.reports.messages.lock().unwrap();
        self.set(
            18,
            history
                .get(&self.selected)
                .or_else(|| history.get(""))
                .map_or_else(|| self.session.outcome(&self.selected), String::as_str),
        );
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
        let selected = if ids.contains(&self.selected) {
            self.selected.clone()
        } else {
            ids.first().cloned().unwrap_or_default()
        };
        unsafe {
            let combo = GetDlgItem(self.h, 10);
            SendMessageW(combo, CB_RESETCONTENT, 0, 0);
            for id in ids {
                SendMessageW(combo, CB_ADDSTRING, 0, wide(&id).as_ptr() as _);
            }
        }
        self.set(10, &selected);
        self.select()
    }
    fn custom(&self) -> bool {
        unsafe { IsDlgButtonChecked(self.h, 24) == BST_CHECKED }
    }
    fn source_mode(&self) {
        let custom = self.custom();
        for id in [12, 13, 25, 26, 19, 27] {
            let visible = custom == matches!(id, 12 | 13 | 25 | 26);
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
            source: if custom { self.text(12) } else { String::new() },
            public_key: if custom { self.text(13) } else { String::new() },
            interval_hours: self.text(14).parse().map_err(|_| "检查周期应为整数。")?,
            automatic: unsafe { IsDlgButtonChecked(self.h, 15) == BST_CHECKED },
        })
    }

    fn click(&mut self, w: usize) -> Result<()> {
        let id = self.text(10);
        let prior = self.confirm.take();
        match w {
            10 => return self.select(),
            11 => return self.refresh(),
            24 => {
                self.source_mode();
                return Ok(());
            }
            _ => {}
        }
        if !self.loaded || id.is_empty() {
            return Err("请刷新并选择应用。");
        }
        if w == 16 {
            let draft = self.draft()?;
            if self.custom() && (draft.source.is_empty() || draft.public_key.is_empty()) {
                return Err("自定义来源需要发布地址和验证公钥。");
            }
            let effective = draft.resolve(self.apps.get(&id));
            if effective.source.is_empty() {
                return Err("请使用自定义来源，填写受信任的发布地址。");
            }
            if effective.automatic && effective.public_key.is_empty() {
                return Err("自动更新需要已验证的发行公钥。");
            }
            self.cfg.save(&self.home, &id, draft)?;
            self.tx
                .try_send(Work {
                    id: String::new(),
                    job: Job::Schedule,
                })
                .map_err(|_| "已保存，任务队列繁忙。")?;
            self.selected = id;
            self.refresh()?;
            self.set(18, "更新设置已保存。");
            return Ok(());
        }
        if id != self.selected {
            return Err("请从列表中选择应用，或为新应用保存来源。");
        }
        if (w == 20 || w == 21)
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
            .try_send(Work { id, job })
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
        let mut view = View {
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
                        ShowWindow(h, SW_RESTORE);
                        SetForegroundWindow(h);
                    }
                    RESULT if m.hwnd == h && view.confirm.is_none() && IsWindowVisible(h) != 0 => {
                        view.result()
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
