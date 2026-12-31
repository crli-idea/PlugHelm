use std::collections::BTreeMap;
pub type Trail = Vec<(String, String)>;
#[derive(serde::Deserialize)]
pub struct App {
    pub id: String,
    name: String,
    pub status: String,
    actions: BTreeMap<String, String>,
    pub groups: Trail,
    pub version: String,
}

impl App {
    /// 解析宿主清单，移除未就绪应用的动作，防止界面提供不可用操作。
    pub fn parse(text: &str) -> Result<Vec<Self>, &'static str> {
        let mut apps: Vec<Self> = serde_json::from_str(text).map_err(|_| "应用列表格式错误")?;
        for app in &mut apps {
            if app.status != "ready" {
                app.actions.clear();
            }
        }
        Ok(apps)
    }
    /// 优先使用显示名称，未提供时回退到应用标识。
    pub fn name(&self) -> &str {
        if self.name.is_empty() {
            &self.id
        } else {
            &self.name
        }
    }
    /// 按界面顺序列出动作，将可用的设置入口放在首位。
    pub fn actions(&self) -> impl Iterator<Item = (&String, &String)> {
        self.settings().into_iter().chain(
            self.actions
                .iter()
                .filter(|(key, _)| key.as_str() != "settings"),
        )
    }
    /// 查找应用声明的设置动作，未声明时不提供入口。
    pub fn settings(&self) -> Option<(&String, &String)> {
        self.actions.get_key_value("settings")
    }
    /// 将运行状态转换为用户可读的文字。
    pub fn status(&self) -> &str {
        match self.status.as_str() {
            "ready" => "运行中",
            "busy" => "正在启动或停止",
            "stopped" => "已停止",
            "cleanup_failed" => "停止失败，已隔离，请重启会话",
            "duplicate" => "插件 ID 重复",
            "invalid" => "清单无效",
            "failed" => "启动失败或已断开",
            "missing" => "缺少文件",
            "restart" => "重启后生效",
            "unsupported" => "不支持此系统",
            _ => "状态未知",
        }
    }
}

#[cfg(test)]
#[path = "../test/actions.rs"]
mod tests;
