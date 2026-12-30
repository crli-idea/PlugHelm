use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Component, Path, PathBuf},
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    id: String,
    name: String,
    version: String,
    platform: String,
    mode: String,
    abi: u32,
    entry: String,
    #[serde(default)]
    metadata: BTreeMap<String, String>,
    #[serde(default)]
    access: BTreeSet<String>,
    #[serde(default)]
    uses: BTreeSet<String>,
    #[serde(default)]
    provides: BTreeMap<String, String>,
    #[serde(default)]
    queries: BTreeSet<String>,
    actions: BTreeMap<String, String>,
}

#[derive(Serialize, Deserialize, Default, Clone, PartialEq)]
pub struct Grant {
    #[serde(default)]
    pub access: BTreeSet<String>,
    #[serde(default)]
    pub calls: BTreeSet<String>,
    #[serde(default)]
    pub bindings: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub targets: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub revisions: BTreeSet<String>,
    manifest: String,
    module: String,
}

#[derive(Deserialize, Default)]
struct Platform {
    enabled: BTreeMap<String, Grant>,
}

#[derive(Serialize, Clone, Default)]
pub struct Package {
    pub id: String,
    pub name: String,
    pub version: String,
    pub groups: Vec<(String, String)>,
    pub provides: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: BTreeMap<String, String>,
    #[serde(skip)]
    pub queries: BTreeSet<String>,
    #[serde(skip)]
    pub grant: Grant,
    #[serde(skip)]
    pub context: bool,
    pub status: &'static str,
    pub actions: BTreeMap<String, String>,
    #[serde(skip)]
    pub entry: Option<PathBuf>,
    #[serde(skip)]
    stamp: Option<(u64, std::time::SystemTime)>,
}

pub fn root() -> std::io::Result<PathBuf> {
    let mut dir = env::current_exe()?;
    dir.pop();
    dir.canonicalize()
}

pub fn key(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 96
        && s.split('.').all(|part| !part.is_empty())
        && s.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"-_.".contains(&c))
}

fn file(dir: &Path, name: &str) -> Option<PathBuf> {
    let path = Path::new(name);
    if !matches!(path.components().next(), Some(Component::Normal(_)))
        || path.components().count() != 1
    {
        return None;
    }
    let full = dir.join(path);
    full.symlink_metadata().ok()?.is_file().then_some(())?;
    let real = full.canonicalize().ok()?;
    (real.parent()? == dir).then_some(real)
}

pub fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

impl Package {
    pub fn ticket(&self) -> String {
        format!(
            "{}/{}",
            self.id,
            digest(&serde_json::to_vec(&self.grant).expect("grant is serializable"))
        )
    }

    pub fn inactive(&mut self, status: &'static str) {
        self.status = status;
        self.entry = None;
        self.actions.clear();
        self.metadata.clear();
        self.provides.clear();
        self.queries.clear();
    }

    fn verified(&self) -> bool {
        self.entry.as_ref().is_some_and(|path| {
            fs::read(path).is_ok_and(|bytes| digest(&bytes) == self.grant.module)
        })
    }

