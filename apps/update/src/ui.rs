use crate::remote::{self, Installed};
use std::{sync::Mutex, thread};
use windows_sys::Win32::{Foundation::*, System::LibraryLoader::*, UI::WindowsAndMessaging::*};

const DONE: u32 = WM_APP + 1;
const CHECK: usize = 20;
static RUNNING: Mutex<Option<thread::JoinHandle<()>>> = Mutex::new(None);
static INSTALLED: Mutex<Vec<Installed>> = Mutex::new(Vec::new());
static RESULTS: Mutex<Option<Vec<String>>> = Mutex::new(None);

pub fn show(installed: Vec<Installed>) {
    *INSTALLED.lock().unwrap() = installed.clone();
    let mut slot = RUNNING.lock().unwrap();
    if slot.is_some() { return; }
    *slot = thread::Builder::new().name("plughelm-update-ui".into()).spawn(move || run(installed)).ok();
}

pub fn stop() {
    if let Some(worker) = RUNNING.lock().unwrap().take() { let _ = worker.join(); }
}

fn text(hwnd: HWND, id: i32, value: &str) { unsafe { let wide: Vec<u16> = value.encode_utf16().chain([0]).collect(); SetDlgItemTextW(hwnd, id, wide.as_ptr()); } }
fn list(hwnd: HWND, rows: &[String]) {
    unsafe { let box_ = GetDlgItem(hwnd, 10); SendMessageW(box_, LB_RESETCONTENT, 0, 0); for row in rows { let wide: Vec<u16> = row.encode_utf16().chain([0]).collect(); SendMessageW(box_, LB_ADDSTRING, 0, wide.as_ptr() as isize); } }
}

unsafe extern "system" fn dialog(hwnd: HWND, msg: u32, w: WPARAM, _: LPARAM) -> isize {
    match msg {
        WM_INITDIALOG => 1,
        WM_COMMAND if w == IDCANCEL as usize || w == 2 => { unsafe { PostMessageW(hwnd, WM_CLOSE, 0, 0); } 1 },
        WM_COMMAND if w == CHECK => {
            let apps = INSTALLED.lock().unwrap().clone();
            let hwnd = hwnd as usize;
            thread::spawn(move || { let result = remote::check(&apps).map(|v| v.into_iter().map(|c| { let _ = (&c.url, &c.files); format!("{}  {}  {}", c.id, c.version, c.asset) }).collect::<Vec<_>>()).unwrap_or_else(|e| vec![format!("检查失败：{e}")]); *RESULTS.lock().unwrap() = Some(result); unsafe { PostMessageW(hwnd as HWND, DONE, 0, 0); } });
            text(hwnd as HWND, 15, "正在检查更新…"); 1
        }
        DONE => { if let Some(rows) = RESULTS.lock().unwrap().take() { list(hwnd, &rows); text(hwnd, 15, "检查完成"); } 1 }
        WM_CLOSE => { unsafe { ShowWindow(hwnd, SW_HIDE); } 1 },
        WM_DESTROY => { unsafe { PostQuitMessage(0); } 1 },
        _ => 0,
    }
}

fn run(installed: Vec<Installed>) {
    unsafe {
        let instance = GetModuleHandleW(std::ptr::null());
        let hwnd = CreateDialogParamW(instance, 101usize as _, std::ptr::null_mut(), Some(dialog), 0);
        if hwnd.is_null() { return; }
        let rows: Vec<String> = installed.iter().map(|a| format!("{}  {}", a.id, a.version)).collect();
        list(hwnd, &rows); text(hwnd, 15, "选择检查更新以查询 GitHub Release"); ShowWindow(hwnd, SW_SHOW); SetForegroundWindow(hwnd);
        let mut message = MSG::default();
        while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 { if IsDialogMessageW(hwnd, &message) == 0 { TranslateMessage(&message); DispatchMessageW(&message); } }
    }
}
