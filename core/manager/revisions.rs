//! Offline transactions. No module is loaded here; only the Manager commits a switch.
use plughelm_protocol::{
    Revision,
    catalog::{self, Package},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
};

type Files = BTreeMap<String, String>;
#[derive(Serialize, Deserialize)]
struct Plan {
    target: String,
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
        files.insert(name, catalog::digest(&fs::read(path)?));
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
fn lease(root: &Path) -> io::Result<File> {
    let lock = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(root.join(".plughelm.lock"))?;
    lock.try_lock().map_err(io::Error::other)?;
    Ok(lock)
}
fn put(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut out = File::create_new(path)?;
    out.write_all(bytes)?;
    out.sync_all()
}
fn switch(root: &Path, job: Revision) -> io::Result<()> {
    let apps = catalog::scan(root).map_err(io::Error::other)?;
    let caller = apps
        .iter()
        .find(|p| {
            p.ticket() == job.caller && p.entry.is_some() && p.grant.access.contains("revise")
        })
        .ok_or(io::Error::other("revoked"))?;
    let c = job.change;
    let id = &c.id;
    let target = catalog::revision_target(root, caller, &c).map_err(io::Error::other)?;
    let replace = matches!(c.operation.as_str(), "replace" | "install");
    let cache = folder(&folder(root, ".revisions")?, id)?;
    let installer = cache.join("installer");
    let first = c.operation == "install"
        && !caller.grant.targets.contains_key(id)
        && !installer.try_exists()?;
    require(c.operation != "install" || c.current.is_empty())?;
    // A failed first download must not reserve an ID or leave an empty plugin directory.
    let active = if first {
        plain(&root.join("plugins"))?;
        root.join("plugins").join(&target).join("app")
    } else {
        location(root, &target, c.current.is_empty() && replace)?
    };
    let old = inventory(&active)?;
    let existing = apps.iter().find(|p| &p.id == id);
    if old.is_empty() {
        require(c.current.is_empty() && existing.is_none())?;
    } else {
        let item = catalog::revision(root, &active, id).map_err(io::Error::other)?;
        require(
            item.version == c.current
                && existing.is_some_and(|p| matches!(p.status, "authorized" | "disabled")),
        )?;
        if item.grant.access.contains("exit") && c.operation == "remove" {
            require(
                apps.iter()
                    .any(|p| p.id != *id && p.entry.is_some() && p.grant.access.contains("exit")),
            )?;
        }
    }
    for marker in ["plan", "trial", "testing", "old"] {
        require(!cache.join(marker).try_exists()?)?;
    }
    let incoming = cache.join("incoming");
    safe_remove(&incoming)?;
    let next = match c.operation.as_str() {
        "install" | "replace" => {
            let home = caller
                .entry
                .as_ref()
                .unwrap()
                .parent()
                .unwrap()
                .parent()
                .unwrap();
            let data = home.join("data");
            plain(&data)?;
            let out = data.join("outbox");
            plain(&out)?;
            out.join(id)
        }
        "rollback" => cache.join("previous"),
        "remove" if !old.is_empty() => PathBuf::new(),
        _ => return Err(io::Error::other("bad_operation")),
    };
    let mut plan = Plan {
        target,
        old,
        next: Files::new(),
    };
    let mut trial = false;
    if c.operation != "remove" {
        plan.next = inventory(&next)?;
        require(!plan.next.is_empty() && (!replace || plan.next == c.files))?;
        fs::create_dir(&incoming)?;
        for file in plan.next.keys() {
            put(&incoming.join(file), &fs::read(next.join(file))?)?;
        }
        require(inventory(&incoming)? == plan.next)?;
        let candidate = catalog::revision(root, &incoming, id).map_err(io::Error::other)?;
        if existing.is_some_and(|p| p.grant.access.contains("exit"))
            && !candidate.grant.access.contains("exit")
        {
            require(
                apps.iter()
                    .any(|p| p.id != *id && p.entry.is_some() && p.grant.access.contains("exit")),
            )?;
        }
        trial = candidate.entry.is_some();
        if replace {
            require(candidate.version != c.current)?;
        }
    }
    let record = cache.join("plan");
    let tmp = cache.join("plan.tmp");
    if tmp.try_exists()? {
        fs::remove_file(&tmp)?;
    }
    put(&tmp, &serde_json::to_vec(&plan)?)?;
    if first {
        let leaf = active.parent().unwrap();
        fs::create_dir(leaf)?;
        if let Err(e) = put(&installer, caller.id.as_bytes()) {
            let _ = fs::remove_dir(leaf);
            return Err(e);
        }
    }
    fs::rename(tmp, &record)?;
    if !plan.old.is_empty() {
        require(inventory(&active)? == plan.old)?;
        fs::rename(&active, cache.join("old"))?;
    }
    if !plan.next.is_empty() {
        fs::rename(incoming, &active)?;
        // Verify the final path before reporting success, including disabled installs.
        if !inventory(&active).is_ok_and(|files| files == plan.next) {
            fs::rename(&active, cache.join("rejected-install"))?;
            if !plan.old.is_empty() {
                fs::rename(cache.join("old"), &active)?;
            }
            fs::remove_file(&record)?;
            return Err(io::Error::other("installed_digest_mismatch"));
        }
    }
    if trial {
        fs::rename(record, cache.join("trial"))
    } else {
        accept(&cache, &record)
    }
}
fn accept(cache: &Path, marker: &Path) -> io::Result<()> {
    let committed = cache.join("committed");
    if marker != committed {
        fs::rename(marker, &committed)?;
    }
    let old = cache.join("old");
    if old.exists() {
        safe_remove(&cache.join("previous"))?;
        fs::rename(old, cache.join("previous"))?;
    }
    fs::remove_file(committed)
}
fn undo(root: &Path, cache: &Path, marker: &Path, plan: &Plan) -> io::Result<()> {
    let app = location(root, &plan.target, false)?;
    let old = cache.join("old");
    let current = inventory(&app)?;
    if current != plan.old {
        require(inventory(&old)? == plan.old && (current.is_empty() || current == plan.next))?;
        if !current.is_empty() {
            safe_remove(&cache.join("rejected"))?;
            fs::rename(&app, cache.join("rejected"))?;
        }
        if !plan.old.is_empty() {
            fs::rename(old, app)?;
        }
    }
    fs::remove_file(marker)
}

fn outcome(cache: &Path, value: &str) {
    let pending = cache.join("result.tmp");
    let _ = fs::remove_file(&pending);
    if put(&pending, value.as_bytes()).is_ok() {
        let _ = fs::rename(pending, cache.join("result"));
    }
}
pub fn commit(body: &str) -> io::Result<()> {
    let jobs: Vec<Revision> = serde_json::from_str(body)?;
    let root = catalog::root()?;
    let _lease = lease(&root)?;
    let mut ok = true;
    for job in jobs {
        let id = job.change.id.clone();
        if !catalog::key(&id) || !id.contains('.') {
            ok = false;
            continue;
        }
        let cache = folder(&folder(&root, ".revisions")?, &id)?;
        let installing = job.change.operation == "install";
        if switch(&root, job).is_err() {
            outcome(&cache, "rejected");
            ok = false;
        } else if cache.join("trial").exists() {
            outcome(&cache, "trial");
        } else {
            outcome(&cache, if installing { "installed" } else { "applied" });
        }
    }
    require(ok)
}
pub struct Trial {
    cache: PathBuf,
    id: String,
    blocked: bool,
}
pub fn prepare(root: &Path) -> io::Result<Vec<Trial>> {
    let dir = root.join(".revisions");
    if !dir.try_exists()? {
        return Ok(vec![]);
    }
    plain(&dir)?;
    let _lease = lease(root)?;
    let mut trials = vec![];
    for entry in fs::read_dir(&dir)? {
        let cache = entry?.path();
        if plain(&cache).is_err() {
            continue;
        }
        let id = cache.file_name().unwrap().to_string_lossy().to_string();
        if !catalog::key(&id) || !id.contains('.') {
            continue;
        }
        if recover(root, &cache).is_err() {
            outcome(&cache, "failed");
            trials.push(Trial {
                cache,
                id,
                blocked: true,
            });
        } else if cache.join("testing").is_file() {
            trials.push(Trial {
                cache,
                id,
                blocked: false,
            });
        }
    }
    Ok(trials)
}
pub fn confirm(apps: &[Package], trials: Vec<Trial>) {
    for trial in trials.into_iter().filter(|t| !t.blocked) {
        let marker = trial.cache.join("testing");
        if apps.iter().any(|a| a.id == trial.id && a.status == "ready") {
            if accept(&trial.cache, &marker).is_ok() {
                outcome(&trial.cache, "ready");
            }
        } else {
            outcome(&trial.cache, "failed");
        }
        // Missing START acknowledgement: leave the marker; undo under the next lease.
    }
}

fn recover(root: &Path, cache: &Path) -> io::Result<()> {
    if cache.join("committed").exists() {
        accept(cache, &cache.join("committed"))?;
    }
    for name in ["plan", "testing", "trial"] {
        let marker = cache.join(name);
        if !marker.is_file() {
            continue;
        }
        let plan: Plan = serde_json::from_slice(&fs::read(&marker)?)?;
        if name == "trial"
            && location(root, &plan.target, false)
                .and_then(|dir| inventory(&dir))
                .is_ok_and(|f| f == plan.next)
        {
            fs::rename(marker, cache.join("testing"))?;
        } else {
            undo(root, cache, &marker, &plan)?;
            outcome(cache, "restored");
        }
        break;
    }

    Ok(())
}
pub fn isolate(apps: &mut [Package], trials: &[Trial]) {
    for app in apps {
        if trials.iter().any(|t| t.blocked && t.id == app.id) {
            app.inactive("failed");
        }
    }
}
