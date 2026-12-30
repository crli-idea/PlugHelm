use dialog_layout::{
    column, grid, overlay, row, spacer,
    win32::{Widget::*, *},
};

fn main() -> Result<(), dialog_layout::Error> {
    let info = group(
        11,
        "应用信息",
        column(
            4,
            [
                row(2, [label(13, "").grow(), field(Right, 18).width(68)]),
                row(2, [label(14, "").grow(), field(Right, 16).width(65)]),
            ],
        ),
    );
    let actions = group(
        12,
        "应用操作",
        grid(2, 4, (100..106).map(|id| button(id, ""))),
    );
    let details = column(4, [info, actions]);
    let pages = overlay([
        row(
            6,
            [field(Tree, 10).width(112).grow(), details.width(194).grow()],
        ),
        field(List, 30).hidden(),
    ]);
    let footer = row(
        5,
        [
            label(15, "正在读取应用…").grow(),
            overlay([
                button(23, "下一页").hidden(),
                button(31, "清空记录").hidden(),
            ])
            .width(60),
        ],
    );
    let tools = row(
        4,
        [
            button(20, "刷新 (F5)").width(55),
            button(21, "应用目录").width(55),
            button(22, "运行检查").width(55),
            spacer(),
            button(25, "关于").width(49),
            button(2, "关闭").width(50),
        ],
    );
    let body = column(
        5,
        [tabs(24, column(4, [pages.grow(), footer])).grow(), tools],
    )
    .padding(6);
    let settings = column(
        6,
        [
            group(
                0,
                "界面缩放",
                column(
                    5,
                    [
                        form(46, [("窗口 DPI", field(ComboBox, 41))]),
                        field(Paragraph, 42).height(22),
                    ],
                ),
            ),
            label(0, "Ctrl + 滚轮调整大小，Ctrl + 0 恢复默认缩放。"),
            row(
                5,
                [
                    button(43, "恢复默认").width(56),
                    spacer(),
                    widget(DefaultButton, 1, "确定").width(49),
                    button(2, "取消").width(49),
                ],
            ),
        ],
    )
    .padding(6);
    let extra = Dialog::new(102, "管理窗口设置", 236)
        .font("Microsoft YaHei UI", 9)
        .render(settings)?;
    Dialog::new(101, "PlugHelm", 338)
        .minimize()
        .font("Microsoft YaHei UI", 9)
        .with_dpi_settings()
        .compile_window(
            body,
            WindowResources {
                icon: include_bytes!("../resources/icon.ico"),
                assembly: "PlugHelm.Control",
                version: [0, 2, 0, 0],
                per_monitor: true,
                extra_dialogs: &extra,
            },
        )
}
