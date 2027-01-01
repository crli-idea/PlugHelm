# dialog-layout

用 Rust 组合表单、网格和按钮栏，生成 Windows 原生对话框资源。默认布局只依赖 Rust 标准库，不需要宿主或消息循环。生成 Windows 资源时通过 Cargo 引用同仓库的 libs/storage，只有启用窗口独立 DPI 时才将其文件替换实现嵌入适配器。默认只计算布局；`win32-rc` 特性提供 Windows 资源输出。Windows 和 Linux 都能生成资源，窗口运行在 Windows。

## 在 Windows 原生 App 中直接使用

[最小可运行测试](examples/native-app/)展示 Cargo 构建入口。把 dialog-layout 作为启用 win32-rc 的构建依赖，外部仓库使用固定 Git rev 和 Cargo.lock。窗口布局脚本调用 Dialog::compile_app，在 Cargo OUT_DIR 生成并编译资源及缩放代码。消费方只维护布局、消息处理和业务代码，无需提交生成物、复制窗口库或安装 Python。Windows 目标需要 rc.exe 或 windres（可用 WINDRES 指定路径）和[样例中的 windows-sys 特性](examples/native-app/Cargo.toml)。默认布局功能不执行资源编译。

~~~rust
pub mod ui {
    include!(concat!(env!("OUT_DIR"), "/dialog.rs"));
}
~~~

生成的窗口代码只处理窗口，不持有运行器会话，也不提供 `ui::entry`。升级此库的 App 需要在自己的入口接收 v1 上下文并传给业务。需要继承缩放时，在消息循环收到 `ui::REFRESH_DPI` 后由应用查询当前默认值，调用 `dialog.set_default_dpi(value)`，无法获取时传 `None`。保留消息号 `WM_APP + 0x7e` 和 `WM_APP + 0x7f`。

创建窗口前用 ui::Dialog::new，窗口过程转交未处理消息给 ui::standard，消息泵调用 ui::input。GWLP_USERDATA 由缩放逻辑占用。应用在 UI 线程收到 DISMISS 时隐藏窗口，停止时由相同线程释放 Dialog。创建失败返回错误，不保留窗口或主题上下文。每个构建脚本只调用一次 compile_app；多个窗口和自定义资源仍可用下方的独立生成方式。

~~~powershell
cargo test --manifest-path libs/ui/examples/native-app/Cargo.toml --locked
~~~

## 可选窗口线程

`compile_app` 生成的对话框已提供 `ui::window_thread`，直接使用即可。自定义资源的 compile_window 也生成相同的 dialog.rs；只用线程工具时可单独引入：

~~~rust
pub mod window_thread {
    include!(concat!(env!("OUT_DIR"), "/window_thread.rs"));
}
~~~

`create_dialog` 加载调用方 DLL 内的对话框资源和可选图标。open_form 对已显示的窗口只激活，保留编辑状态；隐藏或未创建时先运行准备回调，成功后由调用方填充并显示。附属设置窗口可用 `form_message` 处理关闭、取消和确认，确认只通知所有者，是否保存由 App 决定。布局的 `form_buttons` 接收重置按钮编号及三项文案。

自管窗口和库创建的对话框都可用 `window_thread::Controls(hwnd)` 设置子控件文字、可见性和可用性；调用方负责窗口生命周期。`mouse_point` 将消息中的有符号坐标还原成 POINT，不判断点击目标。控件编号、可用条件及点击逻辑由 App 决定。

托盘用 `WindowThread::spawn`，按需显示的窗口用 `WindowThread::show` 复用同一个线程。创建成功后调用 `pump` 通知就绪，回调返回 true 表示已处理。保留 `WM_APP + 0x7d` 给关闭通知。窗口的普通关闭行为由 App 决定；停止时从其他线程调用 `close` 并等待窗口线程退出。单次后台操作可用 `Task`，完成时通知窗口，取结果或释放任务时等待线程结束。Task::launch 成功后才更新控件提示，Task::finish 将工作线程异常映射到调用方的错误类型。先取消业务操作，再释放任务和窗口。库不接收 Runtime 会话，不解释 App 动作。

## 已有窗口过程的应用

