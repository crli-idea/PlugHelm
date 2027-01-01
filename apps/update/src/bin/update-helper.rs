#![cfg_attr(windows, windows_subsystem = "windows")]
use logic::install::Job;
use std::{
    fs,
    io::{self, BufRead, Read, Write},
    path::PathBuf,
    process::{Command, Stdio},
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, WAIT_OBJECT_0},
    System::Threading::{OpenProcess, WaitForMultipleObjects},
};

/// Capture both handles before acknowledging readiness. A broken pipe never authorizes a replacement.
fn main() -> io::Result<()> {
    let folder = PathBuf::from(
        std::env::args_os()
            .nth(1)
            .ok_or(io::ErrorKind::InvalidInput)?,
    );
    let mut input = io::stdin().lock();
    let mut line = String::new();
    input.read_line(&mut line)?;
    let (job, session): (Job, serde_json::Value) = serde_json::from_str(&line)?;
    let mut handles = vec![];
    for key in ["manager", "runtime"] {
        let pid = session[key].as_u64().ok_or(io::ErrorKind::InvalidInput)?;
        let handle = unsafe { OpenProcess(0x00100000, 0, pid as u32) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        handles.push(handle);
    }
    io::stdout().write_all(&[1])?;
    io::stdout().flush()?;
    let mut start = [0];
    input.read_exact(&mut start)?;
    if start != [1] {
        return Err(io::ErrorKind::Interrupted.into());
    }
    let result = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 1, 25000) };
    for handle in handles {
        unsafe {
            CloseHandle(handle);
        }
    }
    if result != WAIT_OBJECT_0 {
        fs::write(folder.join("failure.log"), "会话退出超时，未替换程序")?;
        return Err(io::ErrorKind::TimedOut.into());
    }
    let result = job.apply(None);
    if let Err(e) = &result {
        let _ = fs::write(folder.join("failure.log"), format!("{e:#}"));
    }
    Command::new(&job.manager)
        .arg("--run")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()?;
    if result.is_ok() {
        job.clean(&folder)?;
    }
    result.map_err(io::Error::other)
}
