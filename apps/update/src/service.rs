use crate::{
    Result,
    settings::{Settings, Source},
    source::{Batch, Candidate, Choice, Discovery, discover},
};
use semver::Version;
use serde::Deserialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Session {
    token: u64,
    request: unsafe extern "C" fn(u64, u32, *const u8, usize, *mut u8, usize) -> isize,
}
const DENIED: &str = "目标或候选版本未获平台授权。";
impl Session {
    fn request(&self, op: u32, input: &str) -> Result<Vec<u8>> {
        let mut v = vec![0; 65536];
        let n = unsafe {
            (self.request)(
                self.token,
                op,
                input.as_ptr(),
                input.len(),
                v.as_mut_ptr(),
                v.len(),
            )
        };
        match n {
            0..=65536 => {
                v.truncate(n as usize);
                Ok(v)
            }
            -2 => Err(DENIED),
            -4 => Err("没有可用的回滚包。"),
            -3 => Err("目标正忙或已有排队任务。"),
            _ => Err("请求失败，请检查会话和授权。"),
        }
    }
    pub fn outcome(&self, id: &str) -> &'static str {
        let body = serde_json::json!({"id":id,"current":"","operation":"status"});
        match self.request(10, &body.to_string()).as_deref() {
            Ok(b"ready") => "安装后 SHA-256 核对通过，启动成功。",
            Ok(b"applied") => "上次离线包变更已完成。",
            Ok(b"installed") => "已安装，落盘 SHA-256 核对通过。",
            Ok(b"failed") => "新版未能启动。下次启动时恢复旧包。",
            Ok(b"restored") => "上次变更异常，已恢复原包。请手动检查新版。",
            Ok(b"trial") => "新包等待启动验证。",
            Ok(b"rejected") => "上次变更未完成，请检查应用状态、目标路径与授权。",
            _ => "正常退出后处理变更，保留个人配置和数据。",
        }
    }
    pub fn dpi(self) -> Option<i32> {
        let v = self.request(9, "@ui.dpi.v1").ok()?;
        std::str::from_utf8(&v).ok()?.parse().ok()
    }
    pub fn list(self) -> Result<Vec<App>> {
        serde_json::from_slice(&self.request(1, "")?).map_err(|_| "无法读取应用列表。")
    }
}

