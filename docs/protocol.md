# v1.0 公开协议

插件实现必须遵守 [插件开发规范](plugin-development.md)。

## 唯一清单

每个插件包只使用一个 UTF-8 YAML 文件 `plugin.yml`。文件使用四个空格缩进，末尾保留换行。

动态库插件必须声明 `kind: library`、`platform`、`arch`、`abi` 和 `entry`。进程插件必须声明 `kind: process`、`platform`、`arch`、`protocol` 和 `entry`。两者不能同时声明 `abi` 和 `protocol`。

`entry` 只能是插件目录内的单层文件名。Core 不从文件名猜测运行类型。

## 动态库 ABI

动态库必须导出有界输出入口：

```c
int32_t plughelm_v1(uint32_t operation,
                    const uint8_t *data,
                    size_t size,
                    uint8_t *output,
                    size_t capacity,
                    size_t *written);
```

操作号 `1` 是启动，负载为 `data-directory\0program-directory`。操作号 `2` 调用动作，负载为动作 ID。操作号 `3` 停止。成功返回 `0`，失败返回非零值。输出必须写入调用方提供的有界缓冲区，不能保存调用期间借用的指针。

## 进程 IPC

进程插件通过标准输入和标准输出使用 JSON Lines。每个请求和响应各占一行。请求至少包含 `id` 和 `op`。响应必须携带相同 `id`、`ok`，成功时携带 `result`，失败时携带稳定的 `error`。

```json
{"id":1,"op":"start","payload":{"data":"...","program":"...","protocol":1}}
{"id":2,"op":"call","payload":{"action":"ping"}}
{"id":3,"op":"stop","payload":{}}
```

标准输出只允许协议响应。启动 Debug 日志写标准错误或插件自己的数据日志。请求和响应最大长度为 65536 字节。Core 负责请求 ID、超时、EOF、异常退出和停止清理。

## 生命周期

平台状态为 `invalid`、`unsupported`、`available`、`starting`、`ready`、`stopped`、`failed`、`stopping` 和 `cleanup_failed`。

## UI 入口

插件 UI 由插件自己实现。可在同一份 `plugin.yml` 声明：

```yaml
ui:
    kind: both
    open: ui.open
    close: ui.close
    url: ui.url
```

`ui.kind` 只能是 `native`、`web` 或 `both`。`open` 必须存在于 `actions`。`close` 和 `url` 如果声明，也必须存在于 `actions`。

管理 UI 通过公开 `call` 调用这些动作。Core 不读取窗口句柄、HTML、脚本、浏览器对象或插件业务状态，也不嵌入任意插件窗口。

## Debug 日志

插件在自己的 `data/<path>/` 写 Debug 日志，至少记录启动、版本、平台、架构、配置加载、ABI 或 IPC 握手、关键动作、UI 打开和停止清理。日志不得记录密码、令牌、私钥、完整业务记录或其他插件数据。

Core 的 `data/logs/plughelm.log` 只记录发现、平台匹配、启动、调用、退出、超时和清理事件。
