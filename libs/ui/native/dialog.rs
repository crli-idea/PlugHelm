use std::ptr::null_mut;
use windows_sys::Win32::{
    Foundation::*,
    System::{ApplicationInstallationAndServicing::*, WindowsProgramming::*},
    UI::{Controls::*, WindowsAndMessaging::*},
};
type Result<T> = std::result::Result<T, &'static str>;

struct Styles(usize, HANDLE);
pub(crate) mod resize {
    include!(concat!(env!("OUT_DIR"), "/resize.rs"));
}
pub mod window_thread {
    include!(concat!(env!("OUT_DIR"), "/window_thread.rs"));
}
pub use window_thread::wide;

impl Styles {
    /// 在当前线程激活对话框使用的原生视觉样式。
    ///
    /// # Safety
    /// Drop on the activating thread after destroying its windows.
    unsafe fn activate() -> Result<Self> {
        unsafe {
            let spec = ACTCTXW {
                cbSize: std::mem::size_of::<ACTCTXW>() as u32,
                dwFlags: ACTCTX_FLAG_HMODULE_VALID | ACTCTX_FLAG_RESOURCE_NAME_VALID,
                hModule: window_thread::module().map_err(|_| "module")?,
                lpResourceName: 2usize as _,
                ..Default::default()
            };

            let context = CreateActCtxW(&spec);
            if context == INVALID_HANDLE_VALUE {
                #[cfg(test)]
                eprintln!("styles error {}", GetLastError());
                return Err("styles");
            }
            let mut cookie = 0;
            let ok = ActivateActCtx(context, &mut cookie);

            if ok == 0 {
                ReleaseActCtx(context);
                return Err("styles");
            }
            Ok(Self(cookie, context))
        }
    }
}
impl Drop for Styles {
    /// 撤销激活上下文并释放样式资源。
    fn drop(&mut self) {
        unsafe {
            DeactivateActCtx(0, self.0);
            ReleaseActCtx(self.1);
        }
    }
}

/// 限时等待一条消息，为调用方处理定时任务留出机会。
pub fn next_message(wait: std::time::Duration) -> Result<Option<MSG>> {
    let mut msg = MSG::default();
    unsafe {
        if PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
            return Ok(Some(msg));
        }
        if MsgWaitForMultipleObjectsEx(
            0,
            std::ptr::null(),
            wait.as_millis().min(u32::MAX as u128) as u32,
            QS_ALLINPUT,
            MWMO_INPUTAVAILABLE,
        ) == WAIT_FAILED
        {
            return Err("message_wait");
        }
    }
    Ok(None)
}

/// 优先处理缩放快捷键和对话框键盘导航。
///
/// # Safety
/// Only pass messages from this dialog on its owning thread.
pub unsafe fn input(h: HWND, m: &MSG) -> bool {
    unsafe { resize::input(h, m) || IsDialogMessageW(h, m) != 0 }
}
pub struct Dialog {
    pub hwnd: HWND,
    _styles: Styles,
}
impl Dialog {
    /// 激活样式并从当前模块的资源创建非模态对话框。
    ///
    /// # Safety
    /// The procedure must handle this DLL's resource and delegate standard messages
    /// to standard(). GWLP_USERDATA is reserved for the layout until destruction.
    pub unsafe fn new(resource: u16, proc: DLGPROC) -> Result<Self> {
        let styles = unsafe { Styles::activate()? };
        unsafe { InitCommonControls() };
        let hwnd = unsafe { window_thread::create_dialog(null_mut(), resource, proc) }
            .map_err(|_| "dialog")?;
        Ok(Self {
            hwnd,
            _styles: styles,
        })
    }
    /// 更新该窗口继承的默认缩放值。
    pub fn set_default_dpi(&self, value: Option<i32>) {
        unsafe { resize::set_default(self.hwnd, value) };
    }
    /// 显示对话框并将其带到前台。
    pub fn show(&self) {
        window_thread::Controls(self.hwnd).present(SW_RESTORE);
    }
    /// 隐藏窗口并保留控件状态，供再次打开时复用。
    pub fn hide(&self) {
        unsafe {
            ShowWindow(self.hwnd, SW_HIDE);
        }
    }
    /// 查询该对话框当前是否可见。
    pub fn visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd) != 0 }
    }
    /// 替换指定控件的显示文本。
    pub fn set(&self, id: i32, s: &str) {
        window_thread::Controls(self.hwnd).text(id, s);
    }
    /// 读取指定控件中的当前文本。
    pub fn text(&self, id: i32) -> String {
        unsafe {
            let edit = GetDlgItem(self.hwnd, id);
            let mut buf = vec![0; GetWindowTextLengthW(edit) as usize + 1];
            let n = GetWindowTextW(edit, buf.as_mut_ptr(), buf.len() as i32);
            String::from_utf16_lossy(&buf[..n as usize])
        }
    }
}
impl window_thread::Controls {
    /// 按声明顺序初始化空页签，文本仅在同步消息期间借用。
    pub fn tabs(&self, id: i32, labels: &[&str]) {
        for (i, label) in labels.iter().enumerate() {
            let mut name = wide(label);
            let mut item = TCITEMW {
                mask: TCIF_TEXT,
                pszText: name.as_mut_ptr(),
                ..Default::default()
            };
            unsafe {
                SendDlgItemMessageW(self.0, id, TCM_INSERTITEMW, i, &raw mut item as isize);
            }
        }
    }
}
impl Drop for Dialog {
    /// 在样式上下文释放前销毁所属窗口。
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.hwnd);
        }
    }
}
/// The owner hides or drops the dialog outside its window procedure, on the creating thread.
pub const DISMISS: u32 = WM_APP + 0x7f;
/// The owner supplies its current DPI preference outside the window procedure.
pub const REFRESH_DPI: u32 = WM_APP + 0x7e;

/// 处理通用缩放和关闭消息，将需要外部状态的操作通知窗口所有者。
///
/// # Safety
/// Only pass messages from the associated Win32 dialog procedure.
pub unsafe extern "system" fn standard(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> isize {
    if resize::needs_default(m, w) {
        unsafe { PostMessageW(h, REFRESH_DPI, 0, 0) };
    }
    if unsafe { resize::handle(h, m, w, l) } {
        return 1;
    }
    match m {
        WM_INITDIALOG => return 1,
        WM_CLOSE | WM_COMMAND if m == WM_CLOSE || w == IDCANCEL as usize => {
            unsafe { PostMessageW(h, DISMISS, 0, 0) };
        }
        _ => return 0,
    }
    1
}
