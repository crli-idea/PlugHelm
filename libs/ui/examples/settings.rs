//! Standalone example. Run with --features win32-rc --example settings.
use dialog_layout::{
    column, row, spacer,
    win32::{Widget::*, *},
};

/// 演示如何组合表单控件并生成设置对话框资源。
fn main() -> Result<(), dialog_layout::Error> {
    let fields = form(
        48,
        [
            ("标题", field(TextBox, 10)),
            ("字体", field(ComboBox, 11)),
            ("字号", field(Number, 12)),
        ],
    );
    let content = column(
        6,
        [
            group(0, "文本格式", fields),
            widget(CheckBox, 13, "自动换行"),
            row(
                4,
                [
                    spacer(),
                    widget(DefaultButton, 1, "确定").width(50),
                    button(2, "取消").width(50),
                ],
            ),
        ],
    )
    .padding(6);
    print!("{}", Dialog::new(101, "编辑器选项", 230).render(content)?);
    Ok(())
}
