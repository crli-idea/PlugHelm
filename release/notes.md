# PlugHelm · v0.7.14 · Windows x64 / Linux x86_64

本版本包含以下改动`n`n- Update 使用 ureq 替代 reqwest，减少 38 个依赖包。`n- Linux Core 与 Windows Release 并行构建。`n- Linux ZIP 生成使用兼容 Ubuntu 22.04 的 SHA-256 写法。`n- 发布规范固定 plugin.yml、平台架构包、整包 SHA-256 和发布前检查。`n`n本版本同时发布 Windows x64 Core 和 Linux x86_64 Core。更新器根据当前 `platform + arch` 选择对应的 Core 包；不匹配当前平台的插件不会启动。

Core 现在会把会话诊断写入 `data/logs/plughelm.log`，包括 Runtime 启动、握手、插件加载失败、管道断开、超时和清理失败。遇到“启动失败或已断开”时，退出程序后复制这个文件即可排查。

Linux Core 包包含 `plughelm` 和 `plughelm-runtime`，可用于 Ubuntu 22.04 x86_64 或 NAS Docker 部署。Windows 和 Linux 包分别计算整个 ZIP 的 SHA-256，更新器先校验 ZIP 再替换文件。