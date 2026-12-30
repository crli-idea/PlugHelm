# PlugHelm

PlugHelm 是面向 Windows 和 Linux 的轻量、可组合的本地应用平台。**开发者写好一个小功能，用户就能把它和其他功能组合成自己需要的软件。**

例如，把定时截图和文件同步加入「科研办公」，再把同一个文件同步实例加入「远程办公」。结束科研办公时，截图停止，远程办公需要的同步仍在运行。

设计目标是让开发者仅凭公开契约就能交付一个 App，让用户在管理界面里选功能、确认权限、保存组合，无需手改配置或管理进程。具体见[验收场景 A25、A26](docs/acceptance.md#必须通过的场景)。

**当前进度：空 Core 通过 [A01 验收](docs/roadmap.md#验收记录)。** Windows 可通过[系统托盘开发版](apps/launcher/README.md)按需打开[原生管理窗口](apps/control/README.md)，查看应用和调用授权动作。共享 Runtime 已接入[原生常驻子集 v1](docs/protocol.md#原生常驻子集-v1)，仅供可信本地组合验证。[安装与更新](apps/update/README.md)可在同一 Runtime 中停止、替换和重新启动已授权目标；平台自升级需正常退出，尚不支持完整动态撤权。以下目录包含后续规划。

Windows 桌面联调：在明确授权的[隔离组合](apps/README.md)中运行 `plughelm.exe --run`。托盘入口和管理窗口都由共享 Runtime 作为普通原生 App 加载。默认单击 P 请求管理视图，右键显示授权菜单；Shift + 右键始终可打开菜单。关窗仅隐藏视图，退出会话才结束后台任务。没有授权清单时不会生成托盘。

## 添加第三方插件

普通插件直接使用 GitHub Release 的 ZIP：根目录放 plugin.yml 和入口 DLL。无需制作索引或密钥。打开「安装与更新 → 添加插件」，粘贴仓库链接或本地目录，点击「读取仓库」，选择一个 ZIP，点击「下载安装」。下载后核对 SHA-256，安装后复核落盘文件。新插件默认禁用，无需预填 ID、路径或哈希。见[开发规范](docs/development.md#发布普通插件)。

## Windows 发行包

- 基础包：下载 PlugHelm-vX.Y.Z-windows-x64.zip，解压到新目录，双击 Start.cmd，核对授权后选择 Y。包含三个官方应用及独立组装工具。通过托盘 P 打开管理界面。
- 自选组合：将可信的 [PlugHelm-Desktop.yml](release/collections/PlugHelm-Desktop.yml) 或 [PlugHelm-Base.yml](release/collections/PlugHelm-Base.yml) 拖到基础包内的 compose.exe 上。程序在 YAML 旁创建同名新目录。打开新目录里的 Start.cmd，并核对首次启动授权。也可以自己编写组合，见[组装说明](apps/update/README.md)。清单中的来源、公钥和权限均属于信任决策，不使用来历不明的组合。
- 单独下载：PlugHelm-Core-windows-x64.zip 仅含 Manager 和 Runtime。以应用 ID 命名的 ZIP 每个只含一个 App 和签名。index.json 供更新器读取，不需要手动下载。
- 更新：按[开发规范](docs/development.md#插件开发与更新)，插件开发和更新不得要求手工预授权。当前 v1 对已启用插件仍有静态目标和版本限制，见[安装与更新](apps/update/README.md)。该限制尚未消除。

以下仅适用于官方签名发行，不是第三方插件要求。发布者以 build-vX.Y.Z 标签触发 Windows 候选构建；核对 ZIP 后，在本仓库根目录运行 `python -B release/sign.py <候选ZIP>` 对候选离线签名，将输出作为同一提交的 vX.Y.Z 附注标签正文。工作流验证候选和每个签名才发布。首次建钥使用 --init；密钥受 Windows 当前用户 DPAPI 保护，需保留用户配置文件和签名密钥备份，私钥不得进入代码库或发行包。

## 构建和体验

安装 Rust 工具链后，在仓库根目录运行：

```sh
cargo build --manifest-path core/Cargo.toml --release --frozen
python core/test/empty_core.py
```

Linux 可将 `python` 换成 `python3`。Core 使用独立 Cargo 清单和锁文件，两个程序输出到 `core/target/release/`。它们通过[本机管道](docs/protocol.md#空平台会话-v1)通信，双击不会打开窗口。这里的 Python 只用于[独立验收](core/test/empty_core.py)，会在临时目录重新构建、查询和关闭真实进程，并注入故障。无需安装 App 或提供个人配置。

## 仓库布局

| 目录 | 用途 |
| --- | --- |
| [core/](core/) | 独立平台核心：`manager/` 管理会话和运行意图，`runtime/` 加载应用，`protocol/` 定义通信与发现规则。 |
| [core/test/](core/test/) | Core 独立构建、通信、权限、实例启停和架构边界的通用测试。 |
| [apps/](apps/README.md) | 三个独立官方应用：`launcher/` 托盘入口、`control/` 管理窗口、`update/` 安装与更新。各自带测试。 |
| [apps/resources/](apps/resources/) | 官方应用编译时共用的 P 图标。 |
| [plugins/](plugins/README.md) | 外部仓库的可选开发入口。源码归各自仓库，与安装目录分开。 |
| [libs/](libs/ui/README.md) | 可选公共库。目前仅有 `ui/`，布局逻辑在 `src/`，Windows 窗口和缩放模板在 `native/`。 |
| [docs/](docs/) | 架构、协议、开发和验收规范。`history/` 仅供追溯。 |
| [release/](release/) | 发行组合、打包、签名、升级维护工具和发布说明。 |
| [.github/](.github/workflows/) | GitHub Actions 发布工作流。 |

根目录的 `README.md` 是使用和开发入口，`AGENTS.md` 是协作规范，`.gitignore` 和 `.gitattributes` 管理版本控制。构建缓存和临时测试目录不属于源码。

官方 App 与 Core 同库维护，便于一起评审契约和使用场景。各自独立构建、版本管理和更新。只取 `core/` 并移除其中的 `test/` 后也应能构建并运行空平台；只有发行组合可以选择预装哪些 App。

## 规范索引

- [项目约束](AGENTS.md) · [架构边界](docs/architecture.md) · [应用组合](docs/collections.md)
- [公开契约](docs/protocol.md) · [生命周期与恢复](docs/lifecycle.md) · [配置事务](docs/configuration.md) · [能力与协作](docs/capabilities.md)
- [可选公共库](docs/libraries.md) · [开发规范](docs/development.md) · [阶段与交付](docs/roadmap.md) · [验收条件](docs/acceptance.md)

[历史资料：Base v2](docs/history/base.md)仅供追溯。
