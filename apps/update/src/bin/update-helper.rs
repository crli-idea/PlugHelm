//! This executable must not link the plugin entry, UI or HTTP client.
#[path = "../replace.rs"]
mod replace;
#[path = "../session.rs"]
mod session;
#[path = "../../logic/transaction.rs"]
mod transaction;

/// 在独立进程中执行一次更新交接，完成后退出。
fn main() -> std::io::Result<()> {
    replace::run()
}
