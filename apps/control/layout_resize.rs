// Generated from layout.rs; edit the Rust layout instead.
const BASE: [i32; 2] = [338, 206];
const ITEMS: &[(i32, [i32; 4], [i32; 4])] = &[
    (10, [13, 27, 112, 126], [0, 0, 600, 1200]),
    (13, [139, 39, 108, 12], [600, 0, 600, 0]),
    (18, [249, 39, 68, 12], [1200, 0, 0, 0]),
    (14, [139, 55, 111, 12], [600, 0, 600, 0]),
    (16, [252, 55, 65, 12], [1200, 0, 0, 0]),
    (11, [131, 27, 194, 47], [600, 0, 600, 0]),
    (100, [139, 90, 87, 16], [600, 0, 300, 0]),
    (101, [230, 90, 87, 16], [900, 0, 300, 0]),
    (102, [139, 110, 87, 16], [600, 0, 300, 0]),
    (103, [230, 110, 87, 16], [900, 0, 300, 0]),
    (104, [139, 130, 87, 16], [600, 0, 300, 0]),
    (105, [230, 130, 87, 16], [900, 0, 300, 0]),
    (12, [131, 78, 194, 75], [600, 0, 600, 0]),
    (30, [13, 27, 312, 126], [0, 0, 1200, 1200]),
    (15, [13, 157, 247, 16], [0, 1200, 1200, 0]),
    (23, [265, 157, 60, 16], [1200, 1200, 0, 0]),
    (31, [265, 157, 60, 16], [1200, 1200, 0, 0]),
    (24, [6, 6, 326, 173], [0, 0, 1200, 1200]),
    (20, [6, 184, 55, 16], [0, 1200, 0, 0]),
    (21, [65, 184, 55, 16], [0, 1200, 0, 0]),
    (22, [124, 184, 55, 16], [0, 1200, 0, 0]),
    (25, [229, 184, 49, 16], [1200, 1200, 0, 0]),
    (2, [282, 184, 50, 16], [1200, 1200, 0, 0]),
];
use std::{cell::Cell, fs, io, path::PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Policy {
    Inherit,
    System,
    Fixed(i32),
}

impl Policy {
    pub fn resolve(self, default: Option<i32>) -> Option<i32> {
        match self {
            Self::Inherit => default.filter(|dpi| (48..=960).contains(dpi)),
            Self::System => None,
            Self::Fixed(dpi) => Some(dpi),
        }
    }
}

/// Private window state. The caller supplies a separate file per window.
pub struct Dpi {
    file: PathBuf,
    mode: Cell<Policy>,
}

impl Dpi {
    pub fn load(file: PathBuf) -> io::Result<Self> {
        let mode = match fs::read_to_string(&file) {
            Ok(text) => match text.trim().parse::<i32>() {
                Ok(-1) => Policy::Inherit,
                Ok(0) => Policy::System,
                Ok(dpi @ 48..=960) => Policy::Fixed(dpi),
                _ => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "DPI: -1 / 0 / 48–960",
                    ));
                }
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => Policy::Inherit,
            Err(e) => return Err(e),
        };
        Ok(Self {
            file,
            mode: Cell::new(mode),
        })
    }

    pub fn mode(&self) -> Policy {
        self.mode.get()
    }

    pub fn save(&self, next: Policy) -> io::Result<()> {
        let value = match next {
            Policy::Inherit => -1,
            Policy::System => 0,
            Policy::Fixed(n @ 48..=960) => n,
            _ => return Err(io::ErrorKind::InvalidInput.into()),
        };
        if next == self.mode() {
            return Ok(());
        }
        if let Some(parent) = self.file.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut tmp = self.file.as_os_str().to_owned();
        tmp.push(format!(".{}.pending", std::process::id()));
        let mut out = fs::File::create_new(&tmp)?;
        let result = (|| {
            use io::Write;
            writeln!(out, "{value}")?;
            out.sync_all()?;
            drop(out);
            if Self::load(self.file.clone())?.mode() != self.mode() {
                return Err(io::Error::other("DPI 状态已被修改，请重启后重试。"));
            }
            fs::rename(&tmp, &self.file)
        })();
        if result.is_err() {
            let _ = fs::remove_file(tmp);
        } else {
            self.mode.set(next);
        }
        result
    }
}
#[derive(Default)]
struct WindowDpi {
    default: Cell<Option<i32>>,
    preference: std::cell::OnceCell<Dpi>,
}
impl WindowDpi {
    fn set(&self, value: Option<i32>) {
        self.default.set(value);
    }
    fn get(&self) -> Option<i32> {
        self.preference
            .get()
            .map_or(Policy::Inherit, Dpi::mode)
            .resolve(self.default.get())
    }
}

