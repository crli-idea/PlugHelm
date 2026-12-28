# plughelm-ui

默认只依赖 Serde/JSON 和 YAML。View::parse 读取可选 ui.yml；Form 的字段可用于 CLI 和 GUI 校验。native feature 在 Windows 上启用 windows-sys、系统控件和消息循环。调用方持有窗口、传入数据与事件处理，库不访问插件清单、配置或进程。关闭窗口由所有者负责释放，不会退出全局事件循环。Linux 当前仅使用声明模型和 CLI，不提供 GTK 后端。

独立验证：cargo test --manifest-path libs/ui/Cargo.toml --locked；Windows 可追加 --features native。声明仅能选择操作；宿主应用还须核对提供者、声明及授权。
