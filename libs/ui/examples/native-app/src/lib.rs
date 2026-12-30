//! Exercise the generated resource and its thread-local window lifetime in isolation.
pub mod ui {
    include!(concat!(env!("OUT_DIR"), "/dialog.rs"));
}

#[test]
fn native_dialog_is_owned_by_the_caller() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetDlgItem, IsWindow};
    unsafe {
        assert!(ui::Dialog::new(999, Some(ui::standard)).is_err());
        let dialog = ui::Dialog::new(101, Some(ui::standard)).unwrap();
        let h = dialog.hwnd;
        assert!(!GetDlgItem(h, 2).is_null());
        assert_eq!(dialog.text(2), "Close");
        drop(dialog);
        assert_eq!(IsWindow(h), 0);
    }
}
