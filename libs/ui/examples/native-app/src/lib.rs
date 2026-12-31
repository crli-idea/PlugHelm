//! Exercise the generated resource and its thread-local window lifetime in isolation.
pub mod ui {
    include!(concat!(env!("OUT_DIR"), "/dialog.rs"));
}

/// 验证原生对话框由调用方创建和释放。
#[test]
fn native_dialog_is_owned_by_the_caller() {
    use windows_sys::Win32::{Foundation::RECT, UI::WindowsAndMessaging::*};
    unsafe {
        assert!(ui::Dialog::new(999, Some(ui::standard)).is_err());
        let dialog = ui::Dialog::new(101, Some(ui::standard)).unwrap();
        let h = dialog.hwnd;
        assert!(!GetDlgItem(h, 2).is_null());
        assert_eq!(dialog.text(2), "Close");
        let width = || {
            let mut rect = RECT::default();
            assert_ne!(GetClientRect(h, &mut rect), 0);
            rect.right
        };
        SendMessageW(h, WM_ACTIVATE, WA_ACTIVE as usize, 0);
        let mut msg = MSG::default();
        assert_ne!(
            PeekMessageW(&mut msg, h, ui::REFRESH_DPI, ui::REFRESH_DPI, PM_REMOVE),
            0
        );
        dialog.set_default_dpi(Some(96));
        let base = width();
        dialog.set_default_dpi(Some(144));
        assert!(width() > base);
        dialog.set_default_dpi(Some(96));
        assert_eq!(width(), base);
        drop(dialog);
        assert_eq!(IsWindow(h), 0);
    }
}

pub use ui::window_thread;

/// 验证按需创建的线程复用窗口，停止时已完成回收。
#[test]
fn lazy_thread_reuses_window_and_joins_before_returning() {
    use window_thread::{WindowThread, pump};
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsWindow, WM_APP};
    assert!(WindowThread::spawn(|_| Err(std::io::Error::other("failed"))).is_none());
    let (tx, rx) = std::sync::mpsc::channel();
    let mut slot = None;
    for i in 1..=2 {
        let tx = tx.clone();
        assert!(WindowThread::show(
            &mut slot,
            WM_APP,
            i,
            move |ready| unsafe {
                let dialog =
                    ui::Dialog::new(101, Some(ui::standard)).map_err(std::io::Error::other)?;
                pump(ready, dialog.hwnd, |msg| {
                    if msg.message != WM_APP {
                        return false;
                    }
                    tx.send((dialog.hwnd as usize, msg.wParam)).unwrap();
                    true
                })
            }
        ));
    }
    let (h, i) = rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap();
    assert_eq!(i, 1);
    assert_eq!(
        rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap(),
        (h, 2)
    );
    assert!(slot.unwrap().close());
    assert_eq!(unsafe { IsWindow(h as _) }, 0);
}

#[cfg(test)]
#[path = "../test/tasks.rs"]
mod tasks;
