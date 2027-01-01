# PlugHelm

PlugHelm 是轻量 Rust 插件运行平台。Manager 从 data/plugin.yml 读取本地应用树，共享 Runtime 加载原生入口、分派动作并清理实例；App 只负责自己的业务、窗口、配置、数据和日志。

plugins/ 只存程序和只读资源，data/ 下相同路径存放配置和个人文件。全新安装解压便携包，已有环境通过“安装与更新”选择操作，不要覆盖 data/plugin.yml。Core 不读取或生成额外校验表，也不维护访问控制表。加载前会重新读取清单和入口文件，缺失、平台不符、ABI 不符或声明变化会使本次加载失败。

运行目录包含 plughelm.exe、plughelm-runtime.exe 、plugins/ 和 data/。双击 `plughelm.exe` 即可启动所有有效 App 并在后台常驻；没有有效 App 时正常退出。自动化控制使用 `plughelm.exe --stdio`。管理入口通过公开能力 management.open.v1 发现，不写死某个 App 名称。

开发入口：[架构优先](AGENTS.md) · [职责边界](docs/architecture.md) · [开发规范](docs/development.md) · [插件发行规范](docs/plugin-release.md) · [插件树和发行清单](docs/collections.md) · [验收顺序与命令](docs/acceptance.md)。

Core 独立验证：python -B core/test/empty_core.py、cargo build --release --locked --manifest-path core/Cargo.toml。
