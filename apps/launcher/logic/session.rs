//! Management is a versioned capability, not a filename or a provider ID.
use plughelm_sdk::{LIST, Session};
pub type Menu = (String, Vec<(String, String)>);
pub const VIEW: &str = "management.open.v1";

/// 从宿主清单提取可用的应用动作，供菜单和鼠标绑定共用。
pub fn menus(host: Session) -> Result<(bool, Vec<Menu>), &'static str> {
    let text = host.request(LIST, "")?;
    let items =
        serde_json::from_str::<Vec<serde_json::Value>>(&text).map_err(|_| "应用目录格式错误。")?;
    let available = items
        .iter()
        .filter(|app| app["provides"][VIEW].is_string())
        .count()
        == 1;
    let rows = items
        .into_iter()
        .filter_map(|app| {
            let id = app["id"].as_str()?;
            let actions = app["actions"]
                .as_object()?
                .iter()
                .filter_map(|(key, name)| Some((format!("{id}/{key}"), name.as_str()?.to_owned())))
                .collect::<Vec<_>>();
            (!actions.is_empty()).then_some((app["name"].as_str()?.to_owned(), actions))
        })
        .collect();
    Ok((available, rows))
}
