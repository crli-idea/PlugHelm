// One window owner per thread. No host context, application commands or shared registry.
use std::{io, ptr::null_mut, sync::mpsc, thread};
use windows_sys::Win32::{
    Foundation::{HINSTANCE, HWND, POINT},
    System::LibraryLoader::*,
    UI::WindowsAndMessaging::*,
};

const CLOSE_THREAD: u32 = WM_APP + 0x7d;
pub type Ready = mpsc::SyncSender<usize>;

/// 将文本转换为带结尾空字符的 Win32 宽字符串。
pub fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

/// 按两个有符号 16 位坐标解包鼠标位置，保留副屏的负坐标。
pub fn mouse_point(pos: usize) -> POINT {
    POINT {
        x: pos as i16 as i32,
        y: (pos >> 16) as i16 as i32,
    }
}

/// 已有窗口的子控件操作，不接管窗口所有权。
pub struct Controls(pub HWND);
impl Controls {
    /// 内容填充完成后显示表单并激活，主窗口可指定恢复最小化状态。
    pub fn present(&self, mode: i32) {
        unsafe {
            ShowWindow(self.0, mode);
            SetForegroundWindow(self.0);
        }
    }

    /// 用宽字符串替换指定控件的文字。
    pub fn text(&self, id: i32, text: &str) {
        unsafe { SetDlgItemTextW(self.0, id, wide(text).as_ptr()) };
    }

    /// 启用或禁用子控件，防止任务执行期间重复提交。
    pub fn enable(&self, id: i32, enabled: bool) {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
        unsafe { EnableWindow(GetDlgItem(self.0, id), enabled.into()) };
    }

    /// 切换子控件的可见性，不改变其内容。
    pub fn show(&self, id: i32, visible: bool) {
        let mode = if visible { SW_SHOW } else { SW_HIDE };
        unsafe { ShowWindow(GetDlgItem(self.0, id), mode) };
    }
}

/// 按代码地址找到当前模块，供加载本模块的窗口资源。
pub fn module() -> io::Result<HINSTANCE> {
    let mut h = null_mut();
    let flags =
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    if unsafe { GetModuleHandleExW(flags, module as *const u16, &mut h) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(h)
}

/// 按资源编号和窗口过程创建非模态对话框。
///
/// # Safety
/// The caller supplies a live owner (or null) and the matching resource procedure.
pub unsafe fn create_dialog(owner: HWND, resource: u16, proc: DLGPROC) -> io::Result<HWND> {
    let dll = module()?;
    unsafe {
        let h = CreateDialogParamW(dll, resource as usize as _, owner, proc, 0);
        if h.is_null() {
            return Err(io::Error::last_os_error());
        }
        let icon = LoadIconW(dll, 1usize as _);
        if !icon.is_null() {
            for kind in [ICON_BIG, ICON_SMALL] {
                SendMessageW(h, WM_SETICON, kind as usize, icon as isize);
            }
        }
        Ok(h)
    }
}

/// 已显示时只激活；否则先让调用方重载数据，成功后才创建或复用隐藏表单。
///
/// # Safety
/// 句柄、资源和窗口过程须满足 create_dialog 的约束，且由当前窗口线程持有。
pub unsafe fn open_form(
    current: HWND,
    owner: HWND,
    resource: u16,
    proc: DLGPROC,
    prepare: impl FnOnce() -> io::Result<()>,
) -> io::Result<Option<HWND>> {
    if unsafe { IsWindowVisible(current) } != 0 {
        unsafe { SetForegroundWindow(current) };
        return Ok(None);
    }
    prepare()?;
    if current.is_null() {
        unsafe { create_dialog(owner, resource, proc) }.map(Some)
    } else {
        Ok(Some(current))
    }
}

/// 把确认消息转发给所有者，取消或关闭时隐藏表单。
///
/// # Safety
/// For an owned, modeless form. The owner receives the submit event outside this callback.
pub unsafe fn form_message(h: HWND, msg: u32, w: usize, submit: u32) -> isize {
    unsafe {
        match (msg, w as i32) {
            (WM_INITDIALOG, _) => return 1,
            (WM_CLOSE, _) | (WM_COMMAND, IDCANCEL) => ShowWindow(h, SW_HIDE),
            (WM_COMMAND, IDOK) => PostMessageW(GetWindow(h, GW_OWNER), submit, 0, 0),
            _ => return 0,
        };
    }
    1
}

/// Join on drop too: a callback must never outlive the DLL owning its window.
pub struct Task<T>(Option<thread::JoinHandle<thread::Result<T>>>);
impl<T> Default for Task<T> {
    /// 建立没有在途任务的工作槽。
    fn default() -> Self {
        Self(None)
    }
}
impl<T: Send + 'static> Task<T> {
    /// 判断是否仍有任务或结果等待回收。
    pub fn busy(&self) -> bool {
        self.0.is_some()
    }
    /// 任务成功入队后才更新进度文字，忙碌或启动失败时保留原提示。
    pub fn launch(
        &mut self,
        h: HWND,
        done: u32,
        status: (i32, &str),
        work: impl FnOnce() -> T + Send + 'static,
    ) -> io::Result<()> {
        self.submit(h as usize, done, work)?;
        Controls(h).text(status.0, status.1);
        Ok(())
    }

    /// 在空闲槽中启动后台任务，结束后向窗口线程投递完成通知。
    pub fn submit(
        &mut self,
        h: usize,
        done: u32,
        work: impl FnOnce() -> T + Send + 'static,
    ) -> io::Result<()> {
        if self.busy() {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        self.0 = Some(thread::Builder::new().spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work));
            unsafe {
                PostMessageW(h as HWND, done, 0, 0);
            }
            result
        })?);
        Ok(())
    }
    /// 取走任务并等待线程退出，保留失败或 panic 结果。
    pub fn take(&mut self) -> Option<thread::Result<T>> {
        Some(self.0.take()?.join().and_then(|result| result))
    }
}
impl<T: Send + 'static, E: From<&'static str> + Send + 'static> Task<Result<T, E>> {
    /// 取回业务结果，将工作线程异常转换为同一错误通道；没有待收任务时不改变界面。
    pub fn finish(&mut self) -> Option<Result<T, E>> {
        let result = self
            .take()?
            .unwrap_or_else(|_| Err("后台任务失败，请重试".into()));
        Some(result)
    }
}
impl<T> Drop for Task<T> {
    /// 回收尚未取得结果的工作线程，防止任务在模块卸载后继续执行。
    fn drop(&mut self) {
        if let Some(worker) = self.0.take() {
            let _ = worker.join();
        }
    }
}

