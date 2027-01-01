# TrayGroups 重写交接

本文是 TrayGroups 重写时与 PlugHelm 管理 UI 的交接约定。TrayGroups 负责自己的业务、配置、数据、日志、窗口、WebUI、线程和资源清理。PlugHelm 只负责公开控制接口、插件生命周期和通用管理 UI。

## 负责边界

TrayGroups 维护以下内容。

- `tray`、`capture`、`wallpaper`、`sshfs` 的业务行为
- 每个插件自己的 `plugin.yml`
- 每个插件自己的程序和只读资源
- 每个插件自己的 `data/<path>/` 配置、数据和业务日志
- Windows、Linux 和 Web 的插件 UI
- 插件创建的窗口、托盘、Web 服务、线程、定时器、回调和子进程
- 插件的构建、测试、打包、发布和迁移

PlugHelm 维护以下内容。

- `plugin.yml` 的公开字段和平台匹配
- `library` 和 `process` 的运行机制
- Core JSONL 控制接口
- 插件发现、启动、调用、停止和诊断
- 管理 UI 的 Windows、Linux 和 Web renderer 边界

TrayGroups 不依赖 PlugHelm 的内部 Rust 类型、Core 进程地址、安装目录、内部日志格式或管理 UI 文件。PlugHelm 不读取 TrayGroups 的业务配置、业务数据、业务资源或业务日志。

## 推荐执行类型

带窗口、托盘、Web 服务、后台任务或独立运行时的 TrayGroups 插件使用 `kind: process`。它们通过标准输入和标准输出使用公开 IPC 协议，Core 负责启动和停止，插件负责自己的 UI 事件循环和业务资源。

只有确实需要低延迟宿主回调、并且可以承受与 Core 共用地址空间的受信任组件，才使用 `kind: library`。动态库崩溃、内存破坏、无限循环和错误卸载会影响 Core，不能把动态库当作故障隔离边界。

## plugin.yml

每个可运行节点只使用一个 `plugin.yml`。它必须显式声明执行类型、目标平台、架构、接口版本和入口文件。

```yaml
id: traygroups.tray
name: TrayGroups Tray
version: 1.0.0
kind: process
platform: windows
arch: x86_64
protocol: 1
entry: traygroups-tray.exe
actions:
    ui.open: 打开 TrayGroups
    ui.close: 关闭 TrayGroups
    ui.url: 获取 TrayGroups WebUI
ui:
    kind: both
    open: ui.open
    close: ui.close
    url: ui.url
```

`ui` 是插件自己的 UI 能力声明，仍然写在同一个 `plugin.yml` 中。不得增加 `ui.yml`、`plugin.json`、运行时索引或业务字段清单。

允许的 `ui.kind` 是 `native`、`web` 或 `both`。

- `native` 必须声明 `open`
- `web` 必须声明 `open` 和 `url`
- `both` 必须声明 `open`，需要 WebUI 时再声明 `url`
- `close` 可选
- `open`、`close`、`url` 的值必须同时存在于 `actions`

## UI 自持有

TrayGroups 的 UI 完全由 TrayGroups 自己实现和维护。

调用 `ui.open` 后，插件负责创建或激活自己的窗口或 Web 页面。重复调用可以激活已有界面。调用 `ui.close` 后，插件负责关闭自己的窗口、托盘项目、WebView、Web 服务、UI 线程和回调。

Windows 原生 UI 不返回 HWND，也不要求 PlugHelm 嵌入窗口。Linux 原生 UI 不暴露窗口句柄或桌面后端对象。WebUI 不要求 PlugHelm 解析 HTML、JavaScript 或业务状态。

`ui.url` 返回插件当前 WebUI 的 URL。PlugHelm 管理 UI 可以把该 URL 交给系统浏览器打开。TrayGroups 负责监听地址、服务路由、页面状态、身份验证和停止时关闭 Web 服务。

## 进程协议和 Debug 日志

进程插件的标准输出只能写 JSONL 协议响应。任何启动日志、崩溃上下文、窗口初始化信息、Web 服务地址和资源释放信息必须写标准错误或插件自己的日志文件。

