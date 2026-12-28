# PlugHelm

PlugHelm 是用 Rust 编写的轻量插件管理器，支持 Windows 和 Linux。每个插件独立构建、运行在单独的进程中，通过标准输入输出交换逐行 JSON 消息。插件可用任意语言编写。

[管理器](manager/src/main.rs) 负责发现、启停、消息分发和配置提交。它可以零插件运行，默认没有界面。直接运行 `plughelm` 列出插件后退出，使用 `plughelm serve` 启动管理会话。

## 仓库分工

本仓库维护管理器、[公开协议](docs/protocol.md)、可选的 [Rust 通信库](libs/peer/README.md) 和通用测试。业务插件及其界面、资源、测试在 [TrayGroups](https://github.com/crli-idea/TrayGroups) 和 [ICTP2P](https://github.com/crli-idea/ICTP2P) 等独立仓库开发。两边独立构建和发布，运行时只通过公开协议交互。

开发时可将插件仓库检出到 [plugins/](plugins/README.md) 下，例如 `plugins/TrayGroups/tray/test/`。这是独立 Git 仓库，管理器构建不依赖其存在。统一规范见 [docs/](docs/development.md)。

## 独立构建

Windows 和 Linux 使用同一份 `manager/`，需要 Rust 1.89 以上。工具链与 Cargo 缓存放在项目之外。构建只需要该目录和 Cargo.lock 锁定的依赖，不需要根工作区、业务源码、清单或工具库。

在仓库根目录执行。Windows 与 WSL 共用一份检出时，分别使用 `target/release/` 和 `target/linux/release/`，避免混用中间文件。

```powershell
cargo build --manifest-path manager/Cargo.toml --release --locked
.\target\release\plughelm.exe list
.\target\release\plughelm.exe serve
```

```sh
cargo build --manifest-path manager/Cargo.toml --target-dir target/linux --release --locked
./target/linux/release/plughelm list
```

根目录的 `.cargo/config.toml` 只约定构建输出位置。单独复制 `manager/` 构建时使用 Cargo 默认的本地 `target/`。运行编译好的程序不需要 Rust。

默认以可执行文件所在目录为数据根；长期使用请将程序复制到独立目录，或在命令前指定 `--root 已存在的目录`，避免清理构建产物时丢失配置。数据为 `plugins/<目录>/plugin.yml` 和 `config.yml`。新插件默认禁用。默认只用标准输入输出；可显式打开本机用户管理通道。业务插件与管理器之间的 v2 管道不授予管理权限。

详细分组与本地权限见[集合约定](docs/collections.md)。可选界面库见 [libs/ui](libs/ui/README.md)。

## 使用

- `list`：离线查看发现结果和历史配置。无任何插件和历史记录时输出 `[]`。要查看运行状态请在对应会话内查询。
- `request JSON`：支持 access 建立或撤销本地客户端权限。单次离线 list、status、config、preview、enable、disable、stage、commit。不会启动业务进程。写操作与常驻会话互斥。
- `serve --local`：同时接受已授权本机客户端；`daemon`：只接受本机客户端。启动前先通过 stdin 或离线 request 配置 access，见[授权说明](docs/collections.md)。
- `serve`：启动已启用的常驻项，逐行接收 JSON。下例在空目录可直接执行。通过 id 对应异步返回；对同一对象有顺序要求时，等上一条确认再发送下一条。exit 或输入结束时并行清理受管进程。

```json
{"id":1,"op":"list"}
{"id":2,"op":"refresh"}
{"id":3,"op":"exit"}
```

跨仓库职责：

| 部分 | 负责什么 | 不能做什么 |
| --- | --- | --- |
| Rust 插件管理器 | 发现插件，管理生命周期与状态，分发消息，统一提交配置 | 提供任何业务功能、窗口或业务默认值 |
| 通用功能封装 | 为插件提供可选、可独立使用的工具库 | 变成宿主服务、强制 SDK 或共享业务状态 |
| 插件扩展（TrayGroups） | 实现全部用户功能，管理自身资源、业务规则和界面 | 直接修改共享配置、引用宿主内部实现或控制其他插件进程 |

**判断归属的方法**：移除全部插件后，程序只能管理一个空的插件集合。此时仍能看到托盘、设置页，或仍在执行截图、恢复、检查更新等任务，就说明职责放错了。

例如，定时截图的间隔、文件名、双屏合成和定时器都属于截图插件。图片编码可以由插件选用通用工具库。管理器只知道某个插件提交了配置变更，不知道“截图间隔”是什么。

## 规范索引

- [协作与变更规则](AGENTS.md)：规定当前允许提交什么，以及如何判定架构违规。
- [架构边界](docs/architecture.md)：规定三部分的依赖方向、平台边界和配置所有权。
- [插件契约](docs/protocol.md)：规定清单、身份、通信要求和实现前必须确定的协议细节。
- [生命周期与恢复](docs/lifecycle.md)：区分启用、运行、按需唤醒、停止和故障清理。
- [配置事务](docs/configuration.md)：规定 YAML 所有权、离线修复、并发提交和生效确认。
- [能力与协作](docs/capabilities.md)：规定如何选择提供者、路由、订阅、降级和防止循环。
- [可选公共库](docs/libraries.md)：规定何时抽取、如何按需使用及独立验证。
- [开发规范](docs/development.md)：规定代码组织、精简目标、调试和测试范围。
- [开发顺序与交付](docs/roadmap.md)：列出阶段、退出条件、纯管理器及带插件发行包的首次使用规则。
- [验收条件](docs/acceptance.md)：规定什么证据才能证明独立性、隔离性和跨平台能力。


基础协议已实现常驻、按需和一次任务、直接调用、显式授权的插件反向请求及 YAML 管理（仅协议 v2）。事件订阅、空闲策略、独立异常恢复和正式发行组合仍未交付。新插件可选用 [peer 通信库](libs/peer/README.md)。详见[实现与测试](docs/base.md)。
