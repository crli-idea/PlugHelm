# Base v2 实现与验证

> 历史资料：仅记录 Base v2，示例依赖的旧实现已移除。请勿用于当前构建或验收。见[现行规范](../../README.md)。

本页记录从零构建的管理器，协议版本 2，包版本 0.1.0。无业务入口。正式协议见 [protocol.md](protocol.md)，下表为目前实现范围。

| 入口 | 实现 |
| --- | --- |
| `manager/src/main.rs` | 命令行、数据目录、单线程异步调度入口 |
| `manager/src/discovery.rs` | 发现清单、版本与平台、重复身份、相对路径和命令声明 |
| `manager/src/host.rs` | 注册表、请求分派、提供者选择、并发限制、退出协调 |
| `manager/src/router.rs` | 反向请求的授权绑定、实例复核、等待环与截止时间 |
| `manager/src/host/local.rs` | 可选本机用户通道及按入口、操作与目标授权 |
| `manager/src/runtime.rs` | 每个 ID 独立串行、启动和停止、业务调用、配置预检与应用确认 |
| `manager/src/protocol.rs` | 子进程管道、握手、帧和超时、实例绑定、进程回收 |
| `manager/src/config.rs` | 单写入方、修订核对、保留注释的局部修改、同目录原子替换 |

Base 支持独占进程和[可选共享运行器](shared.md)，后者独立构建，宿主无需链接动态加载库。插件独立性按身份、状态、授权、更新和清理判断，见架构边界（旧版 architecture.md#实例与运行方式）。业务流由插件按公开约定（旧版 capabilities.md#授权数据流）协商和关闭，管理器不持有数据连接；授权撤销阻止后续请求，不会自动关闭已交付的业务流。

## 如何接入

下例仅定义接口。为测试自行选择新目录作为管理器的 `--root`，在其中准备 `plugins/example/plugin.yml` 和该目录内的独立可执行文件。Linux 使用对应平台的入口名和 platforms。清单不保存用户配置。

```yaml
id: example
name: Example
version: 1.0.0
protocol: 2
mode: demand
platforms: [windows]
entry: peer.exe
commands:
  echo: 1
defaults:
  n: 1
validate: true
```

用 `serve` 打开会话，逐行发送，每次等待对应 id 的回执。示例假设新目录且进程实现协议 v2。失败时先通过 status 或 config 读取修订，不要盲目重试。

```json
{"id":1,"op":"refresh"}
{"id":2,"op":"enable","plugin":"example","revision":0}
{"id":3,"op":"start","plugin":"example"}
{"id":4,"op":"call","command":"echo","version":1,"params":"hello"}
{"id":5,"op":"preview","plugin":"example","patch":{"n":2}}
{"id":6,"op":"commit","plugin":"example","revision":1,"patch":{"n":2}}
{"id":7,"op":"status","plugin":"example"}
{"id":8,"op":"stop","plugin":"example"}
{"id":9,"op":"disable","plugin":"example","revision":2}
{"id":10,"op":"exit"}
```

- enable 只授权，start 启动；serve 启动时自动拉起已启用的 resident。demand 与 once 可以由 call 唤醒，once 在调用后停止。显式 stop 后需要 start 或重新 enable。restart 需旧实例完成清理。refresh 仅更新发现结果，运行中的实例继续使用原契约。
- commit 写前核对节点修订。validate 为 true 的离线节点需用 stage 暂存，获准启动时校验转正。候选冲突或校验失败时保留候选、阻止本次启动，需修正后重试。reload 可重试应用正式值。未实现通用字段约束语言。其他程序直接改文件不受管理器进程锁约束。
- 默认管理入口为直接持有 stdin 的用户，另可选用[本地管理通道](collections.md)；不暴露网络监听。子进程还可通过已授权的能力申请调用就绪插件。独占进程不提供权限沙箱；共享模块还会共用地址空间。本机管理入口允许按需界面通过 idle 正常结束。插件管道不支持配置写申请、事件唤醒或管理动作；安装和自动更新由外部插件承担。基础协议只允许直接请求，未预装插件或 SDK。

## 验证记录

2026-12-28，随本页提交的 manager/，Rust/Cargo 1.101.0，Windows x64 GNU 与 WSL Ubuntu 22.04 x86_64 Linux。只复制 manager 的 src、Cargo.toml、Cargo.lock 和格式文件，加 Cargo vendor 提供的锁定通用依赖，使用各自全新的 CARGO_HOME 和目标目录，执行 cargo build --release --frozen 和 cargo tree --frozen。无插件清单、业务资源、可选库或构建脚本。两端默认入口均输出空数组。

```powershell
python -u manager/test/check.py target/release/plughelm.exe
```

Linux 执行 `python3 -u manager/test/check.py target/linux/release/plughelm`。测试脚本在 `target/test/` 内新建临时根目录，动态加入测试进程，退出清理。需 Python 3.10+，检测到 Node 时启用第二语言。不需个人配置或桌面。

| 场景 | 实测 |
| --- | --- |
| A01，A03 | 无插件目录及空目录均可查询退出；不重编管理器即发现、显式授权、调用、停用和移除未知插件，配置保留，管理器摘要不变 |
| A04–06、A19、A22 部分场景 | 双平台 Python 通过；Windows 另用 JavaScript 独立互操作。慢进程未返回时另一进程在 2 秒内响应。错实例、超长帧、过期应答、重复 ID、错误平台和协议被隔离 |
| A07、A08、A15 部分场景 | 并发修改不同节点、旧修订拒绝、注释和未知字段保留、暂存转正、拒绝应用、重复键配置拒写、损坏时停止均通过 |
| A12、A14、A16 部分场景 | 常驻重启、按需、一次任务、启动取消、停止超时、异常断开、多个提供者要求选择均通过。Windows 空 serve 专用工作集单点 0.58 MiB，非持续或峰值验收 |

没有据此验收事件链、独立恢复、正式发行组合或整套资源预算。Windows 当前按整套空闲合计 100 MB（旧版 acceptance.md#资源口径）验收，单个进程的历史数据不能代替总量。