启动阶段必须至少记录以下事件。

```text
event=startup phase=begin
event=startup phase=ready
event=startup phase=failed error=<stable-error>
event=shutdown phase=begin
event=shutdown phase=complete
```

插件日志写入自己的 `data/<path>/`。Core 当前会把进程插件的标准错误追加到该插件数据目录的 `debug.log`，插件不得依赖 Core 日志文件的内部路径或格式。动态库插件没有独立标准错误转发，必须自行把启动和停止调试信息写入自己的数据目录。

PlugHelm Web 管理 UI 还会在当前页面保留控制会话 Debug 记录，包括发送的公开请求、收到的响应、协议解析错误、桥接断开和用户动作。它不保存插件业务数据，也不替代 TrayGroups 的业务日志。

## 管理 UI 调用方式

管理 UI 只使用 Core JSONL 控制接口。

```json
{"id":1,"op":"list"}
{"id":2,"op":"start","plugin":"traygroups.tray"}
{"id":3,"op":"call","plugin":"traygroups.tray","action":"ui.open"}
{"id":4,"op":"call","plugin":"traygroups.tray","action":"ui.url"}
{"id":5,"op":"call","plugin":"traygroups.tray","action":"ui.close"}
{"id":6,"op":"stop","plugin":"traygroups.tray"}
```

每行响应都使用对应请求的 `id`。插件动作的返回值由 Core 作为字符串转发，管理 UI 不理解 TrayGroups 的业务字段。

Windows renderer 和 Linux renderer 由宿主启动 `plughelm --root <ROOT> --stdio` 并读写标准输入输出。Web renderer 使用宿主注入的 `window.plughelmControl`，它只转发 JSONL 行。

## 重写顺序

TrayGroups 重写按以下顺序交付每个插件。

1. 先确定插件的业务职责、数据目录和 UI 自持有范围。
2. 创建唯一的 `plugin.yml`，明确 `kind`、平台、架构、接口版本和入口。
3. 先完成无界面启动、调用、停止和失败路径。
4. 再实现 `ui.open`、`ui.close` 和需要时的 `ui.url`。
5. 为启动、停止、崩溃、协议错误和 UI 释放补齐 Debug 日志。
6. 在目标平台隔离目录运行真实 Core，记录发现、启动、调用、停止和异常结果。
7. 最后生成只包含 `plugin.yml`、插件程序和必要只读资源的 ZIP，并计算整包 SHA-256。

## 验收步骤

每个 TrayGroups 插件分别记录以下结果。

### 清单和包

- 独立解析最终 `plugin.yml`
- 校验 `kind` 与 `abi` 或 `protocol` 的组合
- 校验 `platform`、`arch` 和入口文件
- 确认入口是插件目录内的单层文件名
- 确认 ZIP 没有源码、测试程序、Cargo 产物、签名文件、授权文件、个人配置或无关脚本
- 关闭 ZIP 后计算完整文件 SHA-256

### Headless 运行

- 安装到一次性运行根目录
- 由真实 Core 发现插件
- 通过公开接口启动插件
- 调用至少一个业务动作
- 调用无效动作并确认错误可见
- 停止插件并确认进程、线程、临时文件和 UI 资源清理
- 模拟启动失败、异常退出和停止超时
- 确认业务数据只写入插件自己的 `data/<path>/`

### UI 运行

- Windows 原生 UI 由 `ui.open` 创建或激活
- Linux 原生 UI 在对应环境创建或激活
- WebUI 由 `ui.open` 启动或激活，`ui.url` 返回有效地址
- `ui.close` 关闭窗口、Web 服务、线程、回调和临时资源
- 重复调用 `ui.open` 不创建无法回收的重复实例
- 插件停止后所有 UI 资源都已释放
- Debug 日志包含启动、就绪、失败、关闭开始和关闭完成事件

Linux 结果必须在 Ubuntu 22.04 x64 Docker 中记录，Windows 结果必须在 Windows 隔离目录中记录。一个平台通过不能替代另一个平台的结果。
