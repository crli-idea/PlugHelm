use dialog_layout::*;

/// 验证弹性空白和内边距不会破坏工具栏对齐。
#[test]
fn grow_spacer_and_insets_keep_the_toolbar_aligned() {
    let bar = || {
        row(
            4,
            [Node::item('A', 40, 16), spacer(), Node::item('B', 50, 16)],
        )
        .padding(6)
    };
    for width in [110, 213, 410] {
        let (height, items) = bar().layout(width).unwrap();
        assert_eq!(height, 28);
        assert_eq!(items[0].1.x, 6);
        assert_eq!(items[1].1.x + items[1].1.width, width - 6);
    }
}

/// 验证不满行网格及像素取整不会引起重叠和漂移。
#[test]
fn partial_grid_and_rounding_do_not_overlap_or_drift() {
    for w in 75..130 {
        let grid = grid(3, 3, (0..5).map(|i| Node::item(i, 20, 16)));
        let (h, items) = grid.layout(w).unwrap();
        assert_eq!(h, 35);
        assert_eq!(items[2].1.x + items[2].1.width, w);
        assert_eq!(items[4].1.x, items[1].1.x);
        assert_eq!(items[4].1.y, 19);
        for pair in items[..3].windows(2) {
            assert_eq!(pair[0].1.x + pair[0].1.width + 3, pair[1].1.x);
        }
    }
}

/// 验证不可能的布局在放置控件前被拒绝。
#[test]
fn reject_impossible_layouts_before_placing_anything() {
    assert_eq!(column::<()>(5, []).layout(30), Err(Error::Empty));
    assert_eq!(
        grid(0, 2, [Node::item(1, 3, 4)]).layout(30),
        Err(Error::ZeroColumns)
    );
    assert_eq!(
        Node::item(1, 3, 4).padding(4).layout(10),
        Err(Error::TooSmall)
    );
    assert_eq!(
        Node::item(1, 3, 4).padding(u16::MAX).layout(30),
        Err(Error::Overflow)
    );
}

#[cfg(feature = "win32-rc")]
mod resources {
    use super::*;
    use win32::{Widget::*, *};

    /// 验证原生控件先于外框输出，下拉框按收起高度参与布局。
    #[test]
    fn native_controls_precede_their_frames_and_use_closed_row_height() {
        let body = tabs(
            8,
            group(
                7,
                "选项",
                form(
                    35,
                    [("字体", field(ComboBox, 3)), ("字号", field(Number, 4))],
                ),
            ),
        );
        let rc = Dialog::new(5, "测试", 200).render(body).unwrap();
        assert!(rc.find("COMBOBOX").unwrap() < rc.find("GROUPBOX").unwrap());
        assert!(rc.find("GROUPBOX").unwrap() < rc.find("SysTabControl32").unwrap());
        let positions: Vec<Vec<u16>> = rc
            .lines()
            .filter(|l| l.contains("COMBOBOX") || l.contains("EDITTEXT"))
            .map(|l| {
                l.split(',')
                    .skip(1)
                    .take(4)
                    .map(|v| v.trim().parse().unwrap())
                    .collect()
            })
            .collect();
        assert_eq!(positions[0][0], positions[1][0]);
        assert_eq!(positions[0][2], positions[1][2]);
        assert!(positions[0][3] > positions[1][1] - positions[0][1]);
        assert!(positions[1][1] - positions[0][1] >= 14);
    }

    /// 验证资源错误时不会生成残缺窗口。
    #[test]
    fn invalid_resources_do_not_generate_partial_windows() {
        let dialog = Dialog::new(6, "Test", 140);
        assert_eq!(
            dialog.render(row(4, [button(12, "OK"), button(12, "Reset")])),
            Err(Error::DuplicateId(12))
        );
        assert_eq!(dialog.render(button(0, "OK")), Err(Error::InvalidId));
        assert_eq!(
            dialog.render(widget(Tree, 1, "lost title")),
            Err(Error::InvalidText)
        );
        assert_eq!(
            dialog.render(label(0, "bad\ntext")),
            Err(Error::InvalidText)
        );
        assert_eq!(
            dialog.render(label(0, "size").height(32768)),
            Err(Error::Overflow)
        );
    }

