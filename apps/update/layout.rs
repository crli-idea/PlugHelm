use dialog_layout::{
    column, overlay, row, spacer,
    win32::{Widget::*, *},
};
fn main() -> Result<(), dialog_layout::Error> {
    let target = row(
        6,
        [
            field(EditableCombo, 10).grow(),
            button(11, "刷新").width(48),
        ],
    );
    let options = row(
        5,
        [
            label(0, "每").width(13),
            field(Number, 14).width(34),
            label(0, "小时检查（0 关闭）").width(103),
            widget(CheckBox, 15, "自动更新已安装的应用").grow(),
        ],
    );
    let manual = column(
        5,
        [
            row(5, [label(25, "地址").width(42), field(TextBox, 12).grow()]),
            row(5, [label(26, "公钥").width(42), field(TextBox, 13).grow()]),
        ],
    )
    .hidden();
    let source = overlay([column(5, [label(19, ""), label(27, "")]), manual]);
    let sources = group(
        0,
        "更新设置",
        column(
            6,
            [
                source,
                options,
                row(
                    5,
                    [
                        widget(CheckBox, 24, "自定义来源").grow(),
                        button(16, "保存设置").width(60),
                    ],
                ),
            ],
        ),
    );
    let actions = row(
        5,
        [
            button(20, "检查更新").width(62),
            button(21, "安装或更新").width(70),
            spacer(),
            button(22, "回滚").width(48),
            button(23, "卸载").width(48),
        ],
    );
    let footer = row(5, [spacer(), button(2, "关闭").width(50)]);
    let body = column(
        6,
        [
            label(0, "选择应用"),
            target,
            label(17, ""),
            sources,
            actions,
            field(Paragraph, 18).height(23).grow(),
            footer,
        ],
    )
    .padding(9);
    Dialog::new(101, "安装与更新 · PlugHelm", 372)
        .font("Microsoft YaHei UI", 9)
        .minimize()
        .emit_resizable(body)
}
