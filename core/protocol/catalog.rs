use plughelm_tree::Node;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    env, fs,
    path::{Component, Path, PathBuf},
};

#[derive(Deserialize)]
struct Manifest {
    id: String,
    name: String,
    version: String,
    platform: String,
    arch: String,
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
    pub data: PathBuf,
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
        let packages = discover_packages(&root().map_err(|_| "catalog_io")?)?;
        let current = packages.iter().find(|p| p.id == self.id).ok_or("missing")?;
        if same_revision(self, current) {
            Ok(())
        } else {
            Err("missing")
        }
    }

    /// 解析清单并核对入口及声明，不执行模块代码。
    fn inspect(&mut self, node: &Node, dir: &Path) -> Option<()> {
        let m: Manifest = serde_json::from_value(serde_json::to_value(node).ok()?).ok()?;
        if !key(&m.id)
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

        self.name = m.name;
        if m.platform != env::consts::OS || m.arch != env::consts::ARCH {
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
        && left.data == right.data
        && left.entry == right.entry
        && left.stamp == right.stamp
        && left.provides == right.provides
        && left.queries == right.queries
        && left.context == right.context
        && left.metadata == right.metadata
        && left.actions == right.actions
}

/// 读取唯一的本地树；空目录可独立运行，损坏的清单不能被当成空树。
pub fn read_tree(root: &Path) -> Result<String, &'static str> {
    let dir = root.join("data");
    let file = dir.join("plugin.yml");
    if !file.try_exists().map_err(|_| "catalog_io")? {
        return Ok(String::new());
    }
    if dir.canonicalize().ok() != Some(dir)
        || file.canonicalize().ok().as_ref() != Some(&file)
        || file.metadata().map_err(|_| "catalog_io")?.len() > 4_194_304
    {
        return Err("catalog_io");
    }
    fs::read_to_string(file).map_err(|_| "catalog_io")
}

/// 仅沿清单列出的分支查找；数据目录与程序目录使用同一相对路径。
fn discover(
    root: &Path,
    parent: &Node,
    prefix: &str,
    groups: &mut Vec<(String, String)>,
    out: &mut Vec<Package>,
) {
    let conflicts = parent.conflicts();
    for node in &parent.children {
        let id = node.key(prefix);
        let mut pkg = Package {
            id: id.clone(),
            name: node.name.clone(),
            version: node.version.clone(),
            folder: node.folder().into(),
            groups: groups.clone(),
            status: "invalid",
            ..Default::default()
        };
        if conflicts.contains(node.id.as_str()) {
            pkg.status = "duplicate";
            out.push(pkg);
            continue;
        }
        if !node.valid() || groups.len() >= 16 {
            out.push(pkg);
            continue;
        }
        let rel = groups
            .iter()
            .map(|g| &g.0)
            .collect::<PathBuf>()
            .join(node.folder());
        let program = root.join("plugins").join(&rel);
        pkg.data = root.join("data").join(&rel);
        if !node.children.is_empty() {
            groups.push((node.folder().into(), node.name.clone()));
            discover(root, node, &id, groups, out);
            groups.pop();
            if !node.fields.contains_key("entry") {
                continue;
            }
        }
        if !program.exists() || program.canonicalize().ok().as_ref() == Some(&program) {
            pkg.inspect(node, &program);
        }
        out.push(pkg);
    }
}

/// 解析同一份快照，生成稳定的完整标识和可用状态。
pub fn parse(root: &Path, source: &str) -> Result<Vec<Package>, &'static str> {
    let tree: Node = serde_yaml_ng::from_str(source).map_err(|_| "catalog_io")?;
    if !tree.id.is_empty() || tree.fields.contains_key("entry") {
        return Err("catalog_io");
    }
    let mut result = vec![];
    discover(root, &tree, "", &mut vec![], &mut result);
    result.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(result)
}

/// 从平台本地树读取所选实例，未声明的文件不参与发现。
pub fn discover_packages(root: &Path) -> Result<Vec<Package>, &'static str> {
    let text = read_tree(root)?;
    if text.is_empty() {
        return Ok(vec![]);
    }
    parse(root, &text)
}

/// 合并磁盘清单与实时状态，列举操作本身不改变实例。
pub fn listing<'a>(
    current: &mut [Package],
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
