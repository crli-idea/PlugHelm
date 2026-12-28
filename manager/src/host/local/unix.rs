use std::{
    fs, io,
    os::{
        linux::net::SocketAddrExt,
        unix::{
            fs::MetadataExt,
            net::{SocketAddr, UnixListener as Listener},
        },
    },
    path::{Path, PathBuf},
};
use tokio::net::{UnixListener, UnixStream as Socket};
pub type Channel = Socket;
pub struct Server(UnixListener);
impl Server {
    pub fn new(root: &Path) -> crate::Result<Self> {
        let uid = fs::metadata("/proc/self").map_err(|_| "uid")?.uid();
        let hash = root
            .as_os_str()
            .as_encoded_bytes()
            .iter()
            .fold(0xcbf29ce484222325u64, |h, b| {
                (h ^ u64::from(*b)).wrapping_mul(0x100000001b3)
            });
        let addr =
            SocketAddr::from_abstract_name(format!("plughelm-{uid}-{hash:016x}")).map_err(|_| "socket_address")?;
        let listener = Listener::bind_addr(&addr).map_err(|_| "socket_bind")?;
        listener.set_nonblocking(true).map_err(|_| "socket_mode")?;
        Ok(Self(UnixListener::from_std(listener).map_err(|_| "socket_register")?))
    }
    pub async fn accept(&self) -> io::Result<Channel> {
        self.0.accept().await.map(|p| p.0)
    }
}
pub fn identity(io: &Channel) -> crate::Result<PathBuf> {
    let cred = io.peer_cred().map_err(|_| "peer")?;
    if cred.uid() != fs::metadata("/proc/self").map_err(|_| "uid")?.uid() {
        return Err("denied".into());
    }
    let pid = cred.pid().ok_or("pid")?;
    fs::read_link(format!("/proc/{pid}/exe")).map_err(|_| "peer".into())
}
