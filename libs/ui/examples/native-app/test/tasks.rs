use crate::{ui, window_thread};

/// 重复提交不能覆盖在途提示；已完成的任务只回收一次，异常后仍可继续使用。
#[test]
fn task_owns_its_notification_until_collected() {
    use windows_sys::Win32::UI::WindowsAndMessaging::*;
    let dialog = unsafe { ui::Dialog::new(101, Some(ui::standard)) }.unwrap();
    let h = dialog.hwnd;
    let mut task = window_thread::Task::<Result<i32, &'static str>>::default();
    task.launch(h, WM_APP, (2, "first"), || Ok(1)).unwrap();
    let error = task.launch(h, WM_APP, (2, "second"), || Ok(2)).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::WouldBlock);
    assert_eq!(dialog.text(2), "first");
    assert_eq!(task.finish(), Some(Ok(1)));
    assert_eq!(task.finish(), None);
    let mut msg = MSG::default();
    assert_ne!(
        unsafe { PeekMessageW(&mut msg, h, WM_APP, WM_APP, PM_REMOVE) },
        0
    );
    task.launch(h, WM_APP, (2, "failure"), || panic!("test"))
        .unwrap();
    assert!(task.finish().unwrap().is_err());
    task.launch(h, WM_APP, (2, "retry"), || Ok(3)).unwrap();
    assert_eq!(task.finish(), Some(Ok(3)));
}