// Each owner supplies the private path and a value obtained through its own session.
pub(super) unsafe fn remember_dpi(h: HWND, file: PathBuf) {
    let Some(s) = (unsafe { state(h) }) else {
        return;
    };
    if let Ok(pref) = Dpi::load(file) {
        let _ = s.policy.preference.set(pref);
        if s.policy.get().is_some() {
            s.change(h, s.zoom.get(), bounds(h));
        }
    }
}

pub(super) unsafe fn begin_dpi(h: HWND, combo: HWND) {
    let Some(s) = (unsafe { state(h) }) else {
        return;
    };
    unsafe {
        let list = |msg, w, l| SendMessageW(combo, msg, w, l);
        list(CB_RESETCONTENT, 0, 0);
        let add = |text: &str| {
            let text: Vec<_> = text.encode_utf16().chain([0]).collect();
            list(CB_ADDSTRING, 0, text.as_ptr() as isize);
        };
        let Some(pref) = s.policy.preference.get() else {
            add("无法读取窗口 DPI 状态");
            list(CB_SETCURSEL, 0, 0);
            EnableWindow(combo, 0);
            return;
        };
        add("继承默认设置");
        add("跟随系统");
        let index = match pref.mode() {
            Policy::Inherit => 0,
            Policy::System => 1,
            Policy::Fixed(dpi) => {
                add(&format!("保持已固定的 {dpi} DPI"));
                2
            }
        };
        add("固定当前屏幕的 DPI");
        list(CB_SETCURSEL, index, 0);
    }
}

pub(super) unsafe fn save_dpi(h: HWND, combo: HWND) -> io::Result<()> {
    let Some(s) = (unsafe { state(h) }) else {
        return Err(io::Error::other("窗口已关闭"));
    };
    let Some(pref) = s.policy.preference.get() else {
        return Ok(());
    };
    let old = s.policy.get();
    let next = match unsafe { SendMessageW(combo, CB_GETCURSEL, 0, 0) } {
        0 => Policy::Inherit,
        1 => Policy::System,
        2 if matches!(pref.mode(), Policy::Fixed(_)) => pref.mode(),
        2 | 3 => Policy::Fixed(unsafe { GetDpiForWindow(h) } as i32),
        _ => return Err(io::ErrorKind::InvalidInput.into()),
    };
    pref.save(next)?;
    if old != s.policy.get() {
        s.change(h, s.zoom.get(), bounds(h));
    }
    Ok(())
}
// Per-dialog state. The dialog owns the original font; we own only its replacements.
use std::{ptr::null_mut, rc::Rc};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

struct Scale {
    original: LOGFONTW,
    font: Cell<HFONT>,
    client: [i32; 2],
    dpi: i32,
    policy: WindowDpi,
    zoom: Cell<i32>,
    wheel: Cell<i32>,
    extra: Cell<[f64; 2]>,
    changing: Cell<bool>,
}

impl Drop for Scale {
    fn drop(&mut self) {
        if !self.font.get().is_null() {
            unsafe { DeleteObject(self.font.get()) };
        }
    }
}

fn bounds(h: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe { GetWindowRect(h, &mut r) };
    r
}

fn client(h: HWND) -> [i32; 2] {
    let mut r = RECT::default();
    unsafe { GetClientRect(h, &mut r) };
    [r.right, r.bottom]
}

fn work_area(h: HWND) -> RECT {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut info) };
    info.rcWork
}

