use crate::{
    Result,
    source::{key, simple},
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs, io::Write, path::Path};

#[derive(Default, Clone, Serialize, Deserialize, Debug, PartialEq)]
#[serde(default)]
pub struct Source {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub source: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub public_key: String,
    pub interval_hours: u32,
    pub automatic: bool,
}
impl Source {
    pub fn validate(&self, id: &str) -> Result<()> {
        if id.len() > 96
            || !simple(id)
            || id.contains("..")
            || id.to_lowercase() != id
            || !id.contains('.')
        {
            return Err("请输入有效的应用 ID。");
        }
        if self.interval_hours > 720 || (self.automatic && self.interval_hours == 0) {
            return Err("检查周期为 0–720 小时；自动更新至少需要 1 小时。");
        }
        if self.source.is_empty() && self.public_key.is_empty() {
            return Ok(());
        }
        if let Some(repo) = self.source.strip_prefix("github:") {
            if !repo
                .split_once('/')
                .is_some_and(|(owner, name)| simple(owner) && simple(name))
            {
                return Err("仓库格式：github:所有者/仓库名");
            }
        } else if !Path::new(&self.source).is_absolute() || self.source.starts_with(['\\', '/']) {
            return Err("请填写本地绝对路径或 github:所有者/仓库名。");
        }
        if !self.public_key.is_empty() || !self.source.starts_with("github:") {
            key(&self.public_key)?;
        }
        Ok(())
    }
}
#[derive(Default, Deserialize, PartialEq)]
#[serde(default)]
struct Config {
    sources: BTreeMap<String, Source>,
}
#[derive(Default)]
pub struct Settings {
    text: String,
    pub sources: BTreeMap<String, Source>,
}
fn read(file: &Path) -> Result<String> {
    match file.symlink_metadata() {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Ok(m) if m.is_file() && m.len() <= 65536 => {
            fs::read_to_string(file).map_err(|_| "无法读取更新配置。")
        }
        _ => Err("更新配置不是普通文件或超过 64 KiB。"),
    }
}
impl Settings {
    pub fn load(home: &Path) -> Result<Self> {
        let text = read(&home.join("config.yml"))?;
        if text.trim().is_empty() {
            return Ok(Self {
                text,
                sources: BTreeMap::new(),
            });
        }
        let config: Config =
            serde_yaml_ng::from_str(&text).map_err(|_| "更新配置格式错误，请检查 config.yml。")?;
        for (id, item) in &config.sources {
            item.validate(id)?;
        }
        Ok(Self {
            text,
            sources: config.sources,
        })
    }
    pub fn save(&mut self, home: &Path, id: &str, next: Source) -> Result<()> {
        next.validate(id)?;
        let err = "无法无损修改配置，请检查 config.yml。";
        let mut expected = self.sources.clone();
        expected.insert(id.into(), next.clone());
        let text = if self.text.trim().is_empty() {
            serde_yaml_ng::to_string(&serde_json::json!({"sources":expected})).map_err(|_| err)?
        } else {
            let doc = self.text.parse::<yaml_edit::Document>().map_err(|_| err)?;
            let root = doc.as_mapping().ok_or(err)?;
            let items = root.get_mapping("sources").unwrap_or_default();
            let entry = items.get_mapping(id).unwrap_or_default();
            if self.sources.get(id).is_some_and(|s| !s.source.is_empty()) || !next.source.is_empty()
            {
                entry.set("source", next.source.as_str());
                entry.set("public_key", next.public_key.as_str());
            }
            entry.set("interval_hours", next.interval_hours as i64);
            entry.set("automatic", next.automatic);
            if items.get_mapping(id).is_none() {
                items.set(id, entry);
            }
            if root.get_mapping("sources").is_none() {
                root.set("sources", items);
            }
            doc.to_string()
        };
        if text.len() > 65536
            || serde_yaml_ng::from_str::<Config>(&text)
                .map_err(|_| err)?
                .sources
                != expected
        {
            return Err(err);
        }
        let file = home.join("config.yml");
        let tmp = home.join(format!("config.{}.pending", std::process::id()));
        let mut out = fs::File::create_new(&tmp).map_err(|_| "无法创建配置临时文件。")?;
        let result = (|| {
            out.write_all(text.as_bytes())
                .and_then(|_| out.sync_all())
                .map_err(|_| "无法写入配置。")?;
            drop(out);
            if read(&file)? != self.text {
                return Err("更新配置已被修改，请关闭重开。");
            }
            fs::rename(&tmp, &file).map_err(|_| "无法替换配置。")
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        }
        result?;
        self.text = text;
        self.sources = expected;
        Ok(())
    }
}
