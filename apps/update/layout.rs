use dialog_layout::{
    column, row, spacer,
    win32::{Widget::*, *},
};
/// The business model supplies tree rows and actions to the two native pages.
fn main() -> Result<(), dialog_layout::Error> {
    let content = column(
        5,
        [
            row(
                4,
                [
                    label(19, "GitHub").width(40),
                    field(TextBox, 12).grow(),
                    label(20, "目录名").width(40),
                    field(TextBox, 13).width(88),
                ],
            ),
            field(Tree, 11).height(166),
            row(
                4,
                [
                    button(14, "检查更新").width(56),
                    button(15, "全选 / 清空").width(62),
                    spacer(),
                    button(16, "更新选中").width(56),
                    button(17, "全部更新").width(56),
                    button(18, "卸载").width(44),
                ],
            ),
        ],
    );
    let body = column(
        5,
        [
            tabs(10, content),
            row(
                4,
                [
                    field(Paragraph, 21).grow().height(24),
                    button(2, "关闭").width(52),
                ],
            ),
        ],
    )
    .padding(6);
    Dialog::new(101, "安装与更新", 368)
        .font("Microsoft YaHei UI", 9)
        .compile_window(
            body,
            WindowResources {
                icon: include_bytes!("../resources/icon.ico"),
                assembly: "PlugHelm.Update",
                version: [0, 1, 0, 0],
                per_monitor: true,
                extra_dialogs: "",
            },
        )
}
