# 应用管理窗口

Windows 原生管理 App。第一次收到 show 或 settings 动作时创建窗口，关闭时隐藏，停止实例时销毁窗口和线程。

窗口通过公开 LIST 显示插件树、状态和动作。停止成功显示“已停止”，清理失败显示“停止失败，已隔离，请重启会话”。只有 ready 项可以调用动作。双击应用只调用该应用声明的 settings 动作；不读取或修改其他 App 的私有文件。多个提供者、缺失动作和运行失败会显示明确结果。

管理窗口自己的 DPI 覆盖保存在 data/window-dpi。它通过 ui.dpi.v1 查询默认值，查询是只读的。

`logic/session.rs` 解释列表、状态和动作顺序。`src/tree.rs` 维护树节点、展开和选择；`src/view.rs` 绑定详情、按钮和结果，忙碌状态来自窗口任务。布局、树重建和详情分支分别服务不同控件，公共窗口库不解释分组或动作。

独立测试：cargo build --release --locked，然后运行 python -B test/window.py <隔离二进制目录>。
