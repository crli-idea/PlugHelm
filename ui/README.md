# PlugHelm 管理 UI

PlugHelm 管理 UI 是 Core 的通用控制客户端。它只读取 Core 的公开 JSONL 控制接口，维护插件状态，并把用户操作转换为 `list`、`start`、`call`、`stop` 和 `exit` 请求。

管理 UI 不读取插件目录，不读取插件业务数据，不创建插件窗口，也不解析插件私有配置。插件自己的 Windows 窗口、Linux 窗口和 Web 页面由插件进程自己创建和维护。

## 三端 renderer 边界

三端使用同一套控制模型和命令语义。

```text
ControlClient
    ├── Windows renderer
    ├── Linux renderer
    └── Web renderer
```

每个 renderer 只负责把通用管理状态显示出来，并把用户输入转换为通用命令。

### 共享层

共享层的输入和输出只有平台无关的数据。

- 插件列表、版本、`kind`、平台、架构和状态
- 插件动作及其显示名称
- 可选的 `ui.kind`、`ui.open`、`ui.close` 和 `ui.url`
- Core 返回的 `ok`、`result` 和 `error`
- 由管理 UI 产生的请求、响应和异常调试记录

共享层不能依赖 HWND、Wayland、X11、DOM、WebView、Qt、GTK、Flutter、React 或其他 renderer 对象。

### Windows renderer

Windows renderer 可以使用 Windows 原生窗口或其他 Windows 端 UI 实现。它通过同一 `ControlClient` 启动 Core 的 `--stdio` 控制会话，不能直接加载插件 DLL，也不能直接访问插件目录。

调用 `ui.open` 时，插件自己创建或激活 Windows 窗口。管理 UI 只显示调用结果。

### Linux renderer

Linux renderer 可以使用 Linux 原生窗口或其他 Linux 端 UI 实现。它使用同一 JSONL 请求和响应格式，不引入 Windows API，不把窗口句柄写入公开协议。

调用 `ui.open` 时，插件自己创建或激活 Linux 窗口。无界面插件仍可只通过 Core 控制会话运行。

### Web renderer

Web renderer 是本目录下的静态页面。浏览器不能直接启动 Core，因此宿主程序必须注入 `window.plughelmControl` 桥接对象。桥接对象只转发完整 JSONL 行，不改变请求和响应字段。

```javascript
window.plughelmControl = {
    send(line),
    onLine(listener),
    close()
};
```

`send(line)` 接收不带换行符的单个 JSON 对象文本。宿主把它写入 `plughelm --root <ROOT> --stdio` 的标准输入并补一个换行符。`onLine(listener)` 把 Core 标准输出中的每个 JSONL 响应行交给页面。`close()` 结束控制会话。

Web renderer 没有桥接对象时显示连接状态。使用 `?demo=1` 可以只验证页面布局和交互，不会访问 Core。

## Core JSONL 控制接口

每个请求和响应各占一行。请求必须包含唯一的数字 `id` 和字符串 `op`。

```json
{"id":1,"op":"list"}
{"id":2,"op":"start","plugin":"example"}
{"id":3,"op":"call","plugin":"example","action":"ui.open"}
{"id":4,"op":"stop","plugin":"example"}
{"id":5,"op":"exit"}
```

响应使用同一个 `id`。

```json
{"id":1,"ok":true,"result":[{"id":"example","status":"available"}]}
{"id":2,"ok":false,"error":"spawn_failed"}
```

`call` 的 `result` 是插件动作返回的字符串。管理 UI 不解释业务字段。列表结果中的 `ui` 描述只用于决定可显示的通用按钮。

## 插件 UI 调用

插件在自己的 `plugin.yml` 中声明 UI 动作。动作 ID 必须同时存在于 `actions`。

```yaml
ui:
    kind: both
    open: ui.open
    close: ui.close
    url: ui.url
```

- `ui.open` 请求插件创建或激活自己的窗口或 Web 页面
- `ui.close` 请求插件关闭自己的 UI
- `ui.url` 返回插件当前 WebUI 的 URL

管理 UI 通过普通 `call` 请求调用这些动作。原生窗口由插件自己显示。WebUI 的 URL 由插件在运行时返回，Web renderer 可以交给系统浏览器打开。管理 UI 不把任意原生窗口嵌入自己的窗口，也不把业务 HTML 解释成平台控件。

## Debug 日志

Web renderer 会记录启动、请求、响应、解析失败、桥接断开和用户动作。日志只保存在当前页面内，支持清空和复制。Core 的平台诊断仍由 Core 写入自己的诊断日志，插件的启动调试信息仍由插件写入自己的数据目录或标准错误。

管理 UI 的调试记录不构成插件业务日志，也不写入插件数据目录。

## 运行 Web renderer

可以直接打开 `ui/web/index.html`。要验证页面交互，使用 `index.html?demo=1`。真实控制会话需要由宿主程序注入 `window.plughelmControl`，并让桥接对象连接到：

```text
plughelm --root <ROOT> --stdio
```

页面本身不启动子进程，也不要求浏览器拥有文件系统权限。
