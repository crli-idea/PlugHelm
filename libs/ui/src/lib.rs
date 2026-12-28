//! Data only by default. No platform handle or command execution crosses the model.
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[cfg(all(feature = "native", windows))]
pub mod windows;

#[derive(Default, Deserialize, Serialize, Debug, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct View {
    pub menu: Menu,
    pub settings: Form,
}

#[derive(Default, Deserialize, Serialize, Debug, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Menu {
    pub visible: Option<bool>,
    pub layout: Option<String>,
    pub icon: Option<String>,
    pub default: Option<String>,
    pub items: Vec<Item>,
}
#[derive(Deserialize, Serialize, Debug, Clone)]
#[serde(untagged, deny_unknown_fields)]
pub enum Item {
    Command { command: String, label: String },
    Action { action: String, label: String },
    Group { group: String },
    Plugin { plugin: String },
    Separator { separator: bool },
}
#[derive(Default, Deserialize, Serialize, Debug, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct Form {
    pub title: String,
    pub fields: Vec<Field>,
}
#[derive(Deserialize, Serialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub key: String,
    pub label: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub min: Option<i64>,
    pub max: Option<i64>,
    pub unit: Option<String>,
    #[serde(default)]
    pub choices: Vec<String>,
}
impl Field {
    pub fn parse(&self, text: &str) -> Result<Value, String> {
        let bad = || format!("{}: 无效的值", self.label);
        match self.kind.as_str() {
            "number" => text
                .parse::<i64>()
                .ok()
                .filter(|n| self.min.is_none_or(|a| *n >= a) && self.max.is_none_or(|b| *n <= b))
                .map(Value::from)
                .ok_or_else(bad),
            "bool" => text.parse::<bool>().map(Value::from).map_err(|_| bad()),
            "select" if !self.choices.iter().any(|s| s == text) => Err(bad()),
            "json" => serde_json::from_str(text).map_err(|_| bad()),
            "text" | "file" | "directory" | "select" => Ok(json!(text)),
            _ => Err(bad()),
        }
    }
}
impl View {
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.len() > 65536 {
            return Err("ui_too_large".into());
        }
        let view: Self = serde_yaml_ng::from_str(text).map_err(|e| e.to_string())?;
        let mut keys = std::collections::BTreeSet::new();
        if view.menu.layout.as_deref().is_some_and(|v| v != "submenu")
            || view.menu.items.len() > 256
            || view.settings.fields.len() > 64
        {
            return Err("invalid_layout".into());
        }
        for f in &view.settings.fields {
            if f.key.is_empty()
                || !keys.insert(&f.key)
                || !matches!(
                    f.kind.as_str(),
                    "text" | "file" | "directory" | "number" | "bool" | "select" | "json"
                )
                || f.min.zip(f.max).is_some_and(|(a, b)| a > b)
            {
                return Err("invalid_field".into());
            }
        }
        Ok(view)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalid_declarations() {
        for bad in [
            "menu: {items: [{shell: run}]}",
            "menu: {items: [{command: c, label: x, shell: run}]}",
            "settings: {fields: [{key: a, type: number, label: a, min: 3, max: 1}]}",
        ] {
            assert!(View::parse(bad).is_err())
        }
        let v = View::parse("settings: {fields: [{key: n, type: number, label: count, min: 1}]}").unwrap();
        assert!(v.settings.fields[0].parse("0").is_err());
        assert_eq!(v.settings.fields[0].parse("1").unwrap(), 1);
    }
}
