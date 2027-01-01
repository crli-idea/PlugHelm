# PlugHelm · v0.6.0 · Windows x64 / Linux Docker

完整便携包供全新目录运行：解压后打开 plughelm.exe。含应用管理、托盘入口和安装与更新。已选应用在 data/plugin.yml，程序在 plugins/，个人设置和资源在 data/。请勿用便携包覆盖已有数据。

Release 附件 plugin.yml 是递归展开的总清单，包含各节点独立版本、相对路径和整包 SHA-256。独立更新某个插件只替换相应子树；整组更新按组包替换，可能包含旧版子插件或移除成员。

本版为可运行节点加入显式 platform、arch、abi 校验，并提供 `docker/core-linux.Dockerfile` 和 NAS 部署说明。更新器从最新 Release 的 `latest/download` 地址读取附件，不调用 GitHub API。
