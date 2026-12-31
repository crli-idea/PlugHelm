use dialog_layout::win32::{Dialog, button};

/// 为原生窗口示例编译对话框及布局适配代码。
fn main() -> Result<(), dialog_layout::Error> {
    Dialog::new(101, "Sample", 120).compile_app(button(2, "Close").padding(6))
}
