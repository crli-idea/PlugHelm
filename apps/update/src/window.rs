#[cfg(windows)]
pub fn show(text: &str) {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONINFORMATION, MB_OK};
    let body: Vec<u16> = std::ffi::OsStr::new(text).encode_wide().chain([0]).collect();
    let title: Vec<u16> = std::ffi::OsStr::new("PlugHelm Update").encode_wide().chain([0]).collect();
    unsafe { MessageBoxW(std::ptr::null_mut(), body.as_ptr(), title.as_ptr(), MB_OK | MB_ICONINFORMATION); }
}

#[cfg(not(windows))]
pub fn show(_: &str) {}
