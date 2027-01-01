use std::{
    fs::OpenOptions,
    io::Write,
    path::PathBuf,
    slice,
    str,
    sync::{Mutex, OnceLock},
};

static DATA: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();

#[unsafe(no_mangle)]
pub unsafe extern "C" fn plughelm_v1(
    operation: u32,
    data: *const u8,
    size: usize,
    _output: *mut u8,
    _capacity: usize,
    _written: *mut usize,
) -> i32 {
    let bytes = unsafe { slice::from_raw_parts(data, size) };
    match operation {
        plughelm_sdk::START => {
            let Some(separator) = bytes.iter().position(|byte| *byte == 0) else {
                return 1;
            };
            let directory = &bytes[..separator];
            let Ok(directory) = str::from_utf8(directory) else {
                return 1;
            };
            let data = DATA.get_or_init(|| Mutex::new(None));
            *data.lock().map_err(|_| ()).unwrap() = Some(PathBuf::from(directory));
            0
        }
        plughelm_sdk::CALL => {
            if bytes != b"ping" {
                return 1;
            }
            let data = DATA.get_or_init(|| Mutex::new(None));
            let guard = data.lock().map_err(|_| ()).unwrap();
            let Some(path) = guard.as_ref() else {
                return 1;
            };
            let Ok(mut file) = OpenOptions::new()
                .create(true)
                .append(true)
                .open(path.join("events.log"))
            else {
                return 1;
            };
            file.write_all(b"ping\n").map_or(1, |_| 0)
        }
        plughelm_sdk::STOP => {
            let data = DATA.get_or_init(|| Mutex::new(None));
            *data.lock().map_err(|_| ()).unwrap() = None;
            0
        }
        _ => 1,
    }
}
