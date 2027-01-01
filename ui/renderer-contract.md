# 管理 UI renderer 契约

PlugHelm 管理 UI 有三个 renderer 目标。

```text
平台无关管理模型
        │
        ├── Windows renderer
        ├── Linux renderer
        └── Web renderer
```

## 共享管理模型

共享模型只处理以下值。

```text
PluginView {
    id: string
    name: string
    version: string
    kind: "library" | "process"
    platform: string
    arch: string
    status: string
    actions: map<string, string>
    ui?: {
        kind: "native" | "web" | "both"
        open: string
        close?: string
        url?: string
    }
}
```

共享命令只有这些基础操作。

```text
Refresh
Start(plugin)
Call(plugin, action)
Stop(plugin)
Exit
```

Renderer 不改变 Core 的请求字段，不为业务动作增加隐式参数。

## 控制会话

Windows 和 Linux renderer 由宿主启动 Core 子进程，Web renderer 由宿主注入 JSONL 桥接对象。三端都必须把 Core 的每个响应按 `id` 配对到原请求，并把以下状态展示给用户。

- `available`
- `unsupported`
- `invalid`
- `starting`
- `ready`
- `stopped`
- `failed`
- `cleanup_failed`

renderer 可以补充本地连接状态，但不能把连接失败伪装成插件状态。

## 插件 UI

插件 UI 不属于 renderer 的内部组件。renderer 只调用插件声明的动作。

```text
native -> call(plugin, "ui.open")
web    -> call(plugin, "ui.open"), call(plugin, "ui.url")
close  -> call(plugin, "ui.close")
```

Windows 和 Linux 原生 renderer 不能要求插件返回窗口句柄。Web renderer 不能要求插件暴露管理 UI 的内部状态模型。插件 UI 的页面、窗口线程、Web 服务、业务状态和资源释放全部属于插件。

## 宿主桥接接口

Web renderer 只依赖以下最小接口。

```javascript
window.plughelmControl = {
    send(line: string): void | Promise<void>,
    onLine(listener: (line: string) => void): () => void,
    close(): void | Promise<void>
};
```

宿主负责把页面请求转发到 Core 的 JSONL 标准输入，把标准输出逐行回调给页面。宿主不得改写 `id`、`op`、`plugin`、`action`、`ok`、`result` 或 `error`。

## Debug 记录

每个 renderer 都应记录控制会话的开始、发送请求、收到响应、解析错误、超时、桥接断开和关闭结果。记录内容只包含平台诊断和公开协议字段，不包含插件业务配置、业务数据或凭据。
