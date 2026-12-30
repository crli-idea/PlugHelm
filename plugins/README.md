# 外部 App 开发目录

本目录可选，仅供独立检出或目录联接。PlugHelm 不跟踪这些仓库，不扫描其源码，也不要求它们位于这里。清理和打包时不得跟随联接修改目标。各仓库自行维护源码、资源、构建和测试。

| 独立仓库 | 职责 |
| --- | --- |
| [TrayGroups](https://github.com/crli-idea/TrayGroups) | 桌面工具组合：其他软件的托盘图标管理、截图、壁纸等 |

[官方 App](../apps/README.md) 在主仓库的 `apps/`。两类 App 使用相同的[公开契约](../docs/protocol.md)和[开发规范](../docs/development.md)。
