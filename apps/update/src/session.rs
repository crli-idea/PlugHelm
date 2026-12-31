//! Hold the exact session Runtime and its Manager, never reopen a PID after shutdown.
use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    path::PathBuf,
};
use windows_sys::Win32::System::Threading::*;

pub(super) struct Process {
    pub image: PathBuf,
    handle: OwnedHandle,
}

impl Process {
    /// 按进程号打开并持有原进程句柄，避免等待期间进程号复用。
    pub fn open(pid: u32) -> io::Result<Self> {
        let raw = unsafe {
            OpenProcess(
                PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
                0,
                pid,
            )
        };
        if raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        let handle = unsafe { OwnedHandle::from_raw_handle(raw) };
        let mut buf = vec![0; 32768];
        let mut n = buf.len() as u32;
        if unsafe { QueryFullProcessImageNameW(raw, 0, buf.as_mut_ptr(), &mut n) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let image = PathBuf::from(String::from_utf16_lossy(&buf[..n as usize])).canonicalize()?;
        Ok(Self { image, handle })
    }

    /// 在规定时限内等待原进程退出，超时即返回错误。
    pub fn wait(&self) -> io::Result<()> {
        if unsafe { WaitForSingleObject(self.handle.as_raw_handle(), 15000) } != 0 {
            return Err(io::ErrorKind::TimedOut.into());
        }
        let mut code = 0;
        if unsafe { GetExitCodeProcess(self.handle.as_raw_handle(), &mut code) } == 0 {
            return Err(io::Error::last_os_error());
        }
        if code != 0 {
            return Err(io::Error::other("session cleanup failed"));
        }
        Ok(())
    }
}
