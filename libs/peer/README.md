# peer · 可选的 Rust 插件通信库

这是编译进插件的库，不是独立程序。它不认识任何具体插件，不读用户配置文件，不向插件提供系统服务，也不参与管理器构建。只依赖标准库、Serde 与 JSON。可独立运行 `cargo test --manifest-path libs/peer/Cargo.toml --locked`。

截图、壁纸和 SSHFS 都要接收管理器的 [v2 JSON 行协议](../../docs/protocol.md)，因此共用身份握手、64 KiB 限长、按实例和 ID 核对、配置确认及停止清理。每个实例有一个读管道的线程和容量 8 的队列，业务在主线程串行执行。断开或 stop 释放插件状态，资源回收由实现者的 Drop 负责。长任务需要自行限时，不能无限占用命令循环。

实现 `Service::connected` 可在启动或重载后获取 `Client`，后台工作线程调用 `client.call(command, version, params)`。受管进程只可请求清单 uses 中已获用户授权的能力。调用阻塞当前线程，限 8 个并发，关闭管道时取消等待。

插件实现 `Service` 并调用 `peer::run`。validate 不应产生业务副作用；start 创建状态；reload 默认为构造成功后替换，可按需重写；call 实现清单中的业务命令；可选的 next 返回下次唤醒的 Instant，tick 决定执行什么。比如截图间隔和图片存放位置仅由截图插件理解。

不使用此库也可以按协议实现插件，例如 [托盘原生消息循环](https://github.com/crli-idea/TrayGroups/blob/main/tray/src/protocol.rs) 与 [JavaScript 测试进程](../../manager/test/fixture.js)。
