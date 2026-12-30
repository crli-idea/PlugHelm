// Compiled into the consumer DLL. The v1 binding never crosses DLL boundaries.
use std::{ptr::null_mut, sync::Mutex};
use windows_sys::Win32::{
    Foundation::*,
    System::{ApplicationInstallationAndServicing::*, LibraryLoader::*, WindowsProgramming::*},
    UI::{Controls::*, WindowsAndMessaging::*},
};
type Result<T> = std::result::Result<T, &'static str>;

struct Styles(usize, HANDLE);
/// # Safety
/// Must run inside the owning DLL.
unsafe fn module() -> HINSTANCE {
    let mut dll = null_mut();
    unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            module as *const u16,
            &mut dll,
        )
    };
    dll
}
impl Styles {
    /// # Safety
    /// Drop on the activating thread after destroying its windows.
    unsafe fn activate() -> Result<Self> {
        unsafe {
            let spec = ACTCTXW {
                cbSize: std::mem::size_of::<ACTCTXW>() as u32,
                dwFlags: ACTCTX_FLAG_HMODULE_VALID | ACTCTX_FLAG_RESOURCE_NAME_VALID,
                hModule: module(),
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
    fn drop(&mut self) {
        unsafe {
            DeactivateActCtx(0, self.0);
            ReleaseActCtx(self.1);
        }
    }
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Wait for one event at a time so the host queue and background timer stay responsive.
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

#[derive(Clone, Copy)]
#[repr(C)]
struct Context {
    token: u64,
    request: unsafe extern "C" fn(u64, u32, *const u8, usize, *mut u8, usize) -> isize,
}
static BINDING: Mutex<Option<Context>> = Mutex::new(None);

/// # Safety
/// Forward the v1 callback arguments unchanged, while the input buffer is valid.
/// The runtime provides the binding before startup and keeps it alive until stop.
pub unsafe fn entry(
    op: u32,
    data: *const u8,
    len: usize,
    dispatch: fn(u32, &str) -> Result<()>,
) -> i32 {
    std::panic::catch_unwind(|| {
        if len > 65536 || (len != 0 && data.is_null()) {
            return 1;
        }
        if op == 4 {
            let mut binding = BINDING.lock().unwrap();
            if len != std::mem::size_of::<Context>() || binding.is_some() {
                return 1;
            }
            *binding = Some(unsafe { data.cast::<Context>().read_unaligned() });
            return 0;
        }
        let bytes = if len == 0 {
            &[]
        } else {
            unsafe { std::slice::from_raw_parts(data, len) }
        };
        let Ok(text) = std::str::from_utf8(bytes) else {
            return 1;
        };
        let failed = dispatch(op, text).is_err();
        if op == 3 || (op == 1 && failed) {
            *BINDING.lock().unwrap() = None;
        }
        i32::from(failed)
    })
    .unwrap_or(1)
}

fn default_dpi(ctx: Context) -> Option<i32> {
    let name = b"@ui.dpi.v1";
    let mut out = [0; 16];
    let n = unsafe {
        (ctx.request)(
            ctx.token,
            9,
            name.as_ptr(),
            name.len(),
            out.as_mut_ptr(),
            out.len(),
        )
    };
    std::str::from_utf8(out.get(..n as usize)?)
        .ok()?
        .parse()
        .ok()
}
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
    /// # Safety
    /// The procedure must handle this DLL's resource and delegate standard messages
    /// to standard(). GWLP_USERDATA is reserved for the layout until destruction.
    pub unsafe fn new(resource: u16, proc: DLGPROC) -> Result<Self> {
        let styles = unsafe { Styles::activate()? };
        unsafe { InitCommonControls() };
        let hwnd =
            unsafe { CreateDialogParamW(module(), resource as usize as _, null_mut(), proc, 0) };
        if hwnd.is_null() {
            return Err("dialog");
        }
        Ok(Self {
            hwnd,
            _styles: styles,
        })
    }
    pub fn show(&self) {
        unsafe {
            ShowWindow(self.hwnd, SW_RESTORE);
            SetForegroundWindow(self.hwnd);
        }
    }
    pub fn hide(&self) {
        unsafe {
            ShowWindow(self.hwnd, SW_HIDE);
        }
    }
    pub fn visible(&self) -> bool {
        unsafe { IsWindowVisible(self.hwnd) != 0 }
    }
    pub fn set(&self, id: i32, s: &str) {
        unsafe {
            SetDlgItemTextW(self.hwnd, id, wide(s).as_ptr());
        }
    }
    pub fn text(&self, id: i32) -> String {
        unsafe {
            let edit = GetDlgItem(self.hwnd, id);
            let mut buf = vec![0; GetWindowTextLengthW(edit) as usize + 1];
            let n = GetWindowTextW(edit, buf.as_mut_ptr(), buf.len() as i32);
            String::from_utf16_lossy(&buf[..n as usize])
        }
    }
}
impl Drop for Dialog {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.hwnd);
        }
    }
}
/// The owner hides or drops the dialog outside its window procedure, on the creating thread.
pub const DISMISS: u32 = WM_APP + 0x7f;

/// # Safety
/// Only pass messages from the associated Win32 dialog procedure.
pub unsafe extern "system" fn standard(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> isize {
    if resize::needs_default(m, w) {
        let binding = *BINDING.lock().unwrap();
        unsafe { resize::set_default(h, binding.and_then(default_dpi)) };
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
