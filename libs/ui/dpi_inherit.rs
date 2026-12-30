use std::cell::Cell;

type WindowDpi = Cell<Option<i32>>;

// Evaluate only on display or reactivation, without retaining a session or a callback.
pub(super) fn needs_default(msg: u32, w: usize) -> bool {
    (msg == WM_SHOWWINDOW && w != 0) || (msg == WM_ACTIVATE && w as u16 != 0)
}
