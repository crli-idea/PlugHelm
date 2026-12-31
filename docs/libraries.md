# 通用库

通用库是可选依赖，不能成为 Core 启动条件。libs/ui 只提供平台布局、资源和窗口生命周期辅助；业务状态、配置读写和插件发现仍由各 App 自己负责。库的消费者必须有独立测试，不能通过库读取其他 App 的私有数据。

[libs/sdk](../libs/sdk/src/lib.rs) 是可选的 Rust v1 调用端。它封装实例上下文、操作编号、参数解码、输出边界和错误码，不持有全局会话，不依赖 Core、UI 或具体插件。宿主仍按相同 ABI 提供上下文，其他语言和不使用 SDK 的 App 可直接实现。各实例负责在 STOP 返回前结束调用和回收线程，不得跨实例复用上下文。

三个官方 App 用 `Input::decode` 把同一套 v1 原始参数转为借用的输入，统一检查长度、空指针和 UTF-8。`status` 统一转换失败、panic 和 v1 返回码。查询通过 `Reply::write` 写回，空间不足时不截断。调用方须保证指针有效、缓冲区互不重叠、借用不跨调用。SDK 不决定哪个动作可以执行，DLL 入口和状态机仍归每个 App。C ABI 不变。

[窗口线程工具](../libs/ui/README.md) 只接收窗口和回调。窗口与任务须在实例退出前回收。独立验证：`cargo test --manifest-path libs/ui/examples/native-app/Cargo.toml --locked`（Windows）。

SDK 独立验证：`cargo test --manifest-path libs/sdk/Cargo.toml --frozen`。官方 App 各自选择依赖，分别用自己的 Cargo.toml 编译；Core 不引用 SDK。
