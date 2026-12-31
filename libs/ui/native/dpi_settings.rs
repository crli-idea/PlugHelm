#[derive(Default)]
struct WindowDpi {
    default: Cell<Option<i32>>,
    preference: std::cell::OnceCell<Dpi>,
}
impl WindowDpi {
    /// 更新继承值，不覆盖窗口自己的缩放设置。
    fn set(&self, value: Option<i32>) {
        self.default.set(value);
    }
    /// 按窗口偏好决定使用固定值、继承值还是系统缩放。
    fn get(&self) -> Option<i32> {
        self.preference
            .get()
            .map_or(Policy::Inherit, Dpi::mode)
            .resolve(self.default.get())
    }
}

// Each owner supplies the private path and a value obtained through its own session.
/// 绑定私有偏好文件并恢复该窗口上次保存的缩放策略。
pub(super) unsafe fn remember_dpi(h: HWND, file: PathBuf) {
    let Some(s) = (unsafe { state(h) }) else {
        return;
    };
    if let Ok(pref) = Dpi::load(file) {
        let _ = s.policy.preference.set(pref);
        s.refresh_dpi(h, None);
    }
}

/// 填充缩放选项并选中当前策略。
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

/// 保存下拉框中的选择，成功后将新策略应用到窗口。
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
    s.refresh_dpi(h, old);
    Ok(())
}
