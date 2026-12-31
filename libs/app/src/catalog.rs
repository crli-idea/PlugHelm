//! Read-only LIST response. No discovery, filesystem access or per-App policy.
use plughelm_sdk::{LIST, Session};
use std::collections::BTreeMap;

pub type Trail = Vec<(String, String)>;
#[derive(Clone, Default, serde::Deserialize)]
pub struct App {
    pub id: String,
    pub name: String,
    pub version: String,
    pub status: String,
    pub groups: Trail,
    pub actions: BTreeMap<String, String>,
    #[serde(default)]
    pub folder: String,
    #[serde(default)]
    pub provides: BTreeMap<String, String>,
    #[serde(default)]
    pub metadata: BTreeMap<String, String>,
}

impl App {
    /// 解析一次 LIST 快照，保留分组和路径；未就绪的条目不得提供操作或能力。
    pub fn parse(text: &str) -> Result<Vec<Self>, &'static str> {
        let mut apps: Vec<Self> = serde_json::from_str(text).map_err(|_| "应用列表格式错误")?;
        for app in &mut apps {
            if app.name.is_empty() {
                app.name.clone_from(&app.id);
            }
            if app.status != "ready" {
                app.actions.clear();
                app.provides.clear();
            }
        }
        Ok(apps)
    }

    /// 以清单标识构造动作地址，菜单、绑定和管理页使用相同的路由格式。
    pub fn route(&self, key: &str) -> String {
        format!("{}/{key}", self.id)
    }

    /// 每次向调用方自己的会话查询清单，不在实例间缓存结果。
    pub fn list(host: Session) -> Result<Vec<Self>, &'static str> {
        Self::parse(&host.request(LIST, "")?)
    }
}