    // Discovery is shared across STARTs. Recheck only this package immediately before loading.
    pub fn verify_for_load(&self, root: &Path) -> Result<(), &'static str> {
        let dir = self
            .entry
            .as_deref()
            .and_then(Path::parent)
            .ok_or("not_authorized")?;
        let mut current = Self::default();
        current
            .inspect(dir, &policy(root)?)
            .ok_or("not_authorized")?;
        if current.entry == self.entry && current.ticket() == self.ticket() && current.verified() {
            Ok(())
        } else {
            Err("not_authorized")
        }
    }

    fn inspect(&mut self, dir: &Path, policy: &Platform) -> Option<()> {
        let bytes = fs::read(file(dir, "plugin.yml")?).ok()?;
        if bytes.len() > 65536 {
            return None;
        }
        let m: Manifest = serde_yaml_ng::from_slice(&bytes).ok()?;
        if !m.id.contains('.')
            || !key(&m.id)
            || m.abi != 1
            || m.mode != "resident"
            || m.name.trim().is_empty()
            || m.version.is_empty()
            || m.access
                .iter()
                .any(|op| !matches!(op.as_str(), "list" | "probe" | "call" | "exit" | "revise"))
            || m.uses
                .iter()
                .chain(m.provides.keys())
                .chain(&m.queries)
                .any(|k| !key(k) || !k.contains('.'))
            || m.provides
                .values()
                .any(|value| !m.actions.contains_key(value))
            || m.queries.iter().any(|name| m.provides.contains_key(name))
            || m.metadata.len() > 16
            || m.metadata.iter().any(|(k, v)| {
                !key(k)
                    || !k.contains('.')
                    || v.trim().is_empty()
                    || v.len() > 512
                    || v.chars().any(char::is_control)
            })
            || m.actions.len() > 32
            || m.actions.iter().any(|(k, v)| {
                !key(k) || v.trim().is_empty() || v.len() > 128 || v.chars().any(char::is_control)
            })
        {
            return None;
        }
        self.version = m.version;
        self.id = m.id;
        self.name = m.name;
        if m.platform != env::consts::OS {
            self.status = "unsupported";
            return None;
        }
        self.status = "missing";
        let entry = file(dir, &m.entry)?;
        if entry.extension()? != env::consts::DLL_EXTENSION {
            return None;
        }
        self.status = "disabled";
        let grant = policy.enabled.get(&self.id)?;
        self.status = "untrusted";
        let hash = digest(&bytes);
        let mut grant = grant.clone();
        if grant.manifest != hash || !grant.revisions.is_empty() {
            if grant.revisions.is_empty() {
                return None;
            }
            let module = digest(&fs::read(&entry).ok()?);
            if (grant.manifest != hash || grant.module != module)
                && !grant.revisions.contains(&format!("{hash}/{module}"))
            {
                return None;
            }
            grant.manifest = hash;
            grant.module = module;
        }
        self.context = !m.access.is_empty();
        self.grant = grant;
        self.grant.access.retain(|op| m.access.contains(op));
        self.grant.bindings.retain(|cap, _| m.uses.contains(cap));
        self.queries = m.queries;
        self.provides = m.provides;
        self.metadata = m.metadata;
        self.actions = m.actions;
        let meta = entry.metadata().ok()?;
        self.stamp = meta.modified().ok().map(|time| (meta.len(), time));
        self.entry = Some(entry);
        self.status = "authorized";
        Some(())
    }
}

// Only a marked group is traversed. Never walk application data or resources.
fn discover(
    parent: &Path,
    policy: &Platform,
    groups: &mut Vec<(String, String)>,
    out: &mut Vec<Package>,
) -> std::io::Result<()> {
    for item in fs::read_dir(parent)? {
        let item = item?;
        let path = item.path();
        if !item.file_type()?.is_dir() || path.canonicalize().as_ref().ok() != Some(&path) {
            continue;
        }
        let marker = file(&path, "group.yml");
        let group = marker.is_some();
        let app = path.join("app");
        if let Some(marker) = marker
            && !app.exists()
            && groups.len() < 16
        {
            let key = item.file_name().to_string_lossy().into_owned();
            let label = fs::metadata(&marker)
                .ok()
                .filter(|m| m.len() <= 65536)
                .and_then(|_| fs::read(marker).ok())
                .and_then(|buf| serde_yaml_ng::from_slice::<serde_yaml_ng::Value>(&buf).ok())
                .and_then(|doc| doc["name"].as_str().map(str::to_owned))
                .filter(|s| !s.trim().is_empty() && !s.chars().any(char::is_control))
                .unwrap_or_else(|| key.clone());
            groups.push((key, label));
            discover(&path, policy, groups, out)?;
            groups.pop();
            continue;
        }
        // An uninstalled package may still have a private configuration and data.
        if !group && !app.exists() {
            continue;
        }
        let mut package = Package {
            id: format!("?{}", item.file_name().to_string_lossy()),
            name: item.file_name().to_string_lossy().into_owned(),
            status: "invalid",
            groups: groups.clone(),
            ..Default::default()
        };
        if !group && app.canonicalize().as_ref().ok() == Some(&app) {
            package.inspect(&app, policy);
        }
        out.push(package);
    }
    Ok(())
}

fn policy(root: &Path) -> Result<Platform, &'static str> {
    match fs::read(root.join("config.yml")) {
        Ok(bytes) => serde_yaml_ng::from_slice(&bytes).map_err(|_| "invalid_policy"),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Platform::default()),
        Err(_) => Err("catalog_io"),
    }
}

