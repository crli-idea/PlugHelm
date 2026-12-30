//! Update owns the package journal. Only the Runtime can stop or start a module.
use super::service::{App, DENIED, Session};
use crate::settings::valid_id;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

type Files = BTreeMap<String, String>;
pub enum Change {
    Install(Files),
    Rollback,
    Remove,
}
const SCOPE: u32 = 11;
const STOP: u32 = 12;
const START: u32 = 13;
#[derive(Serialize, Deserialize)]
struct Plan {
    target: String,
    running: bool,
    old: Files,
    next: Files,
}
fn require(ok: bool) -> io::Result<()> {
    if ok {
        Ok(())
    } else {
        Err(io::Error::other("invalid_revision"))
    }
}
fn plain(dir: &Path) -> io::Result<()> {
    require(dir.is_dir() && dir.canonicalize()? == dir)
}
fn folder(root: &Path, name: &str) -> io::Result<PathBuf> {
    require(
        !name.is_empty()
            && !name.contains(['/', '\\', ':', '\0'])
            && !matches!(name, "." | "..")
            && !name.ends_with([' ', '.']),
    )?;
    let p = root.join(name);
    if !p.try_exists()? {
        fs::create_dir(&p)?;
    }
    plain(&p)?;
    Ok(p)
}
fn location(root: &Path, path: &str, create: bool) -> io::Result<PathBuf> {
    let mut dir = root.join("plugins");
    plain(&dir)?;
    let mut parts = path.split('/').peekable();
    let mut depth = 0;
    while let Some(name) = parts.next() {
        if parts.peek().is_none() && create {
            dir = folder(&dir, name)?;
        } else {
            require(
                !name.is_empty() && !name.contains(['\\', ':']) && !matches!(name, "." | ".."),
            )?;
            dir.push(name);
            plain(&dir)?;
        }
        let marker = dir.join("group.yml");
        if parts.peek().is_some() {
            depth += 1;
            require(
                depth <= 16
                    && marker.symlink_metadata()?.is_file()
                    && !dir.join("app").try_exists()?,
            )?;
        } else {
            require(!marker.try_exists()?)?;
        }
    }
    Ok(dir.join("app"))
}
fn inventory(dir: &Path) -> io::Result<Files> {
    if !dir.try_exists()? {
        return Ok(Files::new());
    }
    plain(dir)?;
    let mut files = Files::new();
    let mut total = 0;
    for entry in fs::read_dir(dir)? {
        let item = entry?;
        let path = item.path();
        let name = item
            .file_name()
            .into_string()
            .map_err(|_| io::Error::other("bad_filename"))?;
        require(item.file_type()?.is_file() && path.canonicalize()? == path && files.len() < 64)?;
        total += item.metadata()?.len();
        require(total <= 128 * 1024 * 1024)?;
        files.insert(name, format!("{:x}", Sha256::digest(fs::read(path)?)));
    }
    require(files.contains_key("plugin.yml"))?;
    Ok(files)
}
fn safe_remove(dir: &Path) -> io::Result<()> {
    if dir.try_exists()? {
        plain(dir)?;
        fs::remove_dir_all(dir)?;
    }
    Ok(())
}
fn put(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut out = File::create_new(path)?;
    out.write_all(bytes)?;
    out.sync_all()
}
#[derive(Deserialize)]
struct Scope {
    path: Option<String>,
    identities: Vec<String>,
}
#[derive(Deserialize)]
struct Manifest {
    id: String,
    version: String,
    entry: String,
}
fn inspect(dir: &Path, id: &str, files: &Files, scope: &Scope) -> crate::Result<Manifest> {
    let manifest = fs::read(dir.join("plugin.yml")).map_err(|_| "无法读取清单。")?;
    let m: Manifest = serde_yaml_ng::from_slice(&manifest).map_err(|_| "清单无效。")?;
    let module = files.get(&m.entry).ok_or("缺少入口文件。")?;
    if m.id != id || m.version.is_empty() {
        return Err("目标身份不一致。");
    }
    if !scope.identities.is_empty()
        && !scope
            .identities
            .contains(&format!("{}/{module}", files["plugin.yml"]))
    {
        return Err(DENIED);
    }
    Ok(m)
}

fn save(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temp = path.with_extension("tmp");
    if temp.try_exists()? {
        fs::remove_file(&temp)?;
    }
    put(&temp, bytes)?;
    fs::rename(temp, path)
}

fn accept(cache: &Path, plan: &Plan) -> io::Result<()> {
    if cache.join("old").exists() {
        safe_remove(&cache.join("previous"))?;
        fs::rename(cache.join("old"), cache.join("previous"))?;
    }
    if !plan.old.is_empty() {
        require(inventory(&cache.join("previous"))? == plan.old)?;
        save(
            &cache.join("previous.json"),
            &serde_json::to_vec(&plan.old)?,
        )?;
    }
    fs::remove_file(cache.join("committed"))
}

