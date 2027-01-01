# 官方 App

control、launcher 和 [update](update/README.md) 是独立构建的官方 App，仅依赖公开协议和自己选择的库。移除其中一个不会改变 Core 的编译或启动。

运行目录包含 Manager、Runtime、程序树 plugins/ 与唯一的本地清单 data/plugin.yml。不需要额外校验表或平台权限配置。每个 App 的业务配置、数据和日志留在各自的 data/ 子目录。
