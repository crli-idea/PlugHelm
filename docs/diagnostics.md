# Core 诊断日志

Core 只记录运行机制相关的诊断信息，不记录插件业务数据。默认日志位于程序目录下的 `data/logs/plughelm.log`。目录不存在时，Core 会在第一次写入时创建它；日志写入失败不会阻止程序启动或运行。

每行是一条可复制的记录，包含：

- `ts`：Unix 毫秒时间戳；
- `pid`：写入记录的进程；
- `component`：`manager` 或 `runtime`；
- `event`：启动、握手、插件启停、管道错误、超时和清理结果；
- `detail`：插件 ID、操作号和错误码；
- `os`、`arch`：产生记录的目标平台。

遇到控制窗口显示“启动失败或已断开”时，先关闭 PlugHelm，再复制这个文件。重点查找同一时间附近的 `runtime_spawn_failed`、`runtime_handshake_failed`、`plugin_start_failed`、`runtime_pipe_error`、`runtime_disconnected` 和 `runtime_timeout`。插件自己的业务错误仍由插件写入自己的 `data/` 日志，Core 不替插件解释业务内容。

日志采用追加写入，不上传、不发送到网络，也不参与插件发现、更新或版本判断。可以直接删除 `data/logs/plughelm.log`，下次运行会重新创建。