    /// 验证树伸展时底部按钮仍保持对齐和固定尺寸。
    #[test]
    fn growing_tree_leaves_bottom_buttons_aligned_and_fixed_size() {
        let body = column(
            4,
            [
                field(Tree, 10).height(80).grow(),
                row(4, [label(0, "Status").grow(), button(2, "Close").width(50)]),
            ],
        );
        let (rc, sizing) = Dialog::new(1, "Options", 160).resizable(body).unwrap();
        assert!(rc.contains("WS_THICKFRAME"));
        assert!(sizing.contains("(10, [0, 0, 160, 80], [0, 0, 1200, 1200])"));
        assert!(sizing.contains("(2, [110, 84, 50, 16], [1200, 1200, 0, 0])"));
    }

    /// 验证多行反馈可以换行而无需截短内容。
    #[test]
    fn multiline_feedback_can_wrap_without_shortening_the_text() {
        let rc = Dialog::new(3, "Test", 145)
            .render(widget(Paragraph, 8, "Try again").height(24).hidden())
            .unwrap();
        assert!(rc.contains("SS_NOPREFIX | NOT WS_VISIBLE"));
        assert!(!rc.contains("SS_ENDELLIPSIS"));
    }

    /// 验证文字转义和隐藏属性不会影响相邻控件。
    #[test]
    fn escaped_text_and_visibility_are_scoped_to_their_own_controls() {
        let rc = Dialog::new(3, "Test", 145)
            .render(overlay([
                label(9, r#"He said "yes""#),
                group(6, "more", field(List, 7)).hidden(),
            ]))
            .unwrap();
        assert!(rc.contains(r#"He said ""yes"""#));
        assert_eq!(rc.matches("NOT WS_VISIBLE").count(), 2);
    }
}

/// 验证缩放偏好按窗口保存并拒绝过期写入。
#[cfg(feature = "win32-rc")]
#[test]
fn fixed_dpi_is_private_persistent_and_rejects_stale_updates() {
    use dialog_layout::dpi::{Dpi, Policy::*};
    let dir = std::env::temp_dir().join(format!(
        "layout-dpi-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let path = dir.join("first");
    let open = || Dpi::load(path.clone()).unwrap();
    let first = open();
    let stale = open();
    assert!(!path.exists());
    assert_eq!(first.mode(), Inherit);
    assert_eq!(first.mode().resolve(Some(144)), Some(144));
    assert!(first.save(Fixed(0)).is_err());
    first.save(Fixed(144)).unwrap();
    assert_eq!(open().mode().resolve(Some(96)), Some(144));
    assert_eq!(Dpi::load(dir.join("second")).unwrap().mode(), Inherit);
    assert!(stale.save(Fixed(96)).is_err());
    assert_eq!(open().mode(), Fixed(144));
    open().save(System).unwrap();
    assert_eq!(open().mode().resolve(Some(144)), None);
    open().save(Inherit).unwrap();
    assert_eq!(open().mode().resolve(Some(192)), Some(192));
    assert_eq!(open().mode().resolve(None), None);
    assert_eq!(open().mode().resolve(Some(0)), None);
    std::fs::write(&path, "broken").unwrap();
    assert!(Dpi::load(path.clone()).is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "broken");
    std::fs::remove_file(path).unwrap();
    std::fs::remove_dir(dir).unwrap();
}

/// 验证编辑控件与只读显示控件保留原生语义。
#[cfg(feature = "win32-rc")]
#[test]
fn editable_and_visual_fields_keep_their_native_semantics() {
    use win32::{Widget::*, *};
    let (rc, sizing) = Dialog::new(1, "Fields", 200)
        .resizable(column(
            5,
            [
                field(EditableCombo, 10),
                field(Report, 11).height(60).grow(),
                field(Bitmap, 12).height(40),
            ],
        ))
        .unwrap();
    assert!(rc.contains("CBS_DROPDOWN | CBS_AUTOHSCROLL"));
    assert!(rc.contains("LVS_REPORT") && rc.contains("SS_BITMAP"));
    assert!(sizing.contains("(10, [0, 0, 200, 120]"));
    assert!(sizing.contains("(11, [0, 19, 200, 60]"));
}
