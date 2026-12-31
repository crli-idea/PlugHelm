# 源码职责索引

- core/manager：发现清单、启动 Runtime、转发会话请求。
- core/runtime：原生入口加载、路由、Context、停止和清理。
- core/protocol：公开帧协议、清单解析和 Package 模型。
- core/test：通用 C 样例的隔离行为测试。
- apps/control：独立管理窗口 App。
- apps/launcher：独立托盘入口 App。
- apps/update：独立更新 App 和唯一的短生命周期 update-helper。
- libs/ui：可选原生 UI 辅助库。
- release：发行组合、哈希清单和打包脚本，不参与 Core 运行。

插件 ID 是身份和路由键，不是权限键。业务 App 的源码和配置不应被 Core 读取。
