# 插件开发目录

| 独立仓库 | 内容 |
| --- | --- |
| [ICTP2P](https://github.com/crli-idea/ICTP2P) | 用户态组网、本地 Web 面板 |
| [TrayGroups](https://github.com/crli-idea/TrayGroups) | Windows 托盘、截图、壁纸、SSHFS 及其测试 |

按需在 PlugHelm 仓库根执行：

```sh
git clone https://github.com/crli-idea/TrayGroups.git plugins/TrayGroups
```

已有检出可用系统目录联接或符号链接，二者选其一。提交插件变更时在插件仓库内操作。此目录仅用于开发，插件仓库不由 PlugHelm 跟踪。

示例：`plugins/TrayGroups/tray/test/` 是托盘测试。部署时将托盘清单和程序放入独立数据目录的 `plugins/tray/`。参见[开发规范](../docs/development.md)。
