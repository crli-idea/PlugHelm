use dialog_layout::{
    column, overlay, row, spacer,
    win32::{Widget::*, *},
};

fn main() -> Result<(), dialog_layout::Error> {
    let gestures = group(
        0,
        "托盘图标操作",
        form(
            46,
            [
                ("左键单击", field(ComboBox, 40)),
                ("左键双击", field(ComboBox, 41)),
                ("右键单击", field(ComboBox, 42)),
            ],
        ),
    );
    let delay = row(
        6,
        [
            field(Number, 44).width(36),
            label(0, "毫秒（0 跟随系统）").grow(),
        ],
    );
    let timing = group(0, "双击判定", form(46, [("等待间隔", delay)]));
    let display = group(
        0,
        "界面缩放",
        column(
            3,
            [
                widget(CheckBox, 50, "将当前 DPI 设为所有应用的默认值"),
                label(0, "未勾选时跟随系统。各应用可以单独设置。"),
                form(46, [("本窗口", field(ComboBox, 49))]),
            ],
        ),
    );
    let hint = overlay([
        label(46, "Shift + 右键可随时打开托盘菜单。").frame(None, [2, 4, 2, 4]),
        field(Paragraph, 48).height(21).hidden(),
    ]);
    let buttons = row(
        5,
        [
            button(43, "恢复默认").width(56),
            spacer(),
            widget(DefaultButton, 1, "确定").width(49),
            button(2, "取消").width(49),
        ],
    );
    let body = column(2, [gestures, timing, display, hint.grow(), buttons]).padding(6);
    Dialog::new(201, "托盘鼠标设置", 236)
        .font("Microsoft YaHei UI", 9)
        .with_dpi_settings()
        .compile_window(
            body,
            WindowResources {
                icon: include_bytes!("../resources/icon.ico"),
                assembly: "PlugHelm.Tray",
                version: [0, 1, 0, 0],
                per_monitor: false,
                extra_dialogs: "",
            },
        )
}
