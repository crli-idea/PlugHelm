# 验收口径

## 先验架构，再验功能

1. 使用 Python 3.11+、Rust 2024 工具链和 rust-analyzer、rust-src（rustup component add rust-analyzer rust-src）。先跑 `python -B core/test/boundaries.py` 和 `python -B core/test/test_boundaries.py`。再在 Windows Rust 构建环境运行 `python -B core/test/compiled.py` 和 `python -B core/test/modules.py`。任一失败即阻断验收。修改检查规则时必须有合法对照和能被拒绝的隔离反例。检查通过只证明覆盖的规则成立。
2. 对受影响 App 跑 `python -B core/test/review.py apps/control`（替换为实际目录）。跨 App 修改时把相关目录传给同一次检查，才能比较不同 App 的重复函数体。运行 `python -B core/test/review.py --budget` 单独核对 2,000 行总目标。逐项复核改动涉及的重复实现、依赖方向、UI 职责及规模。300 行和 40 行是审查触发值；超过时必须具体说明为何不能删除或复用、职责如何隔离，否则不通过。不能把 REVIEW 当作 PASS。未涉及的模块不要求陪跑。
3. 单独记录行为验证：先无界面业务，再按影响范围验证真实进程、界面绑定及退出清理。交付时列明架构结论、行为结论和未覆盖项。功能通过不能覆盖架构失败。

## 如何验证架构检查本身

- 查重时先按 `///` 说明找职责交集，并核对调用链和失败路径。review.py 另查相同函数体和连续相似片段；函数报告还会跨 Core、App、公共库对照。片段检查忽略注释并归一化部分标识符，保留字面量、字段及调用名，匹配连续 24 个词法单元或整体相同的 12–23 单元短函数。命中仅提示复核，未命中不代表没有同责实现。
- 补漏时先确认原检查放过了错误样例，再确认新检查以预期原因拒绝它，且合法对照仍通过。随后对真实源码重跑，两类结果分开记录。反例测试全部通过不代表生产代码合规。
- 例如：SDK 发送启停请求应通过，接管实例启停应拒绝；入口传入会话并打开窗口应通过，业务从窗口模块获取会话应拒绝。
- 静态检查覆盖本地清单和条件依赖，以及 UI 中直接导入文件、套接字和进程 API 的常见别名和分组写法；不能据此推断任意宏或重导出都已检查。编译检查遍历当前平台 Cargo 锁定的依赖图，并从 rustc 的 dep-info 核对每个库和可执行目标的实际 Rust 输入，包括宏引入的源码。modules.py 用 rust-analyzer 的 LSIF 索引把引用指向定义所在文件，沿依赖链检查业务反向引用界面，包括重导出别名；缺失 App 或 Core 源模块的索引也会阻断。检查只覆盖当前编译配置，不能证明其他平台、运行时动态调用和业务语义。人工复核入口、别名、生成代码和跨模块调用，确认状态由谁持有、谁负责释放。以精简为目标时，按相同口径计入所有受影响的 App、SDK 和公共库的净变化。

## 运行验证

- Core 在隔离目录、无 apps/、无外部仓库和无个人配置时独立构建并启动。
- 未知清单、缺失入口、平台不符、ABI 不符和重复 ID 都有可见状态，且不阻塞其他 App。
- 清单变更、重复或删除后刷新，检查直接动作、能力动作和查询均不可调用；恢复后再次刷新可用，暂停路由时退出仍执行清理。动作路由、能力唯一提供者、多提供者冲突、查询、停止、清理失败和重新启动分别用真实进程样例验证。
- Linux 使用 Docker 中的 Ubuntu 22.04 x64。容器内装好 Rust、C 编译器及 Python，设置临时 CARGO_TARGET_DIR；执行 cargo build --release --locked --manifest-path core/Cargo.toml 后，分别将构建出的 release 目录传给 core/test/native.py、context.py 和 lifecycle.py，并运行 core/test/empty_core.py 验证无插件独立启动。源码与测试产物分开，禁止在容器中挂载个人安装目录。
- Windows 与 Ubuntu 22.04 x64 分别构建；Windows 整套稳定空闲专用工作集按 PID 去重后不超过 100,000,000 字节。
- 发行端用 Python 3.11+ 和 PyYAML 运行 python -B release/test_tree.py。核对发行目录仅含一份 plugin.yml 和所有 ZIP，源码根清单未被覆盖，整包 SHA-256 与下载字节一致，改动一个字节后不匹配。检查单选叶子仍保留完整父路径。
- 更新 App 按 [验证命令](../apps/update/README.md) 验证停止目标、临时下载、解压前整包校验、包内容、原子替换、保留配置数据和失败回滚；这些测试不属于 Core 验收。
