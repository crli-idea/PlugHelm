//! Local identity and repository queries. Only the Runtime decides what is installed.
use crate::Result;
use crate::remote::{self, Candidate, Source};
pub use plughelm_app::catalog::App as Installed;
use plughelm_sdk::Session;
use std::{collections::BTreeMap, fs, path::Path};

/// 读取已安装项声明的发行来源。
pub fn source(app: &Installed) -> Option<&str> {
    app.metadata.get("distribution.source").map(String::as_str)
}
/// 仅接受就绪且标识和来源相符的目标；已知本地版本时必须升级。
pub fn matches(app: &Installed, c: &Candidate) -> bool {
    app.status == "ready"
        && app.id == c.info.id
        && source(app)
            .and_then(|s| remote::repo(s).ok())
            .is_some_and(|r| r.eq_ignore_ascii_case(&c.repo))
        && (app.version.is_empty()
            || semver::Version::parse(&app.version).is_ok_and(|v| v < c.info.version))
}

/// 从本地元数据构造可与远端版本比较的 Core 记录。
fn core(root: &Path, spec: &serde_yaml_ng::Value) -> Result<Installed> {
    let meta = &spec["metadata"];
    let id = meta["distribution.core"]
        .as_str()
        .ok_or("未声明 Core 标识")?;
    let source = meta["distribution.source"]
        .as_str()
        .ok_or("未声明发行来源")?;
    let version = match fs::read(root.join("core.json")) {
        Ok(bytes) => {
            let info: serde_json::Value = serde_json::from_slice(&bytes)?;
            if info["id"] != id || info["source"] != source {
                return Err("Core 来源或标识不符".into());
            }
            info["version"].as_str().ok_or("缺少 Core 版本")?.to_owned()
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.into()),
    };
    Ok(Installed {
        id: id.to_owned(),
        version,
        status: "ready".into(),
        metadata: BTreeMap::from([("distribution.source".into(), source.into())]),
        ..Default::default()
    })
}

pub(crate) struct Catalog {
    pub host: Session,
    pub core: Installed,
    pub own_id: String,
}
impl Catalog {
    /// 读取自身清单和 Core 信息，建立当前会话的安装目录视图。
    pub fn open(host: Session, root: &Path, home: &Path) -> Result<Self> {
        let bytes = fs::read(home.join("app/plugin.yml"))?;
        let spec: serde_yaml_ng::Value = serde_yaml_ng::from_slice(&bytes)?;
        let own_id = spec["id"].as_str().ok_or("ID 无效")?.to_owned();
        Ok(Self {
            host,
            core: core(root, &spec)?,
            own_id,
        })
    }

    /// 判断目标是否涉及 Core 或更新器自身，需要退出会话才能替换。
    pub fn restart_required(&self, id: &str) -> bool {
        id == self.own_id || id == self.core.id
    }

    /// 将 Core 与宿主列出的应用合并为完整检查范围。
    pub fn inventory(&self) -> Result<Vec<Installed>> {
        let mut apps = Installed::list(self.host)?;
        if apps.iter().any(|a| a.id == self.core.id) {
            return Err("Core 标识冲突".into());
        }
        apps.insert(0, self.core.clone());
        Ok(apps)
    }

    /// 按来源合并版本检查，保留其他来源的结果及各自错误。
    pub fn check(&self, feed: &Source, preview: bool) -> Result<(Vec<Candidate>, Vec<String>)> {
        let mut groups = BTreeMap::<String, Vec<Installed>>::new();
        let mut errors = vec![];
        for app in self.inventory()? {
            let Some(origin) = source(&app).filter(|_| app.status == "ready") else {
                continue;
            };
            match remote::repo(origin) {
                Ok(repo) => groups
                    .entry(repo.to_ascii_lowercase())
                    .or_default()
                    .push(app),
                Err(e) => errors.push(format!("{}: {e}", app.id)),
            }
        }
        let groups: Vec<_> = groups.into_values().collect();
        let mut found = vec![];
        for batch in groups.chunks(4) {
            std::thread::scope(|scope| {
                let jobs = batch
                    .iter()
                    .map(|apps| scope.spawn(move || self.query(feed, apps, preview)))
                    .collect::<Vec<_>>();
                for job in jobs {
                    match job.join().unwrap_or_else(|_| Err("查询线程异常".into())) {
                        Ok(items) => found.extend(items),
                        Err(e) => errors.push(e.to_string()),
                    }
                }
            });
        }
        Ok((found, errors))
    }

    /// 为同一来源的安装项筛选可用的新版本。
    fn query(&self, feed: &Source, apps: &[Installed], preview: bool) -> Result<Vec<Candidate>> {
        let source = source(&apps[0]).ok_or("缺少来源")?;
        let ids = apps
            .iter()
            .filter(|a| a.id != self.core.id)
            .map(|a| a.id.as_str())
            .collect::<Vec<_>>();
        let candidates = feed
            .catalog(source, preview, Some(&ids))
            .map_err(|e| format!("{source}: {e}"))?;
        let mut updates = Vec::new();
        for app in apps {
            let core = app.id == self.core.id;
            if let Some(c) = candidates
                .iter()
                .find(|c| c.info.core() == core && matches(app, c))
            {
                updates.push(c.clone());
            }
        }
        Ok(updates)
    }
}