pub fn discover_packages(root: &Path) -> Result<Vec<Package>, &'static str> {
    let root = root.canonicalize().map_err(|_| "catalog_io")?;
    let plugins = root.join("plugins");
    if !plugins.try_exists().map_err(|_| "catalog_io")? {
        return Ok(vec![]);
    }
    if plugins.canonicalize().ok().as_ref() != Some(&plugins) {
        return Err("catalog_io");
    }
    let policy = policy(&root)?;
    let mut result = vec![];
    discover(&plugins, &policy, &mut vec![], &mut result).map_err(|_| "catalog_io")?;
    result.sort_by(|a, b| a.id.cmp(&b.id));
    for same in result.chunk_by_mut(|a, b| a.id == b.id) {
        if same.len() > 1 {
            for app in same {
                app.inactive("duplicate");
            }
        }
    }
    Ok(result)
}

pub fn scan(root: &Path) -> Result<Vec<Package>, &'static str> {
    let mut apps = discover_packages(root)?;
    for app in &mut apps {
        if app.entry.is_some() && !app.verified() {
            app.inactive("untrusted");
        }
    }
    Ok(apps)
}

// Disk conflicts take priority. Reuse only the verified live declaration, never
// a new file's actions. Metadata is a display optimization, not a load check.
pub fn listing(root: &Path, started: &[Package]) -> Result<Vec<Package>, &'static str> {
    let mut current = discover_packages(root)?;
    for app in current.iter_mut().filter(|p| p.entry.is_some()) {
        let live = started
            .iter()
            .find(|p| p.id == app.id && p.grant == app.grant);
        if let Some(old) = live
            && old.status == "failed"
        {
            app.inactive("failed");
            continue;
        }
        let ready = live.filter(|p| p.status == "ready" && p.entry == app.entry);
        let unchanged = ready.is_some_and(|p| p.stamp.is_some() && p.stamp == app.stamp);
        if !unchanged && !app.verified() {
            app.inactive("untrusted");
        } else if ready.is_some() {
            app.status = "ready";
        } else {
            app.inactive("restart");
        }
    }
    Ok(current)
}

pub fn encode(apps: &[Package]) -> crate::Reply {
    let json = serde_json::to_string(apps).map_err(|_| "catalog_io")?;
    if json.len() > 65536 {
        return Err("catalog_too_large");
    }
    Ok(json)
}

// Inspect an offline candidate with exactly the same manifest and policy checks as START.
pub fn revision(root: &Path, dir: &Path, id: &str) -> Result<Package, &'static str> {
    let mut item = Package::default();
    item.inspect(dir, &policy(root)?);
    if item.id == id
        && (item.status == "disabled" || item.status == "authorized" && item.verified())
    {
        Ok(item)
    } else {
        Err("not_authorized")
    }
}

/// Resolve at request time and again under the Manager's offline lease. An
/// unregistered package may only occupy its own new, disabled leaf.
pub fn revision_target(
    root: &Path,
    caller: &Package,
    change: &crate::Change,
) -> Result<String, &'static str> {
    let id = &change.id;
    let denied = "not_authorized";
    if !key(id) || !id.contains('.') || id == &caller.id || !caller.grant.access.contains("revise")
    {
        return Err(denied);
    }
    if let Some(path) = caller.grant.targets.get(id) {
        return Ok(path.clone());
    }
    let rules = policy(root)?;
    let leaf = format!("installed-{id}");
    if rules.enabled.contains_key(id)
        || rules.enabled.values().any(|g| {
            g.targets.iter().any(|(k, v)| {
                k == id
                    || v.split('/')
                        .next()
                        .is_some_and(|d| d.eq_ignore_ascii_case(&leaf))
            })
        })
    {
        return Err(denied);
    }
    let owner = root.join(".revisions").join(id).join("installer");
    if owner.try_exists().map_err(|_| denied)? {
        if owner.canonicalize().ok().as_ref() != Some(&owner)
            || fs::read_to_string(&owner).ok().as_ref() != Some(&caller.id)
        {
            return Err(denied);
        }
    } else if change.operation != "install"
        || !change.current.is_empty()
        || root
            .join("plugins")
            .join(&leaf)
            .try_exists()
            .map_err(|_| denied)?
        || discover_packages(root)?.iter().any(|p| p.id == *id)
    {
        return Err(denied);
    }
    Ok(leaf)
}
