use crate::{
    Result,
    discovery::{Fields, Manifest, yaml},
};
use serde_json::{Value, json};
use std::{
    fs::{self, File},
    io::{ErrorKind, Write},
    path::Path,
};
use yaml_edit::{Document, Mapping};

pub fn lock(root: &Path) -> Result<File> {
    let file = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(root.join(".manager.lock"))
        .map_err(|_| "lock_open")?;
    file.try_lock().map_err(|_| "manager_busy")?;
    Ok(file)
}

fn read(root: &Path) -> Result<String> {
    match fs::read_to_string(root.join("config.yml")) {
        Ok(text) => Ok(text),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(String::new()),
        Err(_) => Err("config_read".into()),
    }
}

pub struct Config {
    raw: String,
    doc: Value,
}

impl Config {
    pub fn load(root: &Path) -> Result<Self> {
        let raw = read(root)?;
        let doc = if raw
            .lines()
            .all(|l| l.trim().is_empty() || l.trim_start().starts_with('#'))
        {
            json!({})
        } else {
            yaml(&raw)?
        };
        if !doc.is_object() || doc.get("plugins").is_some_and(|v| !v.is_object()) {
            return Err("invalid_config".into());
        }
        Ok(Self { raw, doc })
    }
    pub fn nodes(&self) -> impl Iterator<Item = (&String, &Value)> {
        self.doc["plugins"].as_object().into_iter().flatten()
    }
    pub fn node(&self, id: &str) -> Result<Value> {
        let v = self.doc["plugins"].get(id).cloned().unwrap_or_else(|| json!({}));
        if !v.is_object()
            || v.get("enabled").is_some_and(|e| !e.is_boolean())
            || v.get("revision").is_some_and(|e| !e.is_u64())
            || v.get("settings").is_some_and(|e| !e.is_object())
        {
            return Err("invalid_node".into());
        }
        Ok(v)
    }
}

// No await between reading the current node and replacing the file. A validation
// round trip never holds a disk transaction or permits overwriting a newer node.
pub fn save(root: &Path, id: &str, before: &Value, mut next: Value) -> Result<Value> {
    let mut cfg = Config::load(root)?;
    if cfg.node(id)? != *before {
        return Err("conflict".into());
    }
    next["revision"] = json!(revision(before).checked_add(1).ok_or("revision_overflow")?);
    cfg.doc["plugins"][id] = next.clone();
    let rendered = serde_yaml_ng::to_string(&cfg.doc).map_err(|_| "config_encode")?;
    let text = if cfg
        .raw
        .lines()
        .all(|l| l.trim().is_empty() || l.trim_start().starts_with('#'))
    {
        format!(
            "{}{}{}",
            cfg.raw,
            if cfg.raw.is_empty() || cfg.raw.ends_with('\n') {
                ""
            } else {
                "\n"
            },
            rendered
        )
    } else {
        let document = cfg.raw.parse::<Document>().map_err(|_| "unsupported_yaml")?;
        let existing = document.as_mapping().ok_or("unsupported_yaml")?;
        let wanted = mapping(&rendered)?;
        let previous = yaml(&cfg.raw)?;
        sync(&existing, &wanted, &previous, &cfg.doc)?;
        document.to_string()
    };
    if yaml(&text)? != cfg.doc {
        return Err("unsafe_edit".into());
    }
    replace(root, &cfg.raw, &text)?;
    Ok(next)
}

fn mapping(text: &str) -> Result<Mapping> {
    text.parse::<Document>()
        .ok()
        .and_then(|d| d.as_mapping())
        .ok_or("unsupported_yaml".into())
}

fn sync(dest: &Mapping, src: &Mapping, old: &Value, new: &Value) -> Result<()> {
    for (k, value) in new.as_object().ok_or("invalid_mapping")? {
        if old.get(k) == Some(value) {
            continue;
        }
        if let (Some(a), Some(b)) = (dest.get_mapping(k.as_str()), src.get_mapping(k.as_str())) {
            sync(&a, &b, &old[k], value)?;
        } else {
            dest.set(k.as_str(), src.get(k.as_str()).ok_or("config_encode")?);
        }
    }
    for key in old.as_object().into_iter().flatten().map(|(k, _)| k) {
        if new.get(key).is_none() {
            dest.remove(key.as_str());
        }
    }
    Ok(())
}

fn replace(root: &Path, previous: &str, body: &str) -> Result<()> {
    let tmp = root.join(format!(".config-{}.tmp", std::process::id()));
    let mut out = File::create_new(&tmp).map_err(|_| "config_create")?;
    let result = (|| {
        out.write_all(body.as_bytes())
            .and_then(|_| out.sync_all())
            .map_err(|_| "config_write")?;
        drop(out);
        if read(root)? != previous {
            return Err("conflict".into());
        }
        fs::rename(&tmp, root.join("config.yml")).map_err(|_| "config_replace".into())
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

pub fn revision(node: &Value) -> u64 {
    node["revision"].as_u64().unwrap_or(0)
}

pub fn merged(m: &Manifest, node: &Value, patch: &Fields) -> Value {
    let mut fields = m.defaults.clone();
    if let Some(values) = node["settings"].as_object() {
        fields.extend(values.clone());
    }
    fields.extend(patch.clone());
    Value::Object(fields)
}

pub fn params(m: &Manifest, node: &Value) -> Value {
    json!({"revision":revision(node),"settings":merged(m,node,&Fields::new())})
}
