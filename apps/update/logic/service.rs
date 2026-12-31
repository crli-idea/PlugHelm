//! Commands and valid selections. No HWNDs, control numbers or message loop.
use crate::Result;
use crate::{
    catalog::{Catalog, Installed, matches},
    install::{Storage, activate},
    package, plan,
    remote::{Candidate, Source},
    transaction::Target,
};
use plughelm_sdk::{START_INSTANCE, STOP_INSTANCE, Session};
use std::{fs, path::Path};

pub struct Service {
    catalog: Catalog,
    storage: Storage,
    source: Source,
    stop: tokio::sync::watch::Sender<bool>,
}

pub enum Command {
    Installed,
    Check(bool),
    Search(String, bool),
    Install(usize),
    Update(usize),
    All,
    Remove(usize),
}

#[derive(Default)]
pub enum Items {
    #[default]
    Empty,
    Installed(Vec<Installed>),
    Search(Vec<Candidate>),
    Updates(Vec<Candidate>),
}

impl Items {
    /// 仅在当前结果包含待升级项时允许全部更新。
    pub fn can_update_all(&self) -> bool {
        matches!(self, Self::Updates(items) if !items.is_empty())
    }
    /// 从搜索或更新结果中按下标取得候选包，拒绝无效选择。
    fn candidate(&self, index: usize) -> Result<&Candidate> {
        let (Self::Search(rows) | Self::Updates(rows)) = self else {
            return Err("请先查找插件或检查更新".into());
        };
        rows.get(index).ok_or_else(|| "请选择版本".into())
    }
}

