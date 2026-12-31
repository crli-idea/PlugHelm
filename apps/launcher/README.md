# 托盘入口

Windows 原生 App，提供系统托盘 P 图标、菜单和鼠标设置。它通过 management.open.v1 请求管理窗口；不会按进程名或固定路径启动其他程序。没有唯一管理窗口时显示不可用或冲突。

托盘自己的 config.yml 保存 left、double、right、double_click_ms 和 default_dpi。配置由本 App 读取、校验和保存。设置页关闭或取消时不提交草稿。

它可查询 ui.dpi.v1 的只读值。窗口创建、隐藏、重开和停止都在本 App 的窗口线程内完成。

`logic/` 负责手势、菜单数据和配置校验、无损修改及写入冲突检查。`src/mouse.rs` 负责选项显示、收集控件值并调用 Config::save。`src/shell.rs` 管理托盘注册、消息编号和菜单资源，不引用设置窗口。设置对话框和常驻托盘窗口共用一个线程，按键、系统通知和菜单回调留在 App。

独立测试：cargo build --release --locked，然后运行 python -B test/tray.py <隔离二进制目录>。
