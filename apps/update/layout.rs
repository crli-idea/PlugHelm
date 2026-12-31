use dialog_layout::{column, row, spacer, win32::{button, field, label, Dialog, Widget::*}};

fn main() -> Result<(), dialog_layout::Error> {
    let body = column(5, [
        row(4, [button(20, "检查更新").width(68), button(21, "更新选中").width(68), button(22, "卸载测试插件").width(82), spacer()]),
        field(List, 10).grow().height(150),
        row(3, [label(15, "就绪").grow(), button(2, "关闭").width(48)]),
    ]).padding(6);
    Dialog::new(101, "PlugHelm 更新", 360).font("Microsoft YaHei UI", 9).with_dpi_settings().compile_app(body)
}
