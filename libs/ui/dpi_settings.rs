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
