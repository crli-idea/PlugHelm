use serde::{Deserialize, Serialize};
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
    context: bool,
    #[serde(default)]
    provides: BTreeMap<String, String>,
    #[serde(default)]
    queries: BTreeSet<String>,
    actions: BTreeMap<String, String>,
}

#[derive(Serialize, Clone, Default)]
pub struct Package {
    pub id: String,
    pub name: String,
    pub version: String,
    pub folder: String,
    pub groups: Vec<(String, String)>,
    pub provides: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub metadata: BTreeMap<String, String>,
    #[serde(skip)]
    pub queries: BTreeSet<String>,
    #[serde(skip)]
    pub context: bool,
    pub status: &'static str,
    pub actions: BTreeMap<String, String>,
    #[serde(skip)]
    pub entry: Option<PathBuf>,
    #[serde(skip)]
    stamp: Option<(u64, std::time::SystemTime)>,
}

/// 以当前可执行文件所在目录作为规范化的安装根目录。
pub fn root() -> std::io::Result<PathBuf> {
    let mut dir = env::current_exe()?;
    dir.pop();
    dir.canonicalize()
}

/// 检查标识长度、字符集及点分段是否有效。
pub fn key(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 96
        && s.split('.').all(|part| !part.is_empty())
        && s.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"-_.".contains(&c))
}

/// 只接受包目录内的单层文件名，拒绝越界路径。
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

/// 读取目录内不超过 64 KiB 的小文件。
fn small_file(dir: &Path, name: &str) -> Option<Vec<u8>> {
    let path = file(dir, name)?;
    if path.metadata().ok()?.len() > 65536 {
        return None;
    }
    fs::read(path).ok()
}

impl Package {
    /// 标记包不可用，同时撤销入口和对外声明。
    fn inactive(&mut self, status: &'static str) {
        self.status = status;
        self.entry = None;
        self.actions.clear();
        self.metadata.clear();
        self.provides.clear();
        self.queries.clear();
    }

    /// 加载前重新检查磁盘上的包，拒绝发现后已变化的版本。
    pub fn verify_for_load(&self) -> Result<(), &'static str> {
        let dir = self
            .entry
            .as_deref()
            .and_then(Path::parent)
            .ok_or("missing")?;
        let mut current = Self::default();
        current.inspect(dir).ok_or("missing")?;
        if same_revision(self, &current) {
            Ok(())
        } else {
            Err("missing")
        }
    }

    /// 解析清单并核对入口及声明，不执行模块代码。
    fn inspect(&mut self, dir: &Path) -> Option<()> {
        let bytes = small_file(dir, "plugin.yml")?;
        let m: Manifest = serde_yaml_ng::from_slice(&bytes).ok()?;
        if !m.id.contains('.')
            || !key(&m.id)
            || m.abi != 1
            || m.mode != "resident"
            || m.name.trim().is_empty()
            || m.version.is_empty()
            || m.provides
                .keys()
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
        self.context = m.context;
        self.queries = m.queries;
        self.provides = m.provides;
        self.metadata = m.metadata;
        self.actions = m.actions;
        let meta = entry.metadata().ok()?;
        self.stamp = meta.modified().ok().map(|time| (meta.len(), time));
        self.entry = Some(entry);
        self.status = "available";
        Some(())
    }
}

/// 比较包声明和入口文件记录，判断磁盘与实例是否仍为同一修订。
fn same_revision(left: &Package, right: &Package) -> bool {
    left.id == right.id
        && left.name == right.name
        && left.version == right.version
        && left.entry == right.entry
        && left.stamp == right.stamp
        && left.provides == right.provides
        && left.queries == right.queries
        && left.context == right.context
        && left.metadata == right.metadata
        && left.actions == right.actions
}

/// 只递归进入带分组标记的目录，限制嵌套深度并记录分组路径。
fn discover(
    parent: &Path,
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
            discover(&path, groups, out)?;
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
            folder: item.file_name().to_string_lossy().into_owned(),
            groups: groups.clone(),
            ..Default::default()
        };
        if !group && app.canonicalize().as_ref().ok() == Some(&app) {
            package.inspect(&app);
        }
        out.push(package);
    }
    Ok(())
}

/// 枚举安装根目录中的包，并标出标识重复的项。
pub fn discover_packages(root: &Path) -> Result<Vec<Package>, &'static str> {
    let root = root.canonicalize().map_err(|_| "catalog_io")?;
    let plugins = root.join("plugins");
    if !plugins.try_exists().map_err(|_| "catalog_io")? {
        return Ok(vec![]);
    }
    if plugins.canonicalize().ok().as_ref() != Some(&plugins) {
        return Err("catalog_io");
    }
    let mut result = vec![];
    discover(&plugins, &mut vec![], &mut result).map_err(|_| "catalog_io")?;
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

/// 合并磁盘清单与实时状态，列举操作本身不改变实例。
pub fn listing<'a>(
    mut current: Vec<Package>,
    lookup: impl Fn(&str) -> Option<(&'a Package, &'static str)>,
) -> crate::Reply {
    for app in current.iter_mut().filter(|p| p.entry.is_some()) {
        let Some((live, status)) = lookup(&app.id) else {
            app.inactive("restart");
            continue;
        };
        if status == "cleanup_failed" {
            app.inactive(status);
        } else if !same_revision(live, app) {
            app.inactive("restart");
        } else if status == "ready" {
            app.status = status;
        } else {
            app.inactive(status);
        }
    }
    let json = serde_json::to_string(&current).map_err(|_| "catalog_io")?;
    if json.len() > 65536 {
        return Err("catalog_too_large");
    }
    Ok(json)
}
