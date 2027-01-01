use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

#[derive(Clone, Default, Deserialize, Serialize, Debug, PartialEq)]
#[serde(default)]
pub struct Node {
    #[serde(skip_serializing_if = "String::is_empty")]
    pub id: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub version: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub path: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub children: Vec<Node>,
    #[serde(flatten)]
    pub fields: BTreeMap<String, Value>,
}

/// 只允许能在两个平台上直接使用的单段名称，排除保留设备名。
pub fn component(s: &str) -> bool {
    let stem = s.split('.').next().unwrap_or_default().to_ascii_uppercase();
    !s.is_empty()
        && !s.ends_with(['.', ' '])
        && !s.contains(['/', '\\', ':', '*', '?', '"', '<', '>', '|'])
        && !s.chars().any(char::is_control)
        && !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        && !((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit())
}

impl Node {
    /// 读取可选声明，未填写时不提供默认业务值。
    pub fn text(&self, key: &str) -> &str {
        self.fields
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
    }
    /// 默认使用本级 ID，目录重命名不会改变节点身份。
    pub fn folder(&self) -> &str {
        if self.path.is_empty() {
            &self.id
        } else {
            &self.path
        }
    }
    /// 从父标识和单段局部标识构造路由键。
    pub fn key(&self, parent: &str) -> String {
        if parent.is_empty() {
            self.id.clone()
        } else {
            format!("{parent}.{}", self.id)
        }
    }
    /// 按祖先标识定位节点，不使用显示名进行匹配。
    pub fn find(&self, key: &str) -> Option<&Self> {
        key.split('.')
            .try_fold(self, |node, id| node.children.iter().find(|c| c.id == id))
    }
    /// 为每个成员保留同级冲突信息，发现阶段可隔离坏分支，提交阶段拒绝整份冲突清单。
    pub fn conflicts(&self) -> BTreeSet<&str> {
        let mut ids = BTreeSet::new();
        let mut paths = BTreeMap::new();
        let mut bad = BTreeSet::new();
        for c in &self.children {
            if !ids.insert(c.id.as_str()) {
                bad.insert(c.id.as_str());
            }
            if let Some(id) = paths.insert(c.folder().to_lowercase(), c.id.as_str()) {
                bad.insert(id);
                bad.insert(c.id.as_str());
            }
        }
        bad
    }
    /// 校验本级身份、实际目录和可选入口；不得把源文件引用直接当成已安装节点。
    pub fn valid(&self) -> bool {
        !self.id.is_empty()
            && self.id.len() <= 96
            && self
                .id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_".contains(&b))
            && !self.name.trim().is_empty()
            && !self.name.chars().any(char::is_control)
            && component(self.folder())
            && !self.folder().eq_ignore_ascii_case("plugin.yml")
            && (!self.fields.contains_key("entry") || component(self.text("entry")))
            && !self.fields.contains_key("manifest")
    }
    /// Compare an executable node with an explicitly supplied platform, architecture and ABI.
    pub fn supports(&self, platform: &str, arch: &str, abi: u64) -> bool {
        !self.fields.contains_key("entry")
            || (self.text("platform") == platform
                && self.text("arch") == arch
                && self.fields.get("abi").and_then(Value::as_u64) == Some(abi))
    }
    /// 收集实际安装位置，拒绝重复、越界及过深的子树。
    pub fn paths(&self) -> Result<BTreeMap<String, PathBuf>, &'static str> {
        let mut out = BTreeMap::new();
        let mut stack = vec![(self, String::new(), PathBuf::new(), 0)];
        while let Some((p, id, dir, depth)) = stack.pop() {
            if !p.conflicts().is_empty() {
                return Err("duplicate");
            }
            for c in &p.children {
                if depth >= 16 || !c.valid() {
                    return Err("invalid_node");
                }
                let key = c.key(&id);
                let path = dir.join(c.folder());
                out.insert(key.clone(), path.clone());
                stack.push((c, key, path, depth + 1));
            }
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn executable_rejects_other_architecture() {
        let mut node = Node {
            id: "demo".into(),
            name: "Demo".into(),
            ..Default::default()
        };
        node.fields.insert("entry".into(), "demo.dll".into());
        node.fields
            .insert("platform".into(), std::env::consts::OS.into());
        node.fields.insert("arch".into(), "unsupported-arch".into());
        node.fields.insert("abi".into(), serde_json::json!(1));
        assert!(!node.supports(std::env::consts::OS, std::env::consts::ARCH, 1));
    }
}
