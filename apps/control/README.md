# 应用管理窗口

Windows 原生管理 App。第一次收到 show 或 settings 动作时创建窗口，关闭时隐藏，停止实例时销毁窗口和线程。

窗口只显示 Manager 返回的插件树、状态和动作。双击应用只调用该应用声明的 settings 动作；不读取或修改其他 App 的私有文件。多个提供者、缺失动作和运行失败会显示明确结果。

管理窗口自己的 DPI 覆盖保存在 data/window-dpi。它通过 ui.dpi.v1 查询默认值，查询是只读的。

独立测试：cargo build --release --locked，然后运行 python -B test/window.py <隔离二进制目录>。