impl Scale {
    fn attach(h: HWND) {
        unsafe {
            let mut original = LOGFONTW::default();
            let font = SendMessageW(h, WM_GETFONT, 0, 0) as HFONT;
            if GetObjectW(
                font,
                size_of::<LOGFONTW>() as i32,
                (&raw mut original).cast(),
            ) == 0
            {
                return;
            }
            let state = Rc::new(Self {
                original,
                font: Cell::new(null_mut()),
                client: client(h),
                dpi: GetDpiForWindow(h) as i32,
                policy: WindowDpi::default(),
                zoom: Cell::new(100),
                wheel: Cell::new(0),
                extra: Cell::new([0.0; 2]),
                changing: Cell::new(false),
            });
            SetDialogDpiChangeBehavior(h, DDC_DISABLE_ALL, DDC_DISABLE_ALL);
            SetWindowLongPtrW(h, GWLP_USERDATA, Rc::into_raw(state) as isize);
        }
    }

    fn factor(&self, dpi: i32, zoom: i32) -> f64 {
        let dpi = self.policy.get().unwrap_or(dpi);
        (dpi * zoom) as f64 / (self.dpi * 100) as f64
    }

    fn minimum(&self, h: HWND, dpi: i32, zoom: i32) -> [i32; 2] {
        let [right, bottom] = self
            .client
            .map(|n| (n as f64 * self.factor(dpi, zoom)).round() as i32);
        let mut rect = RECT {
            right,
            bottom,
            ..Default::default()
        };
        unsafe {
            let style = GetWindowLongW(h, GWL_STYLE) as u32;
            let ex = GetWindowLongW(h, GWL_EXSTYLE) as u32;
            AdjustWindowRectExForDpi(&mut rect, style, 0, ex, dpi as u32);
        }
        [rect.right - rect.left, rect.bottom - rect.top]
    }

    fn resized(&self, h: HWND, restored: bool) {
        if self.changing.get() {
            return;
        }
        // Only a manual resize changes the reference dimensions. Repeated DPI and
        // zoom changes must never use the last rounded pixels as the next base.
        if restored {
            let size = client(h);
            let scale = self.factor(unsafe { GetDpiForWindow(h) } as i32, self.zoom.get());
            self.extra.set(std::array::from_fn(|i| {
                (size[i] as f64 / scale - self.client[i] as f64).max(0.0)
            }));
        }
        self.arrange(h);
    }

    fn arrange(&self, h: HWND) {
        let size = client(h);
        let scale = self.factor(unsafe { GetDpiForWindow(h) } as i32, self.zoom.get());
        let base = self.client.map(|n| n as f64 * scale);
        for &(id, rect, grow) in ITEMS {
            let [x, y, w, hgt] = std::array::from_fn(|i| {
                let axis = i % 2;
                let unit = base[axis] / f64::from(BASE[axis]);
                let free = (f64::from(size[axis]) - base[axis]).max(0.0);
                (unit * f64::from(rect[i]) + free * f64::from(grow[i]) / 1200.0).round() as i32
            });
            unsafe {
                let item = GetDlgItem(h, id);
                SetWindowPos(
                    item,
                    null_mut(),
                    x,
                    y,
                    w,
                    hgt,
                    SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW,
                );
            }
        }
        unsafe {
            RedrawWindow(
                h,
                std::ptr::null(),
                null_mut(),
                RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN,
            )
        };
    }