将包的 `build` 设为 `"layout.rs"`，并把启用 `win32-rc` 的 dialog-layout 放入 `[build-dependencies]`。自己管理窗口过程和消息循环时，用 `Dialog::compile_window(body, WindowResources { ... })`，由调用方传入图标字节、程序集标识、四段版本号、是否声明 PerMonitorV2 和附加对话框（`Dialog::render` 的返回值或空字符串）。图标使用资源 1，manifest 使用资源 2。缩放模块写为：

~~~rust
mod resize {
    include!(concat!(env!("OUT_DIR"), "/resize.rs"));
}
~~~

Cargo 构建目录中生成全部资源。不再运行 Python 或在源码中保存生成文件。已有 `compile_app` 的窗口和消息适配接口不变。

## 从一个独立窗口开始

从仓库的 libs/ui 目录运行，或保留 libs/ui 与 libs/storage 的相对位置复制源码。在 libs/ui 下用支持 Rust 2024 的 Cargo 和 rustc 执行：

~~~sh
cargo run --frozen --features win32-rc --example settings
~~~

[完整示例](examples/settings.rs)输出一个编辑器选项窗口的 `DIALOGEX` 定义。这个程序只生成资源，不打开窗口。声明一个带分组的表单只需要：

~~~rust
use dialog_layout::win32::{Widget::*, *};

fn main() -> Result<(), dialog_layout::Error> {
    let fields = form(48, [("标题", field(TextBox, 10)), ("字体", field(ComboBox, 11))]);
    let body = group(0, "文本格式", fields).padding(6);
    print!("{}", Dialog::new(101, "编辑器选项", 230).render(body)?);
    Ok(())
}
~~~

把上述程序保存为使用方的 `layout.rs`。用可选的 Python 3 工具执行它，生成相邻的 `layout.rc`。只执行可信源码；文件名相同的旧资源会被替换。`--check` 只校验，资源缺失或内容过期时退出码非零。

~~~sh
python -B generate.py path/to/layout.rs
python -B generate.py path/to/layout.rs --check
~~~

在应用自己的资源入口中包含它，用 `windres -c 65001 -O coff app.rc app.o` 或 Windows SDK 的 `rc.exe /c65001 app.rc` 编译，链接进应用。图标和 manifest 由应用提供。保留生成文件后，正常构建无需布局工具。

~~~rc
#include <windows.h>
#include <commctrl.h>
#include "layout.rc"
~~~

也可以将此目录作为独立工具项目的本地依赖，直接调用 `Dialog::render`，自行写入 UTF-8 文本。路径指向随工具分发的副本，无需检出其他仓库：

~~~toml
[dependencies]
dialog-layout = { path = "vendor/ui", features = ["win32-rc"] }
~~~

## 布局和交互

- `Node<T>::layout(width)` 返回计算出的高度和每个值对应的 `Rect`。固定宽度、自下而上测量最小尺寸。Windows 输出使用对话框单位，不是像素。布局不测量文本字宽。静态资源不会在运行时自动重排，拖动窗口需启用下面的缩放适配。
- `row`、`column` 按顺序排放，`grow()` 平分主轴余量，`spacer()` 占用剩余空间。`grid` 按列数均分格子，`split` 为左侧设置宽度，`form` 对齐标签列。`padding` 设置四边留白。
- `group` 和 `tabs` 在子控件之后输出边框。`overlay` 的各层共用矩形，`hidden()` 只指定初始隐藏。应用负责切换页面、填充内容、处理按键和消息、创建及释放窗口。`Label` 用省略号，`Paragraph` 可换行，需自行留足高度。
- 对话框及交互控件编号为 1 到 65534，同一窗口内的控件编号不可重复。静态文本和组框可用 0 表示匿名。下拉框按收起高度参与排版，资源为展开列表预留高度。
- 空容器、零列网格、空间不足、尺寸溢出、非法文本和无效编号会返回 `Error`，不返回半份资源。文本框、列表等控件的值由应用在创建后填入。

## 可选：拖动和缩放（Windows x64）

