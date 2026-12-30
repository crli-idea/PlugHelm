use dialog_layout::{
    column, overlay, row, spacer, split,
    win32::{Widget::*, *},
};
fn main() -> Result<(), dialog_layout::Error> {
    let apps = column(
        5,
        [
            field(Report, 10).height(119).grow(),
            label(38, ""),
            row(
                3,
                [
                    button(35, "检查全部").grow(),
                    button(36, "更新选中").grow(),
                    button(37, "全部更新").grow(),
                ],
            ),
            row(
                4,
                [button(28, "添加来源…").grow(), button(11, "刷新").grow()],
            ),
        ],
    );
    let name = overlay([
        row(4, [label(17, "").grow(), field(Right, 30).width(64)]),
        row(
            4,
            [label(31, "应用 ID").width(35), field(TextBox, 29).grow()],
        )
        .hidden(),
    ]);
    let source = overlay([
        column(
            4,
            [
                row(4, [label(33, "来源").width(26), label(19, "").grow()]),
                row(4, [label(34, "签名").width(26), label(27, "").grow()]),
            ],
        ),
        column(
            4,
            [
                row(4, [label(25, "地址").width(26), field(TextBox, 12).grow()]),
                row(4, [label(26, "公钥").width(26), field(TextBox, 13).grow()]),
            ],
        )
        .hidden(),
    ]);
    let details = column(
        5,
        [
            group(
                0,
                "应用信息",
                column(
                    3,
                    [
                        name,
                        label(32, ""),
                        field(Paragraph, 18).height(21).grow(),
                        row(
                            4,
                            [
                                button(20, "检查更新").width(59),
                                button(21, "安装更新").width(59),
                                spacer(),
                            ],
                        ),
                    ],
                ),
            )
            .grow(),
            group(
                0,
                "更新设置",
                column(
                    4,
                    [
                        source,
                        row(
                            4,
                            [
                                widget(CheckBox, 24, "自定义来源").grow(),
                                widget(CheckBox, 15, "自动安装更新").grow(),
                            ],
                        ),
                        row(
                            3,
                            [
                                label(0, "每").width(12),
                                field(Number, 14).width(28),
                                label(0, "小时检查（0 关闭）").grow(),
                                button(16, "保存设置").width(52),
                            ],
                        ),
                    ],
                ),
            ),
            row(
                4,
                [
                    button(22, "回滚…").width(49),
                    button(23, "卸载…").width(49),
                    spacer(),
                    button(2, "关闭").width(49),
                ],
            ),
        ],
    );
    Dialog::new(101, "安装与更新 · PlugHelm", 426)
        .font("Microsoft YaHei UI", 9)
        .minimize()
        .emit_resizable(split(189, 6, apps, details).padding(6))
}