#[derive(Deserialize)]
pub struct App {
    #[serde(default)]
    metadata: BTreeMap<String, String>,
    pub id: String,
    pub name: String,
    pub version: String,
    pub status: String,
}
impl App {
    pub fn platform(&self) -> bool {
        self.metadata
            .get("distribution.platform")
            .is_some_and(|name| name == "platform.json")
    }
    pub fn declared(&self) -> Option<Source> {
        let source = self.metadata.get("distribution.source")?;
        let cfg = Source {
            source: source.clone(),
            public_key: self
                .metadata
                .get("distribution.ed25519")
                .cloned()
                .unwrap_or_default(),
            ..Source::default()
        };
        cfg.validate(&self.id).ok()?;
        Some(cfg)
    }
}
impl Source {
    pub fn resolve(&self, app: Option<&App>) -> Self {
        if self.source.is_empty()
            && let Some(mut source) = app.and_then(App::declared)
        {
            source.interval_hours = self.interval_hours;
            source.automatic = self.automatic;
            source
        } else {
            self.clone()
        }
    }
}
#[derive(Clone, Copy)]
pub enum Job {
    Check,
    Install,
    Update,
    Rollback,
    Remove,
    Schedule,
}
pub struct Lookup {
    pub source: String,
    pub choice: Option<Choice>,
    pub done: Box<dyn FnOnce(Result<Discovery>) + Send>,
}
pub enum Work {
    Lookup(Lookup),
    Install(Source, Box<Candidate>),
    One(String, Job),
    Batch {
        install: bool,
        checked: Option<BTreeSet<String>>,
    },
    Reschedule,
}
pub struct Report {
    pub id: String,
    pub status: String,
    pub message: String,
}
impl Report {
    pub(crate) fn new(id: &str, status: &str, message: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            status: status.into(),
            message: message.into(),
        }
    }
}
pub static STOP: AtomicBool = AtomicBool::new(false);
struct Service {
    session: Session,
    data: PathBuf,
    pending: BTreeSet<String>,
}
impl Service {
    fn execute(
        &mut self,
        id: &str,
        job: Job,
        batch: &mut Batch,
        cfg: Option<&Source>,
        app: Option<&App>,
    ) -> Result<Report> {
        if self.pending.contains(id) {
            return Ok(Report::new(
                id,
                "已排队",
                "已排队，正常退出后切换，重启后核对结果。",
            ));
        }
        if STOP.load(Ordering::Acquire) {
            return Err("已停止。");
        }
        if let Some(app) = app.filter(|a| a.platform()) {
            let report = crate::platform::execute(&self.data, app, job)?;
            if report.status == "已排队" {
                self.pending.insert(id.to_owned());
            }
            return Ok(report);
        }
        let current = app.map_or("", |a| a.version.as_str());
        if app.is_some_and(|a| {
            !matches!(
                a.status.as_str(),
                "ready" | "disabled" | "failed" | "restart"
            )
        }) {
            return Err("目标冲突或未通过平台验证。");
        }
        let mut files = BTreeMap::new();
        let mut attempt = None;
        let operation = match job {
            Job::Remove if app.is_none() => return Err("未安装此应用。"),
            Job::Remove => "remove",
            Job::Rollback => "rollback",
            _ => {
                let resolved = cfg.cloned().unwrap_or_default().resolve(app);
                if resolved.source.is_empty() {
                    return Err("此应用未声明更新来源。");
                }
                let candidate = batch.fetch(id, &resolved)?;
                let latest = &candidate.release.version;
                let version =
                    |v: &str| Version::parse(v).map_err(|_| "版本应使用主版本.次版本.修订号。");
                let new = version(latest)?;
                if !current.is_empty() && new.cmp_precedence(&version(current)?).is_le() {
                    return Ok(Report::new(
                        id,
                        "已是最新",
                        format!("当前 {current}，未发现更新。"),
                    ));
                }
                if matches!(job, Job::Update) && (app.is_none() || !new.pre.is_empty()) {
                    return Ok(Report::new(
                        id,
                        "跳过",
                        "批量更新仅处理已安装应用的稳定版本。",
                    ));
                }
                if matches!(job, Job::Check)
                    || matches!(job, Job::Schedule)
                        && (!resolved.automatic || app.is_none() || !new.pre.is_empty())
                {
                    return Ok(Report::new(
                        id,
                        &format!("→ {latest}"),
                        format!("发现版本 {latest}。"),
                    ));
                }
                let last = self.data.join(format!("{id}.attempt"));
                if matches!(job, Job::Schedule)
                    && std::fs::read_to_string(&last).is_ok_and(|s| s == *latest)
                {
                    return Ok(Report::new(
                        id,
                        "已尝试",
                        format!("版本 {latest} 已尝试过，未重复更新。请手动检查。"),
                    ));
                }
                candidate.stage(&self.data, &STOP)?;
                if STOP.load(Ordering::Acquire)
                    || Settings::load(self.data.parent().unwrap())?.sources.get(id) != cfg
                {
                    return Err("检查期间来源配置已变化，未提交。");
                }
                attempt = Some((last, latest.clone()));
                files = candidate.release.files;
                if current.is_empty() {
                    "install"
                } else {
                    "replace"
                }
            }
        };
        let body =
            serde_json::json!({"id":id,"current":current,"operation":operation,"files":files});
        self.session.request(10, &body.to_string())?;
        if let Some((path, v)) = attempt {
            let _ = std::fs::write(path, v);
        }
        self.pending.insert(id.to_string());
        Ok(Report::new(
            id,
            "已排队",
            if operation == "install" {
                "SHA-256 已核对，已排队。正常退出后安装。"
            } else {
                "已排队。正常退出后处理，重启后核对结果。"
            },
        ))
    }
}
pub fn run(session: Session, data: PathBuf, rx: mpsc::Receiver<Work>, report: impl Fn(Report)) {
    let home = data.parent().unwrap().to_owned();
    let mut service = Service {
        session,
        data,
        pending: BTreeSet::new(),
    };
    let mut due = BTreeMap::new();
    let mut wait = Duration::from_secs(2);
    while !STOP.load(Ordering::Acquire) {
        let request = match rx.recv_timeout(wait) {
            Ok(job) => Some(job),
            Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => None,
        };
        wait = Duration::from_secs(3600);
        if STOP.load(Ordering::Acquire) {
            break;
        }
        let settings = match Settings::load(&home) {
            Ok(s) => s,
            Err(e) => {
                report(Report::new("", "失败", e));
                continue;
            }
        };
        let apps = match session.list() {
            Ok(items) => items
                .into_iter()
                .map(|a| (a.id.clone(), a))
                .collect::<BTreeMap<_, _>>(),
            Err(e) => {
                report(Report::new("", "失败", e));
                continue;
            }
        };
        let mut batch = Batch::default();
        let request = match request {
            Some(Work::Install(source, package)) => {
                let id = package.release.id.clone();
                if apps.contains_key(&id) {
                    report(Report::new(&id, "冲突", "应用已存在，请刷新列表。"));
                    None
                } else {
                    batch.selected = Some((source, package));
                    Some(Work::One(id, Job::Install))
                }
            }
            other => other,
        };
        let mut perform = |id: &str, job| {
            report(Report::new(id, "处理中", "正在处理…"));
            let result = service
                .execute(id, job, &mut batch, settings.sources.get(id), apps.get(id))
                .unwrap_or_else(|err| {
                    Report::new(id, if err == DENIED { "需授权" } else { "失败" }, err)
                });
            let failed = matches!(result.status.as_str(), "失败" | "需授权");
            report(result);
            usize::from(failed)
        };
        match request {
            Some(Work::Install(..)) => unreachable!(),
            Some(Work::Lookup(q)) => {
                let pins: BTreeSet<_> = apps
                    .values()
                    .filter_map(App::declared)
                    .chain(settings.sources.values().cloned())
                    .filter(|s| {
                        !s.public_key.is_empty()
                            && crate::settings::address(&s.source)
                                .is_ok_and(|s| s.eq_ignore_ascii_case(&q.source))
                    })
                    .map(|s| s.public_key.to_ascii_lowercase())
                    .collect();
                (q.done)(if pins.len() > 1 {
                    Err("同一仓库存在多个签名，请核对来源。")
                } else {
                    discover(
                        &q.source,
                        q.choice.as_ref(),
                        pins.first().map(String::as_str),
                    )
                });
            }
            Some(Work::One(id, job)) => {
                perform(&id, job);
            }
            Some(Work::Batch { install, checked }) => {
                let mut total = 0;
                let mut issues = 0;
                report(Report::new("", "", "正在逐项处理…"));
                for (id, app) in &apps {
                    if checked.as_ref().is_some_and(|ids| !ids.contains(id)) {
                        continue;
                    }
                    if STOP.load(Ordering::Acquire) {
                        return;
                    }
                    if app.status == "missing" {
                        continue;
                    }
                    total += 1;
                    issues += perform(id, if install { Job::Update } else { Job::Check });
                }
                if total == 0 {
                    report(Report::new("", "跳过", "没有可处理的已安装应用。"))
                } else {
                    report(Report::new(
                        "",
                        "",
                        format!(
                            "{}完成：{total} 项，需处理 {issues} 项。",
                            if install { "更新" } else { "检查" }
                        ),
                    ))
                }
            }
            Some(Work::Reschedule) => {
                due.clear();
                for (id, cfg) in &settings.sources {
                    due.insert(
                        id.clone(),
                        Instant::now() + Duration::from_secs(cfg.interval_hours as u64 * 3600),
                    );
                }
            }
            None => {}
        }
        for (id, cfg) in &settings.sources {
            if cfg.interval_hours == 0 || STOP.load(Ordering::Acquire) {
                continue;
            }
            let at = due.entry(id.clone()).or_insert_with(Instant::now);
            if *at <= Instant::now() {
                perform(id, Job::Schedule);
                *at = Instant::now() + Duration::from_secs(cfg.interval_hours as u64 * 3600);
            }
            wait = wait.min(at.saturating_duration_since(Instant::now()));
        }
    }
}