struct Target<'a> {
    session: Session,
    id: &'a str,
    cache: PathBuf,
    active: PathBuf,
    scope: Scope,
    target: String,
}
const IO: &str = "程序包目录或校验异常，已停止操作。";
impl<'a> Target<'a> {
    fn open(session: Session, data: &Path, id: &'a str, create: bool) -> crate::Result<Self> {
        if !valid_id(id) {
            return Err("无效的应用 ID。");
        }
        let scope: Scope =
            serde_json::from_slice(&session.request(SCOPE, id)?).map_err(|_| DENIED)?;
        let root = std::env::current_exe()
            .and_then(|p| p.parent().unwrap().canonicalize())
            .map_err(|_| IO)?;
        if !data.starts_with(root.join("plugins")) {
            return Err(IO);
        }
        folder(data.parent().ok_or(IO)?, "data").map_err(|_| IO)?;
        let cache = folder(data, "packages")
            .and_then(|p| folder(&p, id))
            .map_err(|_| IO)?;
        let target = scope
            .path
            .clone()
            .unwrap_or_else(|| format!("installed-{id}"));
        let leaf = root.join("plugins").join(&target);
        if scope.path.is_none()
            && leaf.try_exists().map_err(|_| IO)?
            && !cache.join("owned").is_file()
        {
            return Err(DENIED);
        }
        let active = location(&root, &target, create).map_err(|_| IO)?;
        if active.parent() == data.parent() {
            return Err(DENIED);
        }
        if scope.path.is_none() && create && !cache.join("owned").exists() {
            put(&cache.join("owned"), id.as_bytes()).map_err(|_| IO)?;
        }
        Ok(Self {
            session,
            id,
            cache,
            active,
            scope,
            target,
        })
    }
    fn undo(&self, plan: &Plan) -> io::Result<()> {
        let old = self.cache.join("old");
        let current = inventory(&self.active)?;
        if current != plan.old {
            require(inventory(&old)? == plan.old && (current.is_empty() || current == plan.next))?;
            if !current.is_empty() {
                safe_remove(&self.cache.join("rejected"))?;
                fs::rename(&self.active, self.cache.join("rejected"))?;
            }
            if !plan.old.is_empty() {
                fs::rename(old, &self.active)?;
            }
        }
        require(inventory(&self.active)? == plan.old)?;
        if plan.running {
            self.session
                .request(START, self.id)
                .map_err(io::Error::other)?;
        }
        fs::remove_file(self.cache.join("plan"))
    }
    fn apply(&self, plan: &Plan) -> crate::Result<()> {
        let record = self.cache.join("plan");
        save(&record, &serde_json::to_vec(plan).map_err(|_| IO)?).map_err(|_| IO)?;
        if plan.running
            && let Err(e) = self.session.request(STOP, self.id)
        {
            fs::remove_file(&record).map_err(|_| IO)?;
            return Err(e);
        }
        let swap = || -> crate::Result<()> {
            if inventory(&self.active).map_err(|_| IO)? != plan.old {
                return Err(IO);
            }
            if !plan.old.is_empty() {
                fs::rename(&self.active, self.cache.join("old")).map_err(|_| IO)?;
            }
            if !plan.next.is_empty() {
                fs::rename(self.cache.join("incoming"), &self.active).map_err(|_| IO)?;
                if inventory(&self.active).map_err(|_| IO)? != plan.next {
                    return Err(IO);
                }
                if !self.scope.identities.is_empty() {
                    self.session.request(START, self.id)?;
                } else {
                    let listed = self.session.list()?;
                    if !listed
                        .iter()
                        .any(|a| a.id == self.id && a.status == "disabled")
                    {
                        return Err("未能识别新包。");
                    }
                }
            }
            Ok(())
        };
        if let Err(e) = swap() {
            self.undo(plan)
                .map_err(|_| "操作失败，已保留原包和恢复记录。")?;
            return Err(if e == DENIED {
                e
            } else {
                "切换失败，已恢复原状态。"
            });
        }
        fs::rename(record, self.cache.join("committed")).map_err(|_| IO)?;
        accept(&self.cache, plan).map_err(|_| IO)
    }
}

