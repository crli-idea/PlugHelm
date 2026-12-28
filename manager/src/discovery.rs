use crate::Result;
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::{
    collections::BTreeMap,
    fs,
    path::{Component, Path, PathBuf},
};

pub type Fields = Map<String, Value>;
pub type Catalog = BTreeMap<String, Result<Manifest>>;

#[derive(Clone, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub protocol: u32,
    pub platforms: Vec<String>,
    pub mode: String,
    pub entry: PathBuf,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub commands: BTreeMap<String, u32>,
    #[serde(default)]
    pub uses: BTreeMap<String, u32>,
    #[serde(default)]
    pub defaults: Fields,
    #[serde(default)]
    pub validate: bool,
    #[serde(skip)]
    pub dir: PathBuf,
}

pub fn valid(name: &str) -> bool {
    name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"._-".contains(&b))
}

impl Manifest {
    pub fn executable(&self) -> Result<PathBuf> {
        if self.entry.components().any(|c| !matches!(c, Component::Normal(_))) {
            return Err("invalid_entry".into());
        }
        let path = self.dir.join(&self.entry).canonicalize().map_err(|_| "missing_entry")?;
        if !path.starts_with(&self.dir) || !path.is_file() {
            return Err("invalid_entry".into());
        }
        Ok(path)
    }
    fn check(self) -> Result<Self> {
        let parts: Vec<_> = self.version.split('.').collect();
        if !valid(&self.id)
            || self.name.trim().is_empty()
            || parts.len() != 3
            || parts
                .iter()
                .any(|s| s.is_empty() || !s.bytes().all(|b| b.is_ascii_digit()))
        {
            return Err("invalid_identity".into());
        }
        if self.protocol != 2 {
            return Err("incompatible".into());
        }
        if !self.platforms.iter().any(|p| p == std::env::consts::OS) {
            return Err("unsupported_platform".into());
        }
        if !matches!(self.mode.as_str(), "resident" | "once" | "demand") {
            return Err("unsupported_mode".into());
        }
        let reserved = ["hello", "validate", "start", "stop", "reload", "recover", "event"];
        if self
            .commands
            .iter()
            .chain(&self.uses)
            .any(|(k, v)| !valid(k) || reserved.contains(&k.as_str()) || *v == 0)
        {
            return Err("invalid_command".into());
        }
        self.executable()?;
        Ok(self)
    }
    pub fn info(&self) -> Value {
        json!({"name":self.name,"version":self.version,"mode":self.mode,"commands":self.commands,"uses":self.uses,"protocol":self.protocol})
    }
}

// Parse once to a YAML mapping first: duplicate keys must not disappear in a JSON map.
pub fn yaml(text: &str) -> Result<Value> {
    let doc: serde_yaml_ng::Value = serde_yaml_ng::from_str(text).map_err(|e| {
        e.location().map_or("invalid_yaml".into(), |p| {
            format!("invalid_yaml:{}:{}", p.line(), p.column())
        })
    })?;
    serde_json::to_value(doc).map_err(|_| "invalid_yaml".into())
}

fn inspect(dir: &Path) -> Result<(String, Result<Manifest>)> {
    let file = dir.join("plugin.yml");
    if file
        .symlink_metadata()
        .map_err(|_| "missing_manifest")?
        .file_type()
        .is_symlink()
    {
        return Err("invalid_manifest".into());
    }
    let raw = yaml(&fs::read_to_string(file).map_err(|_| "manifest_read")?)?;
    let id = raw["id"].as_str().filter(|s| valid(s)).ok_or("invalid_id")?.to_owned();
    let result = serde_json::from_value::<Manifest>(raw)
        .map_err(|_| "invalid_manifest".to_string())
        .and_then(|mut m| {
            m.dir = dir.canonicalize().map_err(|_| "invalid_directory")?;
            m.check()
        });
    Ok((id, result))
}

pub fn scan(root: &Path) -> Result<Catalog> {
    let mut all = Catalog::new();
    let entries = match fs::read_dir(root.join("plugins")) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(all),
        Err(_) => return Err("scan_failed".into()),
    };
    for item in entries {
        let item = item.map_err(|_| "scan_failed")?;
        if !item.file_type().map_err(|_| "scan_failed")?.is_dir() {
            continue;
        }
        let (id, record) = inspect(&item.path())
            .unwrap_or_else(|error| (format!("@{}", item.file_name().to_string_lossy()), Err(error)));
        all.entry(id)
            .and_modify(|slot| *slot = Err("duplicate_id".into()))
            .or_insert(record);
    }
    Ok(all)
}
