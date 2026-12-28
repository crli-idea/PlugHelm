use std::{
    io,
    os::windows::{
        ffi::OsStringExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::{Path, PathBuf},
};
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use windows_sys::Win32::{
    Foundation::HANDLE,
    Security::*,
    System::{Pipes::GetNamedPipeClientProcessId, Threading::*},
};
pub type Channel = NamedPipeServer;
pub struct Server(Channel, String);
impl Server {
    pub fn new(root: &Path) -> crate::Result<Self> {
        let hash = root
            .to_string_lossy()
            .to_lowercase()
            .bytes()
            .fold(0xcbf29ce484222325u64, |h, b| {
                (h ^ u64::from(b)).wrapping_mul(0x100000001b3)
            });
        let name = format!(r"\\.\pipe\plughelm-{hash:016x}");
        let pipe = ServerOptions::new()
            .first_pipe_instance(true)
            .reject_remote_clients(true)
            .create(&name)
            .map_err(|_| "pipe_create")?;
        Ok(Self(pipe, name))
    }
    pub async fn accept(&mut self) -> io::Result<Channel> {
        self.0.connect().await?;
        let next = ServerOptions::new().reject_remote_clients(true).create(&self.1)?;
        Ok(std::mem::replace(&mut self.0, next))
    }
}

fn user(process: HANDLE, buf: &mut [usize; 32]) -> crate::Result<PSID> {
    let mut token = std::ptr::null_mut();
    let mut size = 0;
    unsafe {
        if OpenProcessToken(process, TOKEN_QUERY, &mut token) == 0 {
            return Err("token".into());
        }
        let _guard = OwnedHandle::from_raw_handle(token);
        if GetTokenInformation(
            token,
            TokenUser,
            buf.as_mut_ptr().cast(),
            std::mem::size_of_val(buf) as u32,
            &mut size,
        ) == 0
        {
            return Err("user".into());
        }
        Ok((*buf.as_ptr().cast::<TOKEN_USER>()).User.Sid)
    }
}
pub fn identity(io: &Channel) -> crate::Result<PathBuf> {
    let mut pid = 0;
    unsafe {
        if GetNamedPipeClientProcessId(io.as_raw_handle(), &mut pid) == 0 {
            return Err("pid".into());
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return Err("peer".into());
        }
        let _guard = OwnedHandle::from_raw_handle(process);
        let (mut a, mut b) = ([0; 32], [0; 32]);
        if EqualSid(user(process, &mut a)?, user(GetCurrentProcess(), &mut b)?) == 0 {
            return Err("denied".into());
        }
        let mut path = vec![0u16; 32768];
        let mut n = path.len() as u32;
        if QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut n) == 0 {
            return Err("image".into());
        }
        PathBuf::from(std::ffi::OsString::from_wide(&path[..n as usize]))
            .canonicalize()
            .map_err(|_| "path".into())
    }
}
