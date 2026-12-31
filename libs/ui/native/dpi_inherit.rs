use std::cell::Cell;

type WindowDpi = Cell<Option<i32>>;

/// 判断窗口显示或重新激活时是否需要重新查询默认缩放。
pub(super) fn needs_default(msg: u32, w: usize) -> bool {
    (msg == WM_SHOWWINDOW && w != 0) || (msg == WM_ACTIVATE && w as u16 != 0)
}
