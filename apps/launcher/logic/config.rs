use serde_yaml_ng::{Mapping, Value};
use std::{
    fs, io,
    ops::RangeInclusive,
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

/// 读取配置原文，区分文件不存在和读取失败。
fn read(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// 解析 YAML 映射，将空文档视为空配置。
fn parse(text: &str) -> io::Result<Mapping> {
    serde_yaml_ng::from_str::<Option<Mapping>>(text)
        .map(Option::unwrap_or_default)
        .map_err(io::Error::other)
}

const DELAY_RANGE: RangeInclusive<i64> = 100..=5000;
const DPI_RANGE: RangeInclusive<i64> = 48..=960;

impl Config {
    /// 读取鼠标绑定、判定间隔和默认缩放，保留原文用于保存时比对。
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
        let number = |key: &'static str, range: RangeInclusive<i64>| {
            let Some(v) = doc.get(key) else { return Ok(0) };
            v.as_i64()
                .filter(|n| *n == 0 || range.contains(n))
                .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, key))
        };
        let delay = number(DELAY, DELAY_RANGE)? as u32;
        let dpi = number(DPI, DPI_RANGE)? as i32;
        Ok(Self {
            path,
            source,
            keys,
            delay,
            dpi,
        })
    }

    /// 重新加载成功后才替换内存中的配置。
    pub fn reload(&mut self) -> io::Result<()> {
        *self = Self::load(self.path.clone())?;
        Ok(())
    }

    /// 只改动受管字段并复核解析结果，避免破坏注释和其他设置。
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
        let updated = if doc.is_some() {
            yaml.to_string()
        } else {
            let mut updated = text.to_owned();
            if !text.is_empty() && !text.ends_with('\n') {
                updated.push('\n');
            }
            updated.push_str(&serde_yaml_ng::to_string(&expected).map_err(io::Error::other)?);
            updated
        };
        if parse(&updated)? != expected {
            return Err(io::Error::other("无法无损修改此 YAML，原文件已保留"));
        }
        Ok(updated)
    }

    /// 固定时沿用已保存的 DPI，首次固定取当前屏幕值；取消固定后跟随系统。
    pub fn apply(
        &mut self,
        keys: [String; 3],
        delay: u32,
        fixed: bool,
        screen: i32,
    ) -> io::Result<bool> {
        let dpi = match (fixed, self.dpi) {
            (false, _) => 0,
            (true, 0) => screen,
            (true, saved) => saved,
        };
        self.save(keys, delay, dpi)
    }

    /// 无改动时跳过写入；保存前校验输入和磁盘原文，返回是否实际写入。
    fn save(&mut self, keys: [String; 3], delay: u32, dpi: i32) -> io::Result<bool> {
        if self.keys == keys && self.delay == delay && self.dpi == dpi {
            return Ok(false);
        }
        if delay != 0 && !DELAY_RANGE.contains(&i64::from(delay)) {
            return Err(io::Error::other(
                "双击等待请输入 100–5000 毫秒，或填 0 跟随系统。",
            ));
        }
        if dpi != 0 && !DPI_RANGE.contains(&i64::from(dpi)) {
            return Err(io::Error::other("default_dpi: 0 / 48–960"));
        }
        let text = self.patch(&keys, delay, dpi)?;
        plughelm_storage::replace(&self.path, text.as_bytes(), || {
            if read(&self.path)? != self.source {
                return Err(io::Error::other(
                    "配置已被修改。请取消并重新打开设置，原文件未覆盖。",
                ));
            }
            Ok(())
        })?;
        self.source = Some(text);
        self.keys = keys;
        self.delay = delay;
        self.dpi = dpi;
        Ok(true)
    }
}

#[cfg(test)]
#[path = "../test/config.rs"]
mod tests;
