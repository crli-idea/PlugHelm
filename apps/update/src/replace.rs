//! One short-lived helper, started from a unique job directory by this App.
use crate::{
    session::Process,
    transaction::{Plan, Target, Transaction},
};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{self, BufRead, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

/// 把未满足的替换条件转换为统一的输入错误。
fn require(ok: bool) -> io::Result<()> {
    if ok {
        Ok(())
    } else {
        Err(io::Error::other("invalid update job"))
    }
}

/// 逐项核对文件摘要与总数，拒绝缺失、额外或已更改的文件。
fn verify(folder: &Path, files: &BTreeMap<String, String>) -> io::Result<()> {
    let mut count = 0;
    visit(folder, |path, name| {
        let key = name.to_string_lossy().replace('\\', "/");
        let digest = format!("{:x}", Sha256::digest(fs::read(path)?));
        count += 1;
        require(files.get(&key) == Some(&digest))
    })?;
    require(count == files.len())
}

/// 遍历规范目录内的文件，拒绝路径重定向后越界。
fn visit(root: &Path, mut file: impl FnMut(&Path, &Path) -> io::Result<()>) -> io::Result<()> {
    require(root.canonicalize()? == root)?;
    let mut dirs = vec![root.to_owned()];
    while let Some(dir) = dirs.pop() {
        for item in fs::read_dir(dir)? {
            let path = item?.path();
            require(path.canonicalize()? == path)?;
            if path.is_dir() {
                dirs.push(path)
            } else {
                file(&path, path.strip_prefix(root).unwrap())?;
            }
        }
    }
    Ok(())
}

struct Job {
    work: PathBuf,
    root: PathBuf,
    plan: Plan,
    manager: Process,
    runtime: Process,
}

impl Job {
    /// 从助手自身位置还原任务目录并核对计划及原会话身份。
    fn open(plan: Plan) -> io::Result<Self> {
        let mut work = std::env::current_exe()?.canonicalize()?;
        require(work.pop())?;
        let info = &plan.session;
        require(
            info.standalone && Path::new(&info.lease).file_name() == Some(info.lease.as_ref()),
        )?;
        let runtime = Process::open(info.runtime)?;
        let manager = Process::open(info.manager)?;
        let root = manager.image.parent().unwrap().to_owned();
        let app = plan.home.join("app");
        require(
            runtime.image.parent() == Some(root.as_path())
                && runtime.image != manager.image
                && app.starts_with(root.join("plugins"))
                && app.canonicalize()? == app
                && !work.starts_with(&app)
                && !plan.ready.is_empty()
                && (!plan.core.is_empty() || !plan.app.is_empty()),
        )?;
        require(
            fs::read(work.join("update-helper.exe"))? == fs::read(app.join("update-helper.exe"))?,
        )?;
        Ok(Self {
            work,
            root,
            plan,
            manager,
            runtime,
        })
    }

    /// 重新构造并核验替换目标；交接前和旧会话退出后各检查一次，防止等待期间文件被改动。
    fn targets(&self) -> io::Result<Vec<Target>> {
        let mut targets = vec![];
        if !self.plan.core.is_empty() {
            let dir = self.work.join("core");
            verify(&dir, &self.plan.core)?;
            require(self.plan.core.len() == 3)?;
            for dest in [
                self.manager.image.clone(),
                self.runtime.image.clone(),
                self.root.join("core.json"),
            ] {
                let name = dest
                    .file_name()
                    .unwrap()
                    .to_str()
                    .ok_or_else(|| io::Error::other("filename"))?;
                require(self.plan.core.contains_key(name))?;
                targets.push(Target {
                    old: self.work.join("backup").join(name),
                    new: Some(dir.join(name)),
                    dest,
                });
            }
        }
        if !self.plan.app.is_empty() {
            let new = self.work.join("app");
            verify(&new, &self.plan.app)?;
            targets.push(Target {
                dest: self.plan.home.join("app"),
                new: Some(new),
                old: self.work.join("backup/app"),
            });
        }
        for t in &targets {
            require(
                !t.old.try_exists()? && (!t.dest.try_exists()? || t.dest.canonicalize()? == t.dest),
            )?;
        }
        Ok(targets)
    }

    /// 独占会话锁，避免替换期间其他实例启动。
    fn lock(&self) -> io::Result<fs::File> {
        let lease = fs::File::options()
            .read(true)
            .write(true)
            .open(self.root.join(&self.plan.session.lease))?;
        lease.try_lock()?;
        Ok(lease)
    }

    /// 启动带当前任务标识的管理进程。
    fn start(&self) -> io::Result<Child> {
        Command::new(&self.manager.image)
            .current_dir(&self.root)
            .env("PH_UPDATE_JOB", self.work.file_name().unwrap())
            .arg("--run")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    }

    // Exercise only the new Core and updater. A bad DLL cannot leave other Apps
    // running in a session with no way to request a graceful exit.
    /// 仅在隔离目录试运行 Core 和更新器，验证完成后清理探测环境。
    fn probe(&self) -> io::Result<()> {
        let dir = self.work.join("probe");
        let app = dir.join("plugins/check/app");
        fs::create_dir_all(&app)?;
        for exe in [&self.manager.image, &self.runtime.image] {
            fs::copy(exe, dir.join(exe.file_name().unwrap()))?;
        }
        visit(&self.plan.home.join("app"), |path, name| {
            let dest = app.join(name);
            fs::create_dir_all(dest.parent().unwrap())?;
            fs::copy(path, dest).map(|_| ())
        })?;
        self.probe_session(&dir)
    }

    /// 通过显式管道会话验证管理进程可以报告预期状态并退出。
    fn probe_session(&self, dir: &Path) -> io::Result<()> {
        let mut child = Command::new(dir.join(self.manager.image.file_name().unwrap()))
            .arg("--stdio")
            .env_remove("PH_UPDATE_JOB")
            .current_dir(dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        // Public PH v1 LIST followed by EXIT; the isolated catalog has one entry.
        child
            .stdin
            .take()
            .unwrap()
            .write_all(b"PH\x01\x01\0\0\0\x01\0\0\0\0PH\x01\x04\0\0\0\x02\0\0\0\0")?;
        wait(&mut child)?;
        let reply = child.wait_with_output()?;
        let data = reply.stdout;
        require(
            reply.status.success() && data.starts_with(b"PH\x01\x80\0\0\0\x01") && data.len() >= 12,
        )?;
        let n = u32::from_be_bytes(data[8..12].try_into().unwrap()) as usize;
        let body = data.get(12..12 + n).ok_or(io::ErrorKind::InvalidData)?;
        let [app]: [serde_json::Value; 1] = serde_json::from_slice(body)?;
        let id = &self.plan.updater;
        let expected = self.plan.ready.get(id).ok_or(io::ErrorKind::InvalidData)?;
        require(app["id"] == *id && app["status"] == "ready" && app["version"] == *expected)
    }

    /// 限时等待新会话就绪，同时检查进程是否提前退出。
    fn wait_ready(&self, child: &mut Child) -> io::Result<()> {
        let until = Instant::now() + Duration::from_secs(13);
        while Instant::now() < until {
            require(child.try_wait()?.is_none())?;
            if self.work.join("ready").is_file() {
                return Ok(());
            }
            sleep(Duration::from_millis(80));
        }
        Err(io::Error::other("health timeout"))
    }

    /// 等原会话退出后替换；启动失败时先等新进程退出再回滚，若仍在运行则保留备份。
    fn apply(&self) -> io::Result<&'static str> {
        self.runtime.wait()?;
        self.manager.wait()?;
        let mut lease = Some(self.lock()?);
        let mut tx = Transaction::default();
        let mut active = None;
        let result = (|| -> io::Result<()> {
            for target in self.targets()? {
                tx.apply(target)?;
            }
            self.probe()?;
            drop(lease.take());
            self.wait_ready(active.insert(self.start()?))
        })();
        if result.is_ok() {
            return Ok("committed");
        }
        if let Some(mut child) = active {
            // A locked installation must not be overwritten, even during rollback.
            wait(&mut child)
                .map_err(|e| io::Error::new(e.kind(), "session still running; backup retained"))?;
        }
        if lease.is_none() {
            lease = Some(self.lock()?);
        }
        tx.rollback()?;
        drop(lease);
        fs::write(self.work.join("expected"), b"{}")?;
        self.start()?;
        Ok("rolled_back")
    }
}

/// 限时等待子进程自行退出，超时则返回错误。
fn wait(child: &mut Child) -> io::Result<()> {
    let end = Instant::now() + Duration::from_secs(12);
    while child.try_wait()?.is_none() {
        if Instant::now() >= end {
            return Err(io::ErrorKind::TimedOut.into());
        }
        sleep(Duration::from_millis(60));
    }
    Ok(())
}

/// 从标准输入读取计划，完成握手后执行替换并记录结果。
pub fn run() -> io::Result<()> {
    let mut input = io::stdin().lock();
    let mut line = String::new();
    input.read_line(&mut line)?;
    let job = Job::open(serde_json::from_str(&line)?)?;
    job.targets()?;
    fs::create_dir(job.work.join("backup"))?;
    fs::write(
        job.work.join("expected"),
        serde_json::to_vec(&job.plan.ready)?,
    )?;
    io::stdout().write_all(&[1])?;
    io::stdout().flush()?;
    let mut go = [0];
    input.read_exact(&mut go)?;
    require(go == [1])?;
    let result = job.apply();
    let status = match &result {
        Ok(s) => s.to_string(),
        Err(e) => format!("failed: {e}"),
    };
    // Readers must never see a truncated result while the helper publishes it.
    let pending = job.work.join("result.pending");
    fs::write(&pending, &status)?;
    fs::rename(pending, job.work.parent().unwrap().join("update-state"))?;
    if result.is_ok() {
        for name in ["backup", "app", "core", "probe"] {
            let _ = fs::remove_dir_all(job.work.join(name));
        }
        fs::write(job.work.join("finished"), &status)?;
    }
    result.map(|_| ())
}

#[cfg(test)]
#[path = "../test/swap.rs"]
mod tests;
