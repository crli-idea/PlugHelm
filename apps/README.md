# 官方 App

control 和 launcher 是独立构建的官方 App，仅依赖公开协议和自己选择的库。移除其中一个不会改变 Core 的编译或启动。

update 也是独立 App。它拥有自己的 temp、data 和日志，负责更新计划、停止等待、备份、替换和回滚；Core 不负责下载或安装。

运行目录包含 Manager、Runtime、plugins/ 分组以及每个 App 的 plugin.yml 和入口库。不需要额外校验表或平台权限配置。每个 App 的业务配置、数据和日志留在自己的插件目录。
