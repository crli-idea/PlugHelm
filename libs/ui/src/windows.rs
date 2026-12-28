//! Thin native widgets. Window callbacks only enqueue actions; the owner drives the message loop.
// Window handles here are opaque parameters to Win32, not dereferenced by Rust.
#![allow(clippy::not_unsafe_ptr_arg_deref)]
use std::{mem::size_of, ptr::null_mut};
use windows_sys::{
    Win32::{
        Foundation::*,
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{Controls::*, HiDpi::*, Input::KeyboardAndMouse::EnableWindow, WindowsAndMessaging::*},
    },
    core::w,
};
pub mod form;
pub mod menu;
pub mod widgets;
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
pub fn text(h: HWND, s: &str) {
    unsafe {
        SetWindowTextW(h, wide(s).as_ptr());
    }
}
pub fn read(h: HWND) -> String {
    unsafe {
        let mut buf = vec![0; GetWindowTextLengthW(h) as usize + 1];
        let n = GetWindowTextW(h, buf.as_mut_ptr(), buf.len() as i32);
        String::from_utf16_lossy(&buf[..n as usize])
    }
}
pub fn confirm(h: HWND, s: &str) -> bool {
    unsafe { MessageBoxW(h, wide(s).as_ptr(), w!("PlugHelm"), MB_OKCANCEL | MB_ICONQUESTION) == IDOK }
}
pub fn notify(h: HWND, s: &str) {
    unsafe {
        MessageBoxW(h, wide(s).as_ptr(), w!("PlugHelm"), MB_OK | MB_ICONINFORMATION);
    }
}
pub fn enable(h: HWND, yes: bool) {
    unsafe {
        EnableWindow(h, yes.into());
    }
}
const EVENT: u32 = WM_APP + 101;
pub const RESIZE: u16 = 65530;
pub const CLOSE: u16 = 65531;
pub const TIMER: u16 = 65532;
unsafe extern "system" fn proc(h: HWND, m: u32, w: usize, l: isize) -> isize {
    unsafe {
        let (id, code) = match m {
            WM_COMMAND => (w as u16, (w >> 16) as isize),
            WM_NOTIFY if l != 0 => {
                let hdr = &*(l as *const NMHDR);
                if hdr.code != TVN_SELCHANGEDW {
                    return DefWindowProcW(h, m, w, l);
                }
                (hdr.idFrom as u16, (*(l as *const NMTREEVIEWW)).itemNew.lParam)
            }
            WM_SIZE if w != SIZE_MINIMIZED as usize => (RESIZE, 0),
            WM_CLOSE => (CLOSE, 0),
            WM_TIMER => (TIMER, w as isize),
            WM_DPICHANGED => {
                let r = &*(l as *const RECT);
                SetWindowPos(
                    h,
                    null_mut(),
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER,
                );
                return 0;
            }
            _ => return DefWindowProcW(h, m, w, l),
        };
        PostMessageW(h, EVENT, id.into(), code);
        0
    }
}
pub struct Window {
    pub hwnd: HWND,
    font: HFONT,
}
impl Window {
    pub fn new(title: &str, width: i32, height: i32) -> Result<Self, String> {
        unsafe {
            SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            InitCommonControlsEx(&INITCOMMONCONTROLSEX {
                dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
                dwICC: ICC_TREEVIEW_CLASSES
                    | ICC_PROGRESS_CLASS
                    | ICC_STANDARD_CLASSES
                    | ICC_TAB_CLASSES
                    | ICC_LISTVIEW_CLASSES,
            });
            let class = WNDCLASSW {
                lpfnWndProc: Some(proc),
                hInstance: GetModuleHandleW(null_mut()),
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                hbrBackground: (COLOR_BTNFACE + 1) as _,
                lpszClassName: w!("PlugHelm.View"),
                ..Default::default()
            };
            RegisterClassW(&class);
            let scale = |v| v * GetDpiForSystem() as i32 / 96;
            let hwnd = CreateWindowExW(
                0,
                class.lpszClassName,
                wide(title).as_ptr(),
                WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                scale(width),
                scale(height),
                null_mut(),
                null_mut(),
                class.hInstance,
                null_mut(),
            );
            if hwnd.is_null() {
                return Err("create_window".into());
            }
            let font = CreateFontW(
                -scale(15),
                0,
                0,
                0,
                400,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                CLEARTYPE_QUALITY as u32,
                0,
                w!("Microsoft YaHei UI"),
            );
            Ok(Self { hwnd, font })
        }
    }
    pub fn scale(&self, n: i32) -> i32 {
        unsafe { n * GetDpiForWindow(self.hwnd) as i32 / 96 }
    }
    pub fn size(&self) -> (i32, i32) {
        unsafe {
            let mut r = RECT::default();
            GetClientRect(self.hwnd, &mut r);
            let dpi = GetDpiForWindow(self.hwnd).max(1) as i32;
            (r.right * 96 / dpi, r.bottom * 96 / dpi)
        }
    }
    pub fn show(&self) {
        unsafe {
            ShowWindow(self.hwnd, SW_SHOW);
            SetForegroundWindow(self.hwnd);
        }
    }
    pub fn add(&self, id: u16, class: &str, label: &str, style: u32) -> HWND {
        unsafe {
            let h = CreateWindowExW(
                0,
                wide(class).as_ptr(),
                wide(label).as_ptr(),
                style | WS_CHILD | WS_VISIBLE,
                0,
                0,
                1,
                1,
                self.hwnd,
                id as usize as _,
                GetModuleHandleW(null_mut()),
                null_mut(),
            );
            SendMessageW(h, WM_SETFONT, self.font as usize, 1);
            h
        }
    }
    pub fn get(&self, id: u16) -> HWND {
        unsafe { GetDlgItem(self.hwnd, id.into()) }
    }
    pub fn place(&self, id: u16, x: i32, y: i32, w: i32, h: i32) {
        unsafe {
            MoveWindow(
                self.get(id),
                self.scale(x),
                self.scale(y),
                self.scale(w.max(1)),
                self.scale(h.max(1)),
                1,
            );
        }
    }
    pub fn button(&self, id: u16, label: &str) -> HWND {
        self.add(id, "BUTTON", label, WS_TABSTOP)
    }
    pub fn label(&self, id: u16, label: &str) -> HWND {
        self.add(id, "STATIC", label, 0x80 /* SS_NOPREFIX */)
    }
    pub fn tree(&self, id: u16) -> HWND {
        self.add(
            id,
            "SysTreeView32",
            "",
            WS_BORDER | WS_TABSTOP | TVS_HASLINES | TVS_LINESATROOT | TVS_HASBUTTONS | TVS_SHOWSELALWAYS,
        )
    }
    pub fn next(&self) -> Option<(u16, isize)> {
        unsafe {
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
                if msg.hwnd == self.hwnd && msg.message == EVENT {
                    return Some((msg.wParam as u16, msg.lParam));
                }
                if msg.message == WM_KEYDOWN && msg.wParam == 27 {
                    return Some((CLOSE, 0));
                }
                if IsDialogMessageW(self.hwnd, &msg) == 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            None
        }
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.hwnd);
            DeleteObject(self.font);
        }
    }
}

pub fn tree_insert(tree: HWND, parent: isize, label: &str, index: usize) -> isize {
    unsafe {
        let mut buf = wide(label);
        let mut insert = TVINSERTSTRUCTW {
            hParent: parent,
            hInsertAfter: TVI_LAST,
            ..Default::default()
        };
        insert.Anonymous.item = TVITEMW {
            mask: TVIF_TEXT | TVIF_PARAM | TVIF_STATE,
            pszText: buf.as_mut_ptr(),
            lParam: index as isize,
            state: TVIS_EXPANDED,
            stateMask: TVIS_EXPANDED,
            ..Default::default()
        };
        SendMessageW(tree, TVM_INSERTITEMW, 0, &insert as *const _ as isize)
    }
}