把上例最后的 `print!` 和 `Ok(())` 换成 `Dialog::new(101, "编辑器选项", 230).emit_resizable(body)`。用 `generate.py` 同步生成 `layout.rc` 和 `layout_resize.rs`。不用 Python 时可直接调用 `resizable(body)` 获取两段字符串。生成的 Rust 文件包含坐标变化表和[通用窗口适配代码](native/resize.rs)，由应用编译，不能手改。静态资源方式不需要这段代码。

运行期使用 `windows-sys` 0.61 的 `Win32_Foundation`、`Win32_Graphics_Gdi`、`Win32_UI_HiDpi`、`Win32_UI_Input_KeyboardAndMouse` 和 `Win32_UI_WindowsAndMessaging` 特性。适配器依赖窗口线程开启 Per Monitor V2，按以下顺序接入：

1. 在 `src/lib.rs` 中声明 `#[path = "../layout_resize.rs"] mod resize;`。适配器独占此对话框的 `GWLP_USERDATA`，请勿复用该槽位。
2. 从 `WM_INITDIALOG` 到 `WM_NCDESTROY`，在对话框过程开头调用 `if unsafe { resize::handle(h, msg, w, l) } { return 1; }`。必须使用该窗口的原始参数。销毁时由适配器释放自己创建的字体。
3. 在窗口线程的 `IsDialogMessageW` 之前调用 `if unsafe { resize::input(h, &msg) } { continue; }`，让焦点位于子控件时 Ctrl+滚轮、Ctrl+加减键和 Ctrl+0 仍交给对话框。

默认只继承应用提供的缩放值。自行管理消息的应用在 resize::needs_default(msg, w) 为真时查询一次当前默认值，并交给 resize::set_default(h, value)。未绑定或返回值无效时跟随系统，不读写单窗口状态，不需要下拉框。只有确实需要单独设置的布局才在 emit_resizable 前加 .with_dpi_settings()，并自行提供设置入口。启用后，应用创建对话框后调用 `resize::remember_dpi(h, path)` 传入窗口私有状态路径，调用 `resize::set_default(h, value)` 提供当前默认值（缺失或 0 表示系统）。每次打开设置页调用 `resize::begin_dpi(h, combo)` 填充下拉框；仅确认时调用 `resize::save_dpi(h, combo)` 并处理错误。以上接口均在窗口线程调用。`h` 为实际应用缩放的目标窗口，`combo` 为下拉框 HWND，可以来自同线程的独立设置窗口。已有调用方重新生成适配器时须将原先的控件编号改为 `GetDlgItem(设置窗口, 编号)` 返回的句柄。继承使用默认值；显式跟随系统和单独固定的值优先。状态文件缺失或 -1 时继承，0 为跟随系统，48–960 为固定 DPI。状态异常会禁用该控件。库不定位其他窗口的设置、不发起跨应用请求、不修改系统设置。

窗口以声明尺寸为当前缩放下的最小值。栈的 `grow()` 决定额外空间的分配，未标记的子项保持原尺寸。适配器根据两组排版结果计算各边的伸缩比例，均分时会有像素取整。缩放从 80% 到 180%，每档 10%，受显示器工作区限制。比例按窗口保存在内存中，独立于系统 DPI。匿名文本与组框会从 65534 向下分配内部编号，发生冲突时生成失败。

## 独立检查

~~~sh
cargo test --frozen --no-default-features
cargo test --frozen --all-features
cargo clippy --frozen --all-targets --all-features -- -D warnings
~~~

## 多个独立窗口共用生成代码

可编辑下拉框 EditableCombo、单选报表 Report 和位图 Bitmap 分别生成 Windows 原生控件。资源的控件 ID 和业务消息由使用方定义。生成多个布局时可加 --shared-adapter <相对输出文件.rs>，同一组布局须选用相同的 DPI 模式。每个窗口只保留布局表，公共缩放适配器只输出一次。和默认自包含模式一样，使用方保留生成文件即可独立构建。使用同一组参数加 --check 校验。开发工具不会给 Runtime 增加依赖。用 cargo test --manifest-path libs/ui/Cargo.toml --all-features 验证生成语义。

在空页签控件上调用 Controls(hwnd).tabs(id, &["第一页", "第二页"]) 初始化标题，当前页和业务处理由调用方保存。分别用 control 和 update 的窗口测试验证。
