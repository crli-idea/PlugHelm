//! Platform-neutral management UI model. Native and Web renderers consume this model.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct PluginView {
    pub id: String,
    pub name: String,
    pub version: String,
    pub kind: String,
    pub platform: String,
    pub arch: String,
    pub status: String,
    pub actions: serde_json::Value,
    pub ui: Option<UiView>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct UiView {
    pub kind: String,
    pub open: String,
    pub close: Option<String>,
    pub url: Option<String>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ControlResponse {
    pub id: u64,
    pub ok: bool,
    pub result: Option<serde_json::Value>,
    pub error: Option<String>,
}

pub fn request(id: u64, op: &str, plugin: Option<&str>, action: Option<&str>) -> String {
    serde_json::json!({
        "id": id,
        "op": op,
        "plugin": plugin,
        "action": action,
    })
    .to_string()
}
