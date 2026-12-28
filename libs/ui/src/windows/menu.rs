use super::wide;
use windows_sys::Win32::UI::WindowsAndMessaging::*;
pub struct Popup(pub HMENU);
impl Popup {
    pub fn new() -> Self {
        Self(unsafe { CreatePopupMenu() })
    }
    pub fn add(&self, label: &str, id: usize, enabled: bool) {
        unsafe {
            AppendMenuW(
                self.0,
                if enabled { MF_STRING } else { MF_GRAYED },
                id,
                wide(&label.replace('&', "&&")).as_ptr(),
            );
        }
    }
    pub fn separator(&self) {
        unsafe {
            AppendMenuW(self.0, MF_SEPARATOR, 0, std::ptr::null());
        }
    }
    pub fn sub(&self, label: &str, child: Self) {
        unsafe {
            if AppendMenuW(
                self.0,
                MF_POPUP,
                child.0 as usize,
                wide(&label.replace('&', "&&")).as_ptr(),
            ) != 0
            {
                std::mem::forget(child);
            }
        }
    }
}
impl Default for Popup {
    fn default() -> Self {
        Self::new()
    }
}
impl Drop for Popup {
    fn drop(&mut self) {
        unsafe {
            DestroyMenu(self.0);
        }
    }
}
