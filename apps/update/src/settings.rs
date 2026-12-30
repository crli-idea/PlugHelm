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
pub fn valid_id(id: &str) -> bool {
    id.len() <= 96
        && simple(id)
        && !id.contains("..")
        && id.to_lowercase() == id
        && id.contains('.')
}

/// Accept repository links only. Never forward user input as a URL or a release path.
pub fn address(input: &str) -> Result<String> {
    let input = input.trim();
    let repo = input
        .strip_prefix("https://github.com/")
        .or_else(|| input.strip_prefix("git@github.com:"))
        .or_else(|| input.strip_prefix("github:"));
    if let Some(repo) = repo {
        let repo = repo.strip_suffix('/').unwrap_or(repo);
        let repo = repo.strip_suffix(".git").unwrap_or(repo);
        if let Some((owner, name)) = repo.split_once('/')
            && simple(owner)
            && !owner.contains('.')
            && simple(name)
        {
            return Ok(format!("github:{repo}"));
        }
    } else if Path::new(input).is_absolute() && !input.starts_with(['\\', '/']) {
        return Ok(input.to_owned());
    }
    Err("请粘贴 GitHub 仓库主页链接或填写本地绝对路径。")
}

impl Source {
    pub fn validate(&self, id: &str) -> Result<()> {
        if !valid_id(id) {
            return Err("请输入有效的应用 ID。");
        }
        if self.interval_hours > 720 || (self.automatic && self.interval_hours == 0) {
            return Err("检查周期为 0–720 小时；自动更新至少需要 1 小时。");
        }
        if self.source.is_empty() && self.public_key.is_empty() {
            return Ok(());
        }
        address(&self.source)?;
        if !self.public_key.is_empty() {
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
                if !next.public_key.is_empty()
                    || self
                        .sources
                        .get(id)
                        .is_some_and(|s| !s.public_key.is_empty())
                {
                    entry.set("public_key", next.public_key.as_str());
                }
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

#[cfg(test)]
mod tests {
    use super::address;
    #[test]
    fn repository_links_are_not_arbitrary_download_urls() {
        for url in [
            "https://github.com/org/my.app/",
            "git@github.com:org/my.app.git",
            "https://github.com/org/my.app.git",
            "github:org/my.app",
        ] {
            assert_eq!(address(url).unwrap(), "github:org/my.app");
        }
        for url in [
            "http://github.com/org/app",
            "https://github.com.other/org/app",
            "https://github.com/org/app?x=1",
            "https://github.com/org/app/releases",
            "github:../app",
            "https://github.com/org/%2f",
        ] {
            assert!(address(url).is_err());
        }
    }
}