pub struct WindowThread {
    hwnd: usize,
    worker: thread::JoinHandle<io::Result<()>>,
}

impl WindowThread {
    /// 启动窗口线程，等待初始化握手后才返回可用句柄。
    pub fn spawn(run: impl FnOnce(Ready) -> io::Result<()> + Send + 'static) -> Option<Self> {
        let (tx, rx) = mpsc::sync_channel(1);
        let worker = thread::Builder::new().spawn(move || run(tx)).ok()?;
        match rx.recv() {
            Ok(hwnd) => Some(Self { hwnd, worker }),
            Err(_) => {
                let _ = worker.join();
                None
            }
        }
    }

    /// 首次请求时创建线程，后续请求向同一线程发送显示消息。
    pub fn show(
        slot: &mut Option<Self>,
        message: u32,
        value: usize,
        run: impl FnOnce(Ready) -> io::Result<()> + Send + 'static,
    ) -> bool {
        if slot.is_none() {
            *slot = Self::spawn(run);
        }
        slot.as_ref()
            .is_some_and(|thread| thread.post(message, value))
    }

    /// 向仍在运行的窗口线程投递消息并报告是否成功。
    pub fn post(&self, message: u32, value: usize) -> bool {
        !self.worker.is_finished()
            && unsafe { PostMessageW(self.hwnd as HWND, message, value, 0) != 0 }
    }

    /// 请求退出并等待窗口线程结束，报告清理是否成功。
    pub fn close(self) -> bool {
        if !self.worker.is_finished() {
            unsafe {
                let h = self.hwnd as HWND;
                let popup = GetLastActivePopup(h);
                if !popup.is_null() && popup != h {
                    PostMessageW(popup, WM_CLOSE, 0, 0);
                }
                PostMessageW(h, WM_CANCELMODE, 0, 0);
                PostMessageW(h, CLOSE_THREAD, 0, 0);
            }
        }
        matches!(self.worker.join(), Ok(Ok(())))
    }
}

/// 通知创建方窗口已就绪，随后循环处理消息直到退出。
///
/// # Safety
/// Run on the owning thread with a live window. Return true for consumed messages.
pub unsafe fn pump(
    ready: Ready,
    hwnd: HWND,
    mut handle: impl FnMut(&mut MSG) -> bool,
) -> io::Result<()> {
    ready.send(hwnd as usize).map_err(io::Error::other)?;
    drop(ready);
    let mut msg = MSG::default();
    loop {
        match unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) } {
            -1 => return Err(io::Error::last_os_error()),
            0 => return Ok(()),
            _ if msg.hwnd == hwnd && msg.message == CLOSE_THREAD => return Ok(()),
            _ => {}
        }
        if !handle(&mut msg) {
            unsafe {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}
