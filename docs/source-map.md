# 源码职责索引

- core/manager：发现清单、启动 Runtime、转发会话请求。
- core/runtime：main.rs 加载原生入口并处理会话；instances.rs 维护实例状态和清理结果；router.rs 解析调用、选择目标并校验 Context。
- core/contract：Core 和 App 可共用的纯数据契约，独立于 Manager、Runtime 和可选库。
- apps/update：logic/ 负责查询、计划和事务，src/ 持有原生窗口，bin/ 中的辅助程序仅在替换宿主或自身时运行。
- core/protocol：公开帧协议、清单解析和 Package 模型。
- core/test：通用 C 样例的隔离行为测试；boundaries.py 检查源码和清单，compiled.py 核对构建依赖和编译输入，modules.py 检查跨模块符号引用，functions.py 复用该索引与 review.py 的函数范围生成[函数报告](development.md)。
- apps/control：独立管理窗口 App。
- apps/launcher：独立托盘入口 App。
- libs/sdk：可选 v1 调用端，解码 ABI 参数、封装请求缓冲区和返回码，不保存实例状态。
- libs/app：可选的 Rust App 入口适配器和只读 LIST 数据模型；实例槽和具体动作由各 DLL 提供。
- libs/storage：可选的单文件替换工具，供托盘配置和窗口缩放偏好复用。
- libs/ui：可选原生 UI 辅助库，native/window_thread.rs 负责窗口线程、消息泵和后台任务回收。
- release：发行组合、哈希清单和打包脚本，不参与 Core 运行。

插件 ID 是身份和路由键，不是权限键。业务 App 的源码和配置不应被 Core 读取。
