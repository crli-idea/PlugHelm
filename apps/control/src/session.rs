//! Optional v1 instance context; no process launch or private connection.
pub const LIST: u8 = 1;
pub const PROBE: u8 = 2;
#[derive(Clone, Copy)]
#[repr(C)]
pub struct Session {
    token: u64,
    request: unsafe extern "C" fn(u64, u32, *const u8, usize, *mut u8, usize) -> isize,
}
impl Session {
    pub fn request(&self, op: u8, body: &str) -> crate::Reply {
        let mut out = vec![0; 65536];
        let len = unsafe {
            (self.request)(
                self.token,
                op.into(),
                body.as_ptr(),
                body.len(),
                out.as_mut_ptr(),
                out.len(),
            )
        };
        if len < 0 || len as usize > out.len() {
            return Err(match len {
                -2 => "未获授权",
                -3 => "目标正忙，请稍后再试",
                -4 => "目标不可用或已停止",
                -5 => "应用执行失败",
                -6 => "无法读取应用目录或配置",
                -7 => "返回的内容过大",
                _ => "请求失败",
            });
        }
        out.truncate(len as usize);
        String::from_utf8(out).map_err(|_| "响应格式错误")
    }
}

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
    pub fn parse(text: &str) -> Result<Vec<Self>, &'static str> {
        let mut apps: Vec<Self> = serde_json::from_str(text).map_err(|_| "应用列表格式错误")?;
        for app in &mut apps {
            if app.status != "ready" {
                app.actions.clear();
            }
        }
        Ok(apps)
    }
    pub fn name(&self) -> &str {
        if self.name.is_empty() {
            &self.id
        } else {
            &self.name
        }
    }
    pub fn actions(&self) -> impl Iterator<Item = (&String, &String)> {
        self.settings().into_iter().chain(
            self.actions
                .iter()
                .filter(|(key, _)| key.as_str() != "settings"),
        )
    }
    pub fn settings(&self) -> Option<(&String, &String)> {
        self.actions.get_key_value("settings")
    }
    pub fn status(&self) -> &str {
        match self.status.as_str() {
            "ready" => "运行中",
            "duplicate" => "插件 ID 重复",
            "invalid" => "清单无效",
            "failed" => "启动失败或已断开",
            "disabled" => "未启用",
            "missing" => "缺少文件",
            "restart" => "重启后生效",
            "unsupported" => "不支持此系统",
            "untrusted" => "需要重新授权",
            _ => "状态未知",
        }
    }
}

#[cfg(test)]
#[path = "../test/actions.rs"]
mod tests;
