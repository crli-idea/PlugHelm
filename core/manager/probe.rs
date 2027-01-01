use plughelm_protocol::{EXIT, HELLO, Reply, diagnostic, request};
use std::{
    env::consts::EXE_SUFFIX,
    io,
    path::Path,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(5);
const SHUTDOWN: Duration = Duration::from_secs(10);
pub struct Runtime {
    child: Child,
    sender: Option<mpsc::SyncSender<(u8, String)>>,
    replies: mpsc::Receiver<Reply>,
}

impl Runtime {
    /// 启动子进程并通过独占管道握手，确认协议可用后才交给会话。
    pub fn spawn(root: &Path, standalone: bool) -> io::Result<Self> {
        let executable = root.join(format!("plughelm-runtime{EXE_SUFFIX}"));
        let mut child = Command::new(&executable)
            .arg(if standalone { "--run" } else { "--stdio" })
            .env("PH_MANAGER_EXE", std::env::current_exe()?)
            .env("PH_MANAGER_PID", std::process::id().to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .map_err(|error| {
                diagnostic::record(
                    "manager",
                    "runtime_spawn_failed",
                    format!("path={} error={error}", executable.display()),
                );
                error
            })?;
        diagnostic::record(
            "manager",
            "runtime_spawned",
            format!("pid={} standalone={standalone}", child.id()),
        );
        let mut output = child.stdin.take().unwrap();
        let mut input = child.stdout.take().unwrap();
        let (tx, rx) = mpsc::sync_channel::<(u8, String)>(1);
        let (send, replies) = mpsc::channel();
        let log_root = root.to_owned();
        thread::Builder::new()
            .spawn(move || {
                for id in 1..=u32::MAX {
                    let Ok((op, payload)) = rx.recv() else { break };
                    let reply = match request(&mut input, &mut output, id, op, &payload) {
                        Ok(reply) => reply,
                        Err(error) => {
                            diagnostic::write(
                                &log_root,
                                "manager",
                                "runtime_pipe_error",
                                &format!("op={op} error={error}"),
                            );
                            break;
                        }
                    };
                    if send.send(reply).is_err() || op == EXIT {
                        break;
                    }
                }
            })
            .map_err(|error| {
                diagnostic::record("manager", "runtime_thread_failed", error.to_string());
                error
            })?;
        let mut runtime = Self {
            child,
            sender: Some(tx),
            replies,
        };
        if runtime.call(HELLO, "") != Ok(runtime.child.id().to_string()) {
            // No modules have been loaded at this point.
            diagnostic::record(
                "manager",
                "runtime_handshake_failed",
                runtime.child.id().to_string(),
            );
            runtime.sender.take();
            let _ = runtime.child.kill();
            runtime.child.wait()?;
            return Err(io::Error::other("runtime handshake"));
        }
        Ok(runtime)
    }

    /// 仅在通道有效且子进程存活时返回其进程号。
    pub fn pid(&mut self) -> Reply {
        if self.sender.is_some() && matches!(self.child.try_wait(), Ok(None)) {
            Ok(self.child.id().to_string())
        } else {
            Err("runtime_unavailable")
        }
    }

    /// 发送一次带序号的请求并等待对应回复。
    pub fn call(&mut self, op: u8, payload: &str) -> Reply {
        self.exchange(op, payload, TIMEOUT)
    }

    /// 限制往返等待时间；超时后断开连接，防止迟到的回复串入下一次请求。
    fn exchange(&mut self, op: u8, payload: &str, timeout: Duration) -> Reply {
        let Some(pipe) = self.sender.as_ref() else {
            diagnostic::record(
                "manager",
                "runtime_disconnected",
                format!("op={op} sender_missing"),
            );
            return Err("runtime_unavailable");
        };
        if pipe.try_send((op, payload.into())).is_err() {
            diagnostic::record("manager", "runtime_disconnected", format!("op={op}"));
        } else if let Ok(reply) = self.replies.recv_timeout(timeout) {
            return reply;
        } else {
            diagnostic::record(
                "manager",
                "runtime_timeout",
                format!("op={op} timeout_ms={}", timeout.as_millis()),
            );
        }
        // A late response must never satisfy a later request.
        self.sender.take();
        Err("runtime_unavailable")
    }

    /// 请求正常退出并等待子进程结束，退出和等待共用一个时限。
    pub fn finish(&mut self) -> Reply {
        let pid = self.child.id().to_string();
        // EXIT reply and process termination share a single deadline.
        let deadline = Instant::now() + SHUTDOWN;
        let ack = self.exchange(EXIT, "", SHUTDOWN);
        self.sender.take();
        while Instant::now() < deadline {
            if let Ok(Some(status)) = self.child.try_wait() {
                ack?;
                return if status.success() {
                    diagnostic::record("manager", "runtime_stopped", format!("pid={pid}"));
                    Ok(pid)
                } else {
                    diagnostic::record(
                        "manager",
                        "runtime_exit_failed",
                        format!("pid={pid} status={status}"),
                    );
                    Err("runtime_unavailable")
                };
            }
            thread::sleep(Duration::from_millis(10));
        }
        diagnostic::record("manager", "runtime_shutdown_timeout", format!("pid={pid}"));
        Err("shutdown_timeout")
    }
}