    fn change(&self, h: HWND, mut zoom: i32, r: RECT) {
        let dpi = unsafe { GetDpiForWindow(h) } as i32;
        if self.changing.get() {
            return;
        }
        let work = work_area(h);
        let width = work.right - work.left;
        let height = work.bottom - work.top;
        if width <= 0 || height <= 0 {
            return;
        }
        let mut min = self.minimum(h, dpi, zoom);
        while zoom > 80 && (min[0] > width || min[1] > height) {
            zoom -= 10;
            min = self.minimum(h, dpi, zoom);
        }
        let mut lf = self.original;
        lf.lfHeight = (f64::from(lf.lfHeight) * self.factor(dpi, zoom)).round() as i32;
        unsafe {
            let font = CreateFontIndirectW(&lf);
            if font.is_null() {
                return;
            }
            let old = self.font.replace(font);
            self.changing.set(true);
            self.zoom.set(zoom);
            if IsZoomed(h) == 0 && IsIconic(h) == 0 {
                let extra = self
                    .extra
                    .get()
                    .map(|n| (n * self.factor(dpi, zoom)).round() as i32);
                let w = (min[0] + extra[0]).min(width);
                let ht = (min[1] + extra[1]).min(height);
                SetWindowPos(
                    h,
                    null_mut(),
                    r.left.clamp(work.left, work.right - w),
                    r.top.clamp(work.top, work.bottom - ht),
                    w,
                    ht,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            for &(id, ..) in ITEMS {
                SendDlgItemMessageW(h, id, WM_SETFONT, font as usize, 0);
            }
            self.arrange(h);
            self.changing.set(false);
            if !old.is_null() {
                DeleteObject(old);
            }
        }
    }
}

unsafe fn state(h: HWND) -> Option<Rc<Scale>> {
    unsafe {
        let ptr = GetWindowLongPtrW(h, GWLP_USERDATA) as *const Scale;
        if ptr.is_null() {
            return None;
        }
        // Resizing or sending a message can re-enter the dialog procedure.
        Rc::increment_strong_count(ptr);
        Some(Rc::from_raw(ptr))
    }
}

// Call only for this dialog. Child controls should not consume Ctrl+wheel.
pub(super) unsafe fn input(h: HWND, m: &MSG) -> bool {
    matches!(m.message, WM_KEYDOWN | WM_MOUSEWHEEL)
        && (m.hwnd == h || unsafe { IsChild(h, m.hwnd) } != 0)
        && unsafe { handle(h, m.message, m.wParam, m.lParam) }
}

// GWLP_USERDATA is reserved for this module until WM_NCDESTROY.
pub(super) unsafe fn handle(h: HWND, msg: u32, w: usize, l: isize) -> bool {
    if msg == WM_INITDIALOG {
        Scale::attach(h);
        return false;
    }
    if !matches!(
        msg,
        WM_NCDESTROY | WM_DPICHANGED | WM_SIZE | WM_GETMINMAXINFO | WM_KEYDOWN | WM_MOUSEWHEEL
    ) {
        return false;
    }
    unsafe {
        if msg == WM_NCDESTROY {
            let ptr = SetWindowLongPtrW(h, GWLP_USERDATA, 0) as *const Scale;
            if !ptr.is_null() {
                drop(Rc::from_raw(ptr));
            }
            return false;
        }
        let Some(s) = state(h) else { return false };
        let zoom = s.zoom.get();
        match msg {
            WM_SIZE if w != SIZE_MINIMIZED as usize => s.resized(h, w == SIZE_RESTORED as usize),
            WM_GETMINMAXINFO if l != 0 => {
                let [x, y] = s.minimum(h, GetDpiForWindow(h) as i32, zoom);
                (*(l as *mut MINMAXINFO)).ptMinTrackSize = POINT { x, y };
            }
            WM_DPICHANGED if l != 0 => s.change(h, zoom, *(l as *const RECT)),
            WM_MOUSEWHEEL if w & 8 != 0 => {
                let delta = s.wheel.get() + (w >> 16) as i16 as i32;
                s.wheel.set(delta % 120);
                if delta.abs() >= 120 {
                    s.change(h, (zoom + 10 * (delta / 120)).clamp(80, 180), bounds(h));
                }
            }
            WM_KEYDOWN if GetKeyState(VK_CONTROL as i32) < 0 => {
                let next = match w as u16 {
                    VK_ADD | VK_OEM_PLUS => (zoom + 10).min(180),
                    VK_SUBTRACT | VK_OEM_MINUS => (zoom - 10).max(80),
                    VK_0 | VK_NUMPAD0 => 100,
                    _ => return false,
                };
                s.wheel.set(0);
                s.change(h, next, bounds(h));
            }
            _ => return false,
        }
    }
    true
}

pub(super) unsafe fn set_default(h: HWND, value: Option<i32>) {
    let Some(s) = (unsafe { state(h) }) else {
        return;
    };
    let old = s.policy.get();
    s.policy.set(value.filter(|n| (48..=960).contains(n)));
    if old != s.policy.get() {
        s.change(h, s.zoom.get(), bounds(h));
    }
}