pub fn change(
    session: Session,
    data: &Path,
    id: &str,
    app: Option<&App>,
    change: Change,
) -> crate::Result<&'static str> {
    let remove = matches!(change, Change::Remove);
    let rollback = matches!(change, Change::Rollback);
    let target = Target::open(session, data, id, app.is_none() && !remove)?;
    let cache = &target.cache;
    if ["plan", "committed", "old"]
        .iter()
        .any(|name| cache.join(name).exists())
    {
        return Err("上次操作尚未恢复。");
    }
    let old = inventory(&target.active).map_err(|_| IO)?;
    if let Some(current) = app {
        if old.is_empty()
            || inspect(&target.active, id, &old, &target.scope)?.version != current.version
        {
            return Err("目标已变化，请刷新。");
        }
    } else if !old.is_empty() {
        return Err("应用已存在。");
    }
    let running = app.is_some_and(|a| a.status == "ready");
    let incoming = cache.join("incoming");
    let next = if remove {
        if app.is_none() {
            return Err("未安装此应用。");
        }
        Files::new()
    } else {
        let (source, expected) = if let Change::Install(files) = change {
            (data.join("outbox").join(id), files)
        } else {
            let backup = fs::read(cache.join("previous.json")).map_err(|_| "没有可用的回滚包。")?;
            (
                cache.join("previous"),
                serde_json::from_slice(&backup).map_err(|_| IO)?,
            )
        };
        if expected.is_empty() || inventory(&source).map_err(|_| IO)? != expected {
            return Err(IO);
        }
        let m = inspect(&source, id, &expected, &target.scope)?;
        if app.is_some_and(|a| a.version == m.version) {
            return Err("版本未变化。");
        }
        safe_remove(&incoming).map_err(|_| IO)?;
        fs::create_dir(&incoming).map_err(|_| IO)?;
        for file in expected.keys() {
            put(
                &incoming.join(file),
                &fs::read(source.join(file)).map_err(|_| IO)?,
            )
            .map_err(|_| IO)?;
        }
        if inventory(&incoming).map_err(|_| IO)? != expected {
            return Err(IO);
        }
        expected
    };
    target.apply(&Plan {
        target: target.target.clone(),
        running,
        old,
        next,
    })?;
    let (status, result) = if remove {
        ("removed", "已卸载，保留配置和数据。")
    } else if target.scope.identities.is_empty() {
        ("installed", "已安装，SHA-256 核对通过，未启用。")
    } else {
        ("ready", "安装后 SHA-256 核对通过，启动成功。")
    };
    let _ = save(&cache.join("result"), status.as_bytes());
    Ok(if rollback {
        "已回滚，SHA-256 核对通过。"
    } else {
        result
    })
}

pub fn outcome(home: &Path, id: &str) -> &'static str {
    if !valid_id(id) {
        return "";
    }
    let path = home.join("data/packages").join(id).join("result");
    if path.canonicalize().as_ref().ok() != Some(&path) {
        return "";
    }
    match fs::read_to_string(path).as_deref() {
        Ok("ready") => "安装后 SHA-256 核对通过，启动成功。",
        Ok("installed") => "已安装，SHA-256 核对通过，未启用。",
        Ok("restored") => "上次变更中断，已恢复原状态。",
        Ok("removed") => "已卸载，保留配置和数据。",
        _ => "",
    }
}

fn recover_one(session: Session, data: &Path, id: &str) -> crate::Result<()> {
    let target = Target::open(session, data, id, false)?;
    let cache = &target.cache;
    let committed = cache.join("committed");
    let record = if committed.exists() {
        committed.clone()
    } else {
        cache.join("plan")
    };
    if record.canonicalize().as_ref().ok() != Some(&record) {
        return Err(IO);
    }
    let plan: Plan = serde_json::from_slice(&fs::read(&record).map_err(|_| IO)?).map_err(|_| IO)?;
    if plan.target != target.target {
        return Err(IO);
    }
    let current = inventory(&target.active).map_err(|_| IO)?;
    if record == committed {
        if current != plan.next {
            return Err(IO);
        }
        return accept(cache, &plan).map_err(|_| IO);
    }
    if current != plan.old
        && (!current.is_empty() && current != plan.next
            || inventory(&cache.join("old")).map_err(|_| IO)? != plan.old)
    {
        return Err(IO);
    }
    let running = session
        .list()?
        .iter()
        .any(|app| app.id == id && app.status == "ready");
    if current == plan.old && running {
        fs::remove_file(&record).map_err(|_| IO)?;
    } else {
        if running {
            session.request(STOP, id)?;
        }
        target.undo(&plan).map_err(|_| IO)?;
    }
    save(&cache.join("result"), b"restored").map_err(|_| IO)
}

pub fn recover(session: Session, data: &Path, mut failed: impl FnMut(&str, &str)) {
    let dir = data.join("packages");
    if plain(&dir).is_err() {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let cache = entry.path();
        if plain(&cache).is_err()
            || !(cache.join("plan").exists() || cache.join("committed").exists())
        {
            continue;
        }
        let Some(id) = cache.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if let Err(e) = recover_one(session, data, id) {
            failed(id, e);
        }
    }
}
