# PlugHelm 管理 UI 规范

PlugHelm 管理 UI 是独立 App，不属于 Core。Core 只提供公开 JSONL 控制接口。管理 UI 不读取插件私有文件、不加载插件动态库、不创建插件业务窗口。

管理 UI 共享一套平台无关 UI Logic，并提供三个 renderer。

```text
UI Logic
    ├── Windows renderer
    ├── Linux renderer
    └── Web renderer
```

三个 renderer 共享插件列表、状态、动作、错误和控制命令模型。renderer 只负责显示和输入转换，不能复制 Core 状态机。

管理 UI 负责列出插件、启动、停止、退出、调用公开动作、调用 `ui.open`、`ui.close`、`ui.url` 和显示平台诊断。安装、下载、替换和回滚属于独立 Update App。

插件 UI 由插件自己实现。`ui.open` 请求插件创建或激活自己的窗口或 WebUI，`ui.close` 请求插件关闭自己的界面，`ui.url` 请求插件返回自己的 WebUI 地址。管理 UI 不接管窗口句柄、DOM、WebSocket 或插件业务状态。

Web renderer 通过宿主注入的 `window.plughelmControl` 连接 Core。Windows 和 Linux renderer 由宿主启动 Core 子进程并读写相同 JSONL 控制接口。

三个 renderer 可以互换，Core、插件、公开控制接口和 UI Logic 保持不变。当前选择、过滤条件、错误信息和未完成请求由 UI Logic 持有。

管理 UI 只记录平台交互 Debug 信息。插件 Debug 日志写入插件自己的 `data/<path>/`，Core 平台日志写入 `data/logs/plughelm.log`。
