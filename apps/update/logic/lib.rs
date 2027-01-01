//! Headless application tree operations. UI never receives file handles or a mutable host registry.
pub mod install;
pub mod plan;
pub mod repository;
use anyhow::{Context, Result, ensure};
use install::{Job, request};
pub use plan::{CORE, Mode, Row, covers};
use plughelm_sdk::{EXIT, LIST, SESSION_INFO, Session};
use plughelm_tree::Node;
use serde_json::Value;
use std::{
    collections::BTreeSet,
    fs,
    io::Write,
    path::PathBuf,
    process::{Command, Stdio},
};

#[derive(Clone)]
pub struct Service {
    pub host: Session,
    pub data: PathBuf,
    pub program: PathBuf,
}
#[derive(Default)]
pub struct View {
    pub rows: Vec<Row>,
    local: Node,
    remote: Node,
    before: String,
    repo: repository::Catalog,
}

impl Service {
    /// Read the local selection and, only on explicit request, resolve a repository or all installed sources.
    pub fn load(&self, query: Option<&str>) -> Result<View> {
        let manager = self.info()?;
        let root = manager.0.parent().context("无安装目录")?;
        let before = fs::read_to_string(root.join("data/plugin.yml"))?;
        let local: Node = serde_yaml_ng::from_str(&before)?;
        let mut repo = repository::Catalog::default();
        let mut sources = BTreeSet::new();
        if let Some(input) = query {
            if !input.is_empty() {
                sources.insert(repository::source(input)?);
            } else {
                for node in &local.children {
                    if !node.text("source").is_empty() {
                        sources.insert(repository::source(node.text("source"))?);
                    }
                }
                if let Some(s) = local.fields.get("core").and_then(|v| v["source"].as_str()) {
                    sources.insert(repository::source(s)?);
                }
            }
        }
        let remote = repo.load(&sources.into_iter().collect::<Vec<_>>())?;
        let rows = plan::rows(
            &local,
            &remote,
            query.is_some_and(|x| !x.is_empty()),
            &root.join("plugins"),
        )?;
        Ok(View {
            local,
            remote,
            rows,
            before,
            repo,
        })
    }
    /// Resolve the actual manager path and session information using the public callback.
    fn info(&self) -> Result<(PathBuf, Value)> {
        let info: Value = serde_json::from_str(&request(self.host, SESSION_INFO, "")?)?;
        Ok((
            PathBuf::from(info["executable"].as_str().context("会话无程序路径")?).canonicalize()?,
            info,
        ))
    }
    /// Snapshot live targets once and refuse replacement while callbacks are active.
    fn running(&self, changes: &[plan::Change]) -> Result<Vec<String>> {
        let rows: Vec<Value> = serde_json::from_str(&request(self.host, LIST, "")?)?;
        let mut running = vec![];
        for row in rows {
            let id = row["id"].as_str().context("无效实例")?;
            if changes.iter().any(|c| c.key == CORE || covers(&c.key, id)) {
                ensure!(
                    !matches!(
                        row["status"].as_str(),
                        Some("busy" | "cleanup_failed" | "restart")
                    ),
                    "目标需要重启或仍在使用"
                );
                if row["status"] == "ready" {
                    running.push(id.to_owned())
                }
            }
        }
        Ok(running)
    }
    /// Hand the private job to one helper, then request exit only after it holds both process handles.
    fn handoff(&self, stage: tempfile::TempDir, job: Job, info: Value) -> Result<()> {
        ensure!(info["standalone"] == true, "请在常驻会话中更新核心或自身");
        let exe = stage.path().join("apply.exe");
        fs::copy(self.program.join("update-helper.exe"), &exe)?;
        let mut child = Command::new(&exe)
            .arg(stage.path())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let mut pipe = child.stdin.take().unwrap();
        serde_json::to_writer(&mut pipe, &(&job, &info))?;
        pipe.write_all(&[10])?;
        pipe.flush()?;
        let mut ack = [0];
        std::io::Read::read_exact(&mut child.stdout.take().context("无法连接助手")?, &mut ack)?;
        ensure!(ack == [1], "助手未就绪");
        request(self.host, EXIT, "")?;
        let _ = stage.keep();
        pipe.write_all(&[1])?;
        drop(pipe);
        Ok(())
    }
    /// Acquire an exclusive operation slot and stage selected assets. The optional temp setting is relative to the App's own data.
    pub fn execute(
        &self,
        view: &View,
        keys: Vec<String>,
        mode: Mode,
        folder: &str,
    ) -> Result<bool> {
        let (manager, info) = self.info()?;
        let root = manager.parent().unwrap().to_owned();
        let lock = fs::File::options()
            .create(true)
            .write(true)
            .truncate(false)
            .open(root.join("data/.change.lock"))?;
        lock.try_lock().context("已有变更进行中")?;
        let (next, changes) = plan::plan(&view.local, &view.remote, keys, mode, folder)?;
        let running = self.running(&changes)?;
        let config = self.data.join("config.yml");
        let options: Value = if config.exists() {
            serde_yaml_ng::from_slice(&fs::read(config)?)?
        } else {
            Value::Null
        };
        let temp = self.data.join(options["temp"].as_str().unwrap_or("temp"));
        fs::create_dir_all(&temp)?;
        let stage = tempfile::Builder::new()
            .prefix("change-")
            .tempdir_in(temp)?;
        let job = Job::prepare(
            manager,
            view.before.clone(),
            &next,
            &changes,
            stage.path(),
            &view.repo.releases,
            &running,
        )?;
        let restart = changes
            .iter()
            .any(|c| c.key == CORE || self.program.starts_with(root.join("plugins").join(&c.path)));
        if restart {
            self.handoff(stage, job, info)?;
        } else if let Err(error) = job.apply(Some(self.host)) {
            if job.needs_recovery() {
                let backup = stage.keep();
                return Err(error.context(format!("恢复文件保留在 {}", backup.display())));
            }
            return Err(error);
        }
        Ok(restart)
    }
}

#[cfg(test)]
#[path = "../test/changes.rs"]
mod tests;

pub use anyhow::Error;
impl View {
    /// Whether this snapshot has a release to act on.
    pub fn checked(&self) -> bool {
        !self.repo.releases.is_empty()
    }
}
