#[path = "src/controls.rs"]
mod controls;
use controls::*;
use dialog_layout::{
    column, row, spacer,
    win32::{Dialog, Widget::*, button, field, label, widget},
};

/// 构造来源输入、版本列表及更新操作区的布局。
fn body() -> dialog_layout::win32::Layout {
    column(
        5,
        [
            row(
                4,
                [
                    label(0, "GitHub 仓库").width(52),
                    field(TextBox, 11).grow(),
                    button(SEARCH as u16, "查找插件").width(60),
                ],
            ),
            row(
                4,
                [
                    button(INSTALLED as u16, "已安装").width(52),
                    button(CHECK as u16, "检查更新").width(62),
                    spacer(),
                    widget(CheckBox, 12, "包括预发布版").width(78),
                ],
            ),
            field(List, 10).grow().height(124),
            field(Paragraph, 15).height(26),
            row(
                4,
                [
                    button(INSTALL as u16, "安装选中").width(56),
                    button(UPDATE as u16, "更新选中").width(56),
                    button(ALL as u16, "全部更新").width(56),
                    button(REMOVE as u16, "卸载选中").width(56),
                    spacer(),
                    button(2, "关闭").width(48),
                ],
            ),
        ],
    )
    .padding(7)
}

/// 编译更新窗口资源和缩放适配代码。
fn main() -> Result<(), dialog_layout::Error> {
    println!("cargo:rerun-if-changed=src/controls.rs");
    println!("cargo:rerun-if-changed=layout.rs");
    Dialog::new(101, "PlugHelm 更新", 330)
        .font("Microsoft YaHei UI", 9)
        .compile_app(body())
}
