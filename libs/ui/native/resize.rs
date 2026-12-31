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
    /// 释放缩放时创建的替代字体，保留窗口原有字体。
    fn drop(&mut self) {
        if !self.font.get().is_null() {
            unsafe { DeleteObject(self.font.get()) };
        }
    }
}

/// 读取窗口在屏幕坐标中的外框。
fn bounds(h: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe { GetWindowRect(h, &mut r) };
    r
}

/// 取得客户区的可用宽度和高度。
fn client(h: HWND) -> [i32; 2] {
    let mut r = RECT::default();
    unsafe { GetClientRect(h, &mut r) };
    [r.right, r.bottom]
}

/// 取得窗口所在显示器的可用工作区。
fn work_area(h: HWND) -> RECT {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut info) };
    info.rcWork
}

impl Scale {
    /// 记录窗口初始布局、字体和缩放基准，绑定到当前窗口。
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

    /// 把有效 DPI 和用户缩放比例合并为布局倍率。
    fn factor(&self, dpi: i32, zoom: i32) -> f64 {
        let dpi = self.policy.get().unwrap_or(dpi);
        (dpi * zoom) as f64 / (self.dpi * 100) as f64
    }

    /// 计算当前缩放下容纳控件及非客户区所需的最小窗口尺寸。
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

    /// 按当前客户区、倍率和伸展规则重新排布控件。
    fn arrange(&self, h: HWND, restored: bool) {
        let size = client(h);
        let scale = self.factor(unsafe { GetDpiForWindow(h) } as i32, self.zoom.get());
        // Only a manual resize changes the reference dimensions; avoid cumulative rounding.
        if restored {
            self.extra.set(std::array::from_fn(|i| {
                (size[i] as f64 / scale - self.client[i] as f64).max(0.0)
            }));
        }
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
                let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOREDRAW;
                SetWindowPos(item, null_mut(), x, y, w, hgt, flags);
            }
        }
        unsafe {
            let flags = RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN;
            RedrawWindow(h, std::ptr::null(), null_mut(), flags)
        };
    }

    /// 仅在有效 DPI 改变时重新布局，保留手动缩放比例。
    fn refresh_dpi(&self, h: HWND, previous: Option<i32>) {
        if self.policy.get() != previous {
            self.change(h, self.zoom.get(), bounds(h));
        }
    }

    /// 根据新倍率和建议位置调整窗口，使其适合当前工作区。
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
                let x = r.left.clamp(work.left, work.right - w);
                let y = r.top.clamp(work.top, work.bottom - ht);
                SetWindowPos(h, null_mut(), x, y, w, ht, SWP_NOZORDER | SWP_NOACTIVATE);
            }
            for &(id, ..) in ITEMS {
                SendDlgItemMessageW(h, id, WM_SETFONT, font as usize, 0);
            }
            self.arrange(h, false);
            self.changing.set(false);
            if !old.is_null() {
                DeleteObject(old);
            }
        }
    }
}

/// 借用窗口绑定的缩放状态，未初始化或已销毁时返回空。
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

/// 在子控件消费消息前识别本窗口的缩放快捷键。
pub(super) unsafe fn input(h: HWND, m: &MSG) -> bool {
    matches!(m.message, WM_KEYDOWN | WM_MOUSEWHEEL)
        && (m.hwnd == h || unsafe { IsChild(h, m.hwnd) } != 0)
        && unsafe { handle(h, m.message, m.wParam, m.lParam) }
}

// GWLP_USERDATA is reserved for this module until WM_NCDESTROY.
/// 处理窗口初始化、缩放和尺寸变化，销毁时移除绑定状态。
pub(crate) unsafe fn handle(h: HWND, msg: u32, w: usize, l: isize) -> bool {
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
            WM_SIZE if !s.changing.get() && w != SIZE_MINIMIZED as usize => {
                s.arrange(h, w == SIZE_RESTORED as usize)
            }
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

/// 更新继承的 DPI 并按当前策略重新计算布局。
pub(crate) unsafe fn set_default(h: HWND, value: Option<i32>) {
    let Some(s) = (unsafe { state(h) }) else {
        return;
    };
    let old = s.policy.get();
    s.policy.set(value.filter(|n| (48..=960).contains(n)));
    s.refresh_dpi(h, old);
}

/// 判断窗口显示或重新激活时是否需要重新查询默认缩放。
pub(super) fn needs_default(msg: u32, w: usize) -> bool {
    (msg == WM_SHOWWINDOW && w != 0) || (msg == WM_ACTIVATE && w as u16 != 0)
}
