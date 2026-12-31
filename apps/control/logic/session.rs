pub use plughelm_app::catalog::{App, Trail};

pub type Output = Result<(Option<Vec<App>>, String), String>;

/// 在后台执行宿主请求；仅刷新会替换列表，读取失败时清空失效动作。
pub fn execute(host: plughelm_app::Session, op: u8, data: &str, name: &str) -> Output {
    use plughelm_sdk::{LIST, PROBE};
    if op == LIST {
        let apps = App::list(host);
        let note = match &apps {
            Ok(list) => format!("共 {} 个应用", list.len()),
            Err(e) => format!("{name} · {e}"),
        };
        return Ok((Some(apps.unwrap_or_default()), note));
    }
    let reply = host
        .request(op, data)
        .map_err(|e| format!("{name} · {e}"))?;
    let message = if op == PROBE {
        format!("检查通过   ·   运行器 PID {reply}")
    } else {
        format!("{name}   ·   已完成")
    };
    Ok((None, message))
}

/// 按界面顺序列出动作，将可用的设置入口放在首位。
pub fn actions(app: &App) -> impl Iterator<Item = (&String, &String)> {
    settings(app).into_iter().chain(
        app.actions
            .iter()
            .filter(|(key, _)| key.as_str() != "settings"),
    )
}
/// 查找应用声明的设置动作，未声明时不提供入口。
pub fn settings(app: &App) -> Option<(&String, &String)> {
    app.actions.get_key_value("settings")
}
/// 将运行状态转换为用户可读的文字。
pub fn status(app: &App) -> &str {
    match app.status.as_str() {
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

#[cfg(test)]
#[path = "../test/actions.rs"]
mod tests;
