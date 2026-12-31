use crate::transaction::{Plan, SessionInfo};
use crate::{Result, install::Storage};
use crate::{
    catalog::{Catalog, Installed},
    remote::Candidate,
};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    path::Path,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// 取得当前会话的进程身份，供助手等待原进程退出。
pub(super) fn session(host: plughelm_sdk::Session) -> Result<SessionInfo> {
    let text = host.request(plughelm_sdk::SESSION_INFO, "")?;
    let info: SessionInfo = serde_json::from_str(&text)?;
    if !info.standalone || info.runtime != std::process::id() {
        return Err("请从正常运行的 PlugHelm 会话更新系统组件".into());
    }
    Ok(info)
}

/// 为需停机的目标生成替换计划并交给临时助手执行。
pub(super) fn restart(
    session: SessionInfo,
    items: Vec<&Candidate>,
    catalog: &Catalog,
    storage: &Storage,
    stage: impl Fn(&Candidate, &Path) -> Result<()>,
) -> Result<String> {
    let installed = catalog.inventory()?;
    let mut plan = Plan::snapshot(catalog, &storage.home, session, &installed);
    let work = storage.work()?;
    let result = (|| {
        for item in items {
            let id = &item.info.id;
            if !installed
                .iter()
                .any(|a| a.status == "ready" && a.matches(item))
            {
                return Err(format!("{id} 的来源或版本不符，请重新检查更新").into());
            }
            let core = id == &catalog.core.id;
            if core != item.info.core()
                || (!core && !item.info.files.contains_key("update-helper.exe"))
            {
                return Err("缺少系统组件或更新助手".into());
            }
            stage(item, &work.join(if core { "core" } else { "app" }))?;
            if core {
                plan.core = item.info.files.clone();
            } else {
                plan.ready.insert(id.clone(), item.info.version.to_string());
                plan.app = item.info.files.clone();
            }
        }
        plan.handoff(&work, catalog.host)
    })();
    if result.is_err() {
        let _ = fs::remove_dir_all(work);
    }
    result.map(|_| "正在重启 PlugHelm…".into())
}

impl Plan {
    /// 记录会话、更新器位置和重启后应就绪的应用版本，文件清单由暂存步骤补入。
    fn snapshot(
        catalog: &Catalog,
        home: &Path,
        session: SessionInfo,
        installed: &[Installed],
    ) -> Self {
        Plan {
            session,
            home: home.to_owned(),
            updater: catalog.own_id.clone(),
            ready: installed
                .iter()
                .filter(|a| a.status == "ready" && a.id != catalog.core.id)
                .map(|a| (a.id.clone(), a.version.clone()))
                .collect(),
            app: BTreeMap::new(),
            core: BTreeMap::new(),
        }
    }

    // The helper opens both live process handles before we ask the session to exit.
    /// 启动助手并发送计划；收到就绪确认后才请求宿主退出并放行替换。
    fn handoff(&self, work: &Path, host: plughelm_sdk::Session) -> Result<()> {
        let exe = work.join("update-helper.exe");
        fs::copy(self.home.join("app/update-helper.exe"), &exe)?;
        let mut command = Command::new(exe);
        #[cfg(windows)]
        std::os::windows::process::CommandExt::creation_flags(&mut command, 0x08000000);
        let mut child = command
            .current_dir(work)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut input = child.stdin.take().unwrap();
        let data = serde_json::to_vec(self)?;
        input
            .write_all(&data)
            .and_then(|_| input.write_all(b"\n"))?;
        let mut reply = [0];
        if child.stdout.take().unwrap().read_exact(&mut reply).is_err() || reply != [1] {
            return Err("更新助手未就绪，请检查临时目录和会话".into());
        }
        host.request(plughelm_sdk::EXIT, "")?;
        Ok(input.write_all(&[1])?)
    }
}

/// 仅在有效更新任务中启动验证线程，验证失败时请求退出以便回滚。
pub(super) fn startup(
    temp: &Path,
    host: plughelm_sdk::Session,
    stop: tokio::sync::watch::Receiver<bool>,
) -> Result<Option<thread::JoinHandle<()>>> {
    let Ok(name) = std::env::var("PH_UPDATE_JOB") else {
        return Ok(None);
    };
    if !name.starts_with("job-") || !name[4..].bytes().all(|c| c.is_ascii_digit() || c == b'-') {
        return Ok(None);
    }
    let work = temp.join(name);
    if work.canonicalize().as_ref().ok() != Some(&work) {
        return Ok(None);
    }
    let expected: BTreeMap<String, String> = fs::read(work.join("expected"))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .ok_or("缺少更新记录")?;
    let handle = thread::Builder::new()
        .spawn(move || {
            if !expected.is_empty() && !healthy(host, &stop, &work, &expected) {
                if !*stop.borrow() {
                    let _ = host.request(plughelm_sdk::EXIT, "");
                }
                return;
            }
            cleanup(&stop, &work);
        })
        .map_err(|_| "无法验证启动")?;
    Ok(Some(handle))
}

/// 限时等待预期版本全部就绪，成功才写入确认文件。
fn healthy(
    host: plughelm_sdk::Session,
    stop: &tokio::sync::watch::Receiver<bool>,
    work: &Path,
    expected: &BTreeMap<String, String>,
) -> bool {
    let until = Instant::now() + Duration::from_secs(10);
    while !*stop.borrow() && Instant::now() < until {
        if Catalog::list(host).is_ok_and(|apps| {
            expected.iter().all(|(id, v)| {
                apps.iter()
                    .any(|a| a.status == "ready" && a.id == *id && a.version == *v)
            })
        }) {
            return fs::write(work.join("ready"), b"ready").is_ok();
        }
        thread::sleep(Duration::from_millis(100));
    }
    false
}

/// 等待助手完成并释放可执行文件，再清理本次任务的临时记录。
fn cleanup(stop: &tokio::sync::watch::Receiver<bool>, work: &Path) {
    for _ in 0..60 {
        if *stop.borrow() {
            return;
        }
        if work.join("finished").is_file()
            && fs::remove_file(work.join("update-helper.exe")).is_ok()
        {
            for file in ["finished", "expected", "ready"] {
                let _ = fs::remove_file(work.join(file));
            }
            let _ = fs::remove_dir(work);
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }
}