pub type Output = Result<(Items, String)>;
enum Change<'a> {
    Install(&'a Candidate),
    Upgrade(&'a Candidate),
    Remove(&'a str),
}

impl Service {
    /// 通知在途下载和启动检查结束。
    pub fn cancel(&self) {
        self.stop.send_replace(true);
    }
    /// 为当前实例建立存储、安装清单和远端来源。
    pub fn new(host: Session, data: &Path) -> Result<Self> {
        let storage = Storage::open(data)?;
        let catalog = Catalog::open(host, storage.root()?, &storage.home)?;
        let (stop, signal) = tokio::sync::watch::channel(false);
        Ok(Self {
            catalog,
            storage,
            source: Source { stop: signal },
            stop,
        })
    }

    /// 检查本次启动是否需要向更新助手报告就绪。
    pub fn check_startup(&self) -> Result<Option<std::thread::JoinHandle<()>>> {
        plan::startup(&self.storage.temp, self.catalog.host, self.stop.subscribe())
    }

    /// 逐项在线升级，再交接需要重启的目标。中途失败即停，已成功的项目不回退。
    fn update(&self, selected: &[Candidate]) -> Result<String> {
        if selected.is_empty() {
            return Err("没有可更新的项目".into());
        }
        let (system, ordinary): (Vec<_>, Vec<_>) = selected
            .iter()
            .partition(|c| self.catalog.restart_required(&c.info.id));
        let session = system
            .first()
            .map(|_| plan::session(self.catalog.host))
            .transpose()?;
        let mut done = Vec::new();
        for c in ordinary {
            let result = self
                .change(Change::Upgrade(c))
                .map_err(|e| format!("{}: {e}；{}", c.info.id, done.join("；")))?;
            done.push(result);
        }
        let Some(session) = session else {
            return Ok(done.join("；"));
        };
        let stage = |c: &Candidate, path: &Path| self.stage(c, path);
        plan::restart(
            session,
            system,
            &self.catalog,
            &self.storage,
            &self.stop,
            stage,
        )
        .map_err(|e| format!("{e}；{}", done.join("；")).into())
    }

    /// 将候选包下载并展开到独立暂存目录。
    fn stage(&self, candidate: &Candidate, dir: &Path) -> Result<()> {
        let bytes = self.source.download(candidate)?;
        if *self.stop.borrow() {
            return Err("已取消".into());
        }
        package::unpack(&bytes, candidate, dir)
    }

    /// 根据安装、升级或卸载意图定位目标并准备文件变更。
    fn change(&self, change: Change<'_>) -> Result<String> {
        use Change::*;
        let (id, next) = match change {
            Install(c) | Upgrade(c) => (c.info.id.as_str(), Some(c)),
            Remove(id) => (id, None),
        };
        if self.catalog.restart_required(id) || next.is_some_and(|c| c.info.core()) {
            return Err("系统组件只能通过更新操作替换".into());
        }
        let current = Installed::list(self.catalog.host)?
            .into_iter()
            .find(|app| app.id == id);
        let dest = match (change, &current) {
            (Install(c), None) => self.storage.destination(c)?,
            (Upgrade(c), Some(a)) if matches(a, c) => self.storage.location(a)?,
            (Remove(_), Some(a)) if a.status == "ready" => {
                let path = self.storage.location(a)?;
                self.storage.remember(a, &path)?;
                path
            }
            _ => return Err("插件状态、来源或版本不匹配，请刷新".into()),
        };
        let existing = current.is_some();
        let work = self.storage.work()?;
        let target = Target {
            new: next.map(|_| work.join("staged")),
            dest,
            old: work.join("backup"),
        };
        let result = self.apply(id, next, existing, target);
        if result.is_ok() || !work.join("backup").exists() {
            let _ = fs::remove_dir_all(work);
        }
        result
    }

    /// 协调实例停用、文件替换及恢复启动，失败时返回具体原因。
    fn apply(
        &self,
        id: &str,
        next: Option<&Candidate>,
        existing: bool,
        target: Target,
    ) -> Result<String> {
        if let (Some(c), Some(path)) = (next, &target.new) {
            self.stage(c, path)?;
        }
        if *self.stop.borrow() {
            return Err("已取消".into());
        }
        let host = self.catalog.host;
        if existing {
            host.request(STOP_INSTANCE, id)?;
        }
        activate(target, existing, || {
            host.request(START_INSTANCE, id)
                .map(|_| ())
                .map_err(Into::into)
        })?;
        Ok(match next {
            Some(c) => format!(
                "已{} {id} {}",
                if existing { "更新" } else { "安装" },
                c.info.version
            ),
            None => format!("已卸载 {id}，保留配置和数据"),
        })
    }

    /// 汇总可升级项和各来源的检查错误。
    fn report(&self, preview: bool) -> Output {
        let (updates, errors) = self.catalog.check(&self.source, preview)?;
        let mut note = match (updates.is_empty(), errors.is_empty()) {
            (true, true) => "检查完成，未发现可用更新。".into(),
            (true, false) => "部分来源检查失败。".into(),
            _ => format!("找到 {} 个更新。", updates.len()),
        };
        if updates
            .iter()
            .any(|c| self.catalog.restart_required(&c.info.id))
        {
            note.push_str("更新系统组件将重启 PlugHelm。")
        }
        note.push_str(&errors.join("；"));
        Ok((Items::Updates(updates), note))
    }

    /// 用当前结果解析用户命令，返回下一份列表或操作反馈。
    pub fn execute_command(&self, cmd: Command, items: &Items) -> Output {
        use Command::*;
        let message = match cmd {
            Installed => format!(
                "{}选择已安装插件，或输入 GitHub 仓库查找新插件。",
                self.storage.last_update()
            ),
            Check(preview) => return self.report(preview),
            Search(source, preview) => {
                let found = self.source.catalog(&source, preview, None)?;
                let note = format!("找到 {} 个候选版本。", found.len());
                return Ok((Items::Search(found), note));
            }
            Install(index) => self.change(Change::Install(items.candidate(index)?))?,
            Remove(index) => {
                let Items::Installed(rows) = items else {
                    return Err("请先打开已安装列表".into());
                };
                self.change(Change::Remove(&rows.get(index).ok_or("请选择插件")?.id))?
            }
            Update(index) => self.update(std::slice::from_ref(items.candidate(index)?))?,
            All => {
                let Items::Updates(rows) = items else {
                    return Err("请先检查更新".into());
                };
                self.update(rows)?
            }
        };
        Ok((Items::Installed(self.catalog.inventory()?), message))
    }
}
