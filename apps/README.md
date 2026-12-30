# 官方 App

各个官方 App 自带源码、清单和测试。管理窗口、托盘入口和更新器在构建时各自嵌入 [P 图标](resources/icon.ico)，不需要安装图标文件。目录归属不决定安装、启用或授权。

| 目录 | App ID | 职责 |
| --- | --- | --- |
| [control/](control/README.md) | `plughelm.control` | 按需打开 Windows 原生管理窗口。支持嵌套分组展示、查询、运行检查与双击打开应用设置，不编辑组合 |
| [update/](update/README.md) | `plughelm.update` | Windows 原生设置页、按来源定时检查、签名验证、安装、更新、回滚和卸载；正常退出后切换 |
| [launcher/](launcher/README.md) | `plughelm.tray` | Windows 原生 App：提供平台托盘入口、菜单、按需打开管理窗口和退出 |
| `plughelm/` | 待定 | 规划中，尚未实现。纯组合，引用前三项；无执行入口、线程或常驻进程 |

平台托盘只管理自己的图标。其他软件图标的枚举、折叠、分组、原生点击转发和恢复属于 TrayGroups 的 `crli.tray-manager`。移除 TrayGroups 后，平台托盘仍可单独使用。缺少管理界面时，仅对应的打开操作不可用。

各 App 只依赖[公开契约](../docs/protocol.md)和自己选用的库。托盘按能力发现界面；更新操作和退出请求须经授权。替换管理界面或更新来源无需重编 Core。官方组合不自动启用成员，也不取代发行方的首次使用方案。

独立构建、移除和替换的验收见 [A01、A02、A23](../docs/acceptance.md)。

## 修改窗口布局

[管理窗口](control/layout.rs)、[托盘鼠标设置](launcher/layout.rs)和[安装与更新](update/layout.rs)使用可选的[布局工具](../libs/ui/README.md)。只修改对应的 `layout.rs`，保留同目录生成的 `layout.rc` 和 `layout_resize.rs`，不要手改坐标。从仓库根目录运行，单独修改一个 App 时只传它自己的路径：

~~~sh
python -B libs/ui/generate.py apps/control/layout.rs apps/launcher/layout.rs apps/update/layout.rs
python -B libs/ui/generate.py apps/control/layout.rs apps/launcher/layout.rs apps/update/layout.rs --check
~~~

正常构建直接编译本地资源和缩放适配代码。生成工具不进入运行时，也不替代各 App 的窗口消息处理和交互测试。

## 本地组合（Windows x64）

各目录独立运行 `cargo build --release --locked`。只需本 App 和 `apps/resources/icon.ico`，Core 和其他 App 都不是构建输入。目录名只用于整理。例如：

~~~text
plugins/
  PlugHelm/
    group.yml                    # name: PlugHelm
    control/app/                 # plugin.yml + plughelm_control.dll
    launcher/app/                # plugin.yml + plughelm_tray.dll
~~~

仅在隔离目录使用已核验、明确授权的本地构建。以下是开发组合的授权形状，不是默认配置；摘要须替换为对应文件的 SHA-256（小写）。每项都是可选的，无授权即不加载。应用动作按目标逐项授权，不自动授予新动作。

~~~yaml
enabled:
  plughelm.control:
    manifest: <清单摘要>
    module: <入口摘要>
    access: [list, probe, call]
    calls: [plughelm.tray/settings, plughelm.control/settings]
    bindings: {ui.dpi.v1: plughelm.tray}
  plughelm.tray:
    manifest: <清单摘要>
    module: <入口摘要>
    access: [list, call, exit]
    calls: [plughelm.tray/settings, plughelm.control/settings]
    bindings: {management.open.v1: plughelm.control}
~~~

Manager 和 Runtime 放在隔离目录根。显式启动独立会话 `plughelm.exe --run`；无退出能力时使用开发管道模式。点击 P 通过版本化能力调用所选提供者。切换提供者只需更换包、授权与绑定并重开会话。既不按文件名查找提供者，也不隐式授权。旧开发组合的鼠标配置在停机后整体放到入口 App 私有的 config.yml。只在发行组合中指定具体成员，不为尚未实现的 App 伪造条目。

## 可选界面默认值

`ui.dpi.v1` 是只读的显示偏好能力。提供者在自己的设置中保存默认值，并在清单中声明 `queries: [ui.dpi.v1]`。消费者声明 `uses: [ui.dpi.v1]`、`access: [call]`，经授权绑定后以实例操作 9 查询 `@ui.dpi.v1`。结果是十进制 UTF-8：0 表示跟随系统，48–960 表示固定 DPI。没有参数、没有修改权限。无需指定提供方的实现或路径。

普通窗口默认继承，不要求独立设置或本地偏好文件。显式跟随系统或单独固定具有更高优先级。显示、重新激活时重新查询；无授权、查询失败或返回值无效时使用系统 DPI，不改动本地覆盖。未接入的独立 App 不受影响。使用[只读查询契约](../docs/protocol.md#可选只读查询实例上下文-v1)；更新前需先核验清单、绑定和摘要。
