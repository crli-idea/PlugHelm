use serde_yaml_ng::{Mapping, Value};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};
use yaml_edit::YamlFile;

pub const DEFAULTS: [&str; 3] = ["open", "same", "menu"];
const KEYS: [&str; 3] = ["left", "double", "right"];
const DPI: &str = "default_dpi";
const DELAY: &str = "double_click_ms";

pub struct Config {
    path: PathBuf,
    // Exact source bytes double as the draft revision, including hand-written comments.
    source: Option<String>,
    pub keys: [String; 3],
    pub delay: u32,
    pub dpi: i32,
}

fn read(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn parse(text: &str) -> io::Result<Mapping> {
    serde_yaml_ng::from_str::<Option<Mapping>>(text)
        .map(Option::unwrap_or_default)
        .map_err(io::Error::other)
}

fn valid_delay(ms: u64) -> bool {
    ms == 0 || (100..=5000).contains(&ms)
}

impl Config {
    pub fn load(path: PathBuf) -> io::Result<Self> {
        let source = read(&path)?;
        let doc = parse(source.as_deref().unwrap_or(""))?;
        let mut keys = DEFAULTS.map(String::from);
        for (i, key) in KEYS.iter().enumerate() {
            if let Some(v) = doc.get(*key) {
                let value = v
                    .as_str()
                    .filter(|s| {
                        matches!(*s, "open" | "menu" | "none")
                            || (i == 1 && *s == "same")
                            || s.split_once('/').is_some_and(|(id, action)| {
                                !id.is_empty() && !action.is_empty() && !action.contains('/')
                            })
                    })
                    .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, *key))?;
                keys[i] = value.into();
            }
        }
        let delay = match doc.get(DELAY) {
            None => 0,
            Some(v) => v
                .as_u64()
                .filter(|ms| valid_delay(*ms))
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, DELAY))?
                as u32,
        };
        let dpi = match doc.get(DPI) {
            None => 0,
            Some(v) => v
                .as_i64()
                .filter(|n| matches!(n, 0 | 48..=960))
                .ok_or_else(|| {
                    io::Error::new(io::ErrorKind::InvalidData, "default_dpi: 0 / 48–960")
                })? as i32,
        };
        Ok(Self {
            path,
            source,
            keys,
            delay,
            dpi,
        })
    }

    pub fn reload(&mut self) -> io::Result<()> {
        *self = Self::load(self.path.clone())?;
        Ok(())
    }

    fn patch(&self, keys: &[String; 3], delay: u32, dpi: i32) -> io::Result<String> {
        let text = self.source.as_deref().unwrap_or("");
        let mut expected = parse(text)?;
        let yaml: YamlFile = text.parse().map_err(io::Error::other)?;
        let doc = yaml.document();
        for (i, key) in KEYS.iter().enumerate() {
            if keys[i] != self.keys[i] || self.source.is_none() {
                expected.insert((*key).into(), keys[i].as_str().into());
                if let Some(d) = &doc {
                    d.set(*key, keys[i].as_str());
                }
            }
        }
        for (key, old, value) in [
            (DELAY, self.delay as i64, delay as i64),
            (DPI, self.dpi as i64, dpi as i64),
        ] {
            if old != value {
                expected.insert(key.into(), Value::from(value));
                if let Some(d) = &doc {
                    d.set(key, value);
                }
            }
        }
        let updated = if doc.is_none() {
            let sep = if text.is_empty() || text.ends_with('\n') {
                ""
            } else {
                "\n"
            };
            format!(
                "{text}{sep}{}",
                serde_yaml_ng::to_string(&expected).map_err(io::Error::other)?
            )
        } else {
            yaml.to_string()
        };
        if parse(&updated)? != expected {
            return Err(io::Error::other("无法无损修改此 YAML，原文件已保留"));
        }
        Ok(updated)
    }

    pub fn save(&mut self, keys: [String; 3], delay: u32, dpi: i32) -> io::Result<()> {
        if !valid_delay(delay.into()) {
            return Err(io::Error::other(
                "双击等待请输入 100–5000 毫秒，或填 0 跟随系统。",
            ));
        }
        if !matches!(dpi, 0 | 48..=960) {
            return Err(io::Error::other("default_dpi: 0 / 48–960"));
        }
        let text = self.patch(&keys, delay, dpi)?;
        let temp = self
            .path
            .with_extension(format!("{}.pending", std::process::id()));
        let mut out = fs::File::create_new(&temp)?;
        let result = (|| {
            out.write_all(text.as_bytes())?;
            out.sync_all()?;
            drop(out);
            if read(&self.path)? != self.source {
                return Err(io::Error::other(
                    "配置已被修改。请取消并重新打开设置，原文件未覆盖。",
                ));
            }
            fs::rename(&temp, &self.path)
        })();
        if let Err(e) = result {
            let _ = fs::remove_file(temp);
            return Err(e);
        }
        self.source = Some(text);
        self.keys = keys;
        self.delay = delay;
        self.dpi = dpi;
        Ok(())
    }
}

#[cfg(test)]
#[path = "../test/config.rs"]
mod tests;
