//! Management is a versioned capability, not a filename or a provider ID.
use plughelm_app::Session;
pub use plughelm_app::catalog::App;
pub const VIEW: &str = "management.open.v1";

/// 从宿主清单提取可用的应用动作，供菜单和鼠标绑定共用。
pub fn menus(host: Session) -> Result<(bool, Vec<App>), &'static str> {
    let mut apps = App::list(host)?;
    let available = apps
        .iter()
        .filter(|a| a.provides.contains_key(VIEW))
        .count()
        == 1;
    apps.retain(|app| !app.actions.is_empty());
    Ok((available, apps))
}
