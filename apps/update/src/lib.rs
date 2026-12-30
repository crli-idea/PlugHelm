mod packages;
mod platform;
#[path = "../layout_resize.rs"]
mod resize;
mod service;
pub mod settings;
pub mod source;
mod window;
type Result<T> = std::result::Result<T, &'static str>;
use service::{Report, STOP, Session, Work};
use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    thread,
};
use windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW;

#[derive(Default)]
struct Reports {
    hwnd: AtomicUsize,
    messages: Mutex<BTreeMap<String, Report>>,
}
impl Reports {
    fn post(&self, msg: u32) -> bool {
        let h = self.hwnd.load(Ordering::Acquire);
        h != 0 && unsafe { PostMessageW(h as _, msg, 0, 0) != 0 }
    }
    fn record(&self, report: Report) {
        let changed = report.status == "已完成";
        self.messages
            .lock()
            .unwrap()
            .insert(report.id.clone(), report);
        self.post(if changed {
            window::CHANGED
        } else {
            window::RESULT
        });
    }
}
struct Instance {
    data: PathBuf,
    session: Session,
    tx: mpsc::SyncSender<Work>,
    reports: Arc<Reports>,
    worker: thread::JoinHandle<()>,
    view: Option<thread::JoinHandle<()>>,
}
impl Instance {
    fn start(data: PathBuf, session: Session) -> Option<Self> {
        if !data.is_absolute() || data.parent().is_none() {
            return None;
        }
        STOP.store(false, Ordering::Release);
        let (tx, rx) = mpsc::sync_channel(8);
        let reports = Arc::new(Reports::default());
        let output = reports.clone();
        let dir = data.clone();
        let worker = thread::Builder::new()
            .spawn(move || service::run(session, dir, rx, |r| output.record(r)))
            .ok()?;
        Some(Self {
            data,
            session,
            tx,
            reports,
            worker,
            view: None,
        })
    }
    fn show(&mut self) -> bool {
        if self.view.is_none() {
            let session = self.session;
            let (data, tx, reports) = (self.data.clone(), self.tx.clone(), self.reports.clone());
            let (ready, rx) = mpsc::sync_channel(1);
            let Ok(view) = thread::Builder::new()
                .spawn(move || window::run(session, data, tx, reports, ready))
            else {
                return false;
            };
            if rx.recv().is_err() {
                let _ = view.join();
                return false;
            }
            self.view = Some(view);
        }
        self.reports.post(window::SHOW)
    }
    fn stop(self) -> bool {
        STOP.store(true, Ordering::Release);
        let mut ok = true;
        if let Some(view) = self.view {
            self.reports.post(window::CLOSE);
            ok = view.join().is_ok();
        }
        drop(self.tx);
        self.worker.join().is_ok() && ok
    }
}

static STATE: Mutex<(Option<Session>, Option<Instance>)> = Mutex::new((None, None));
/// # Safety
/// The caller lends the v1 context or UTF-8 argument until this call returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn plughelm_v1(op: u32, data: *const u8, len: usize) -> i32 {
    let ok = std::panic::catch_unwind(|| {
        let mut state = STATE.lock().unwrap();
        let (ctx, instance) = &mut *state;
        if len > 65536 || (len > 0 && data.is_null()) {
            return false;
        }
        if op == 4 && len == size_of::<Session>() && ctx.is_none() && instance.is_none() {
            *ctx = Some(unsafe { data.cast::<Session>().read_unaligned() });
            return true;
        }
        let raw = if len > 0 {
            unsafe { std::slice::from_raw_parts(data, len) }
        } else {
            &[]
        };
        match op {
            1 if instance.is_none() => {
                let (Some(session), Ok(path)) = (ctx.take(), std::str::from_utf8(raw)) else {
                    return false;
                };
                *instance = Instance::start(path.into(), session);
                instance.is_some()
            }
            2 => instance.as_mut().is_some_and(|app| match raw {
                b"settings" => app.show(),
                b"check" => app
                    .tx
                    .try_send(Work::Batch {
                        install: false,
                        checked: None,
                    })
                    .is_ok(),
                _ => false,
            }),
            3 => instance.take().is_some_and(Instance::stop),
            _ => false,
        }
    });
    i32::from(!matches!(ok, Ok(true)))
}
