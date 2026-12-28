mod config;
mod discovery;
mod host;
mod protocol;
mod router;
mod runtime;

use serde_json::json;
use std::{env, path::PathBuf, process::ExitCode};

type Result<T> = std::result::Result<T, String>;

fn main() -> ExitCode {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() else {
        return ExitCode::FAILURE;
    };
    let status = runtime.block_on(run());
    // After managed children finish, a redirected stdin read may still block on an open terminal.
    runtime.shutdown_timeout(std::time::Duration::from_millis(500));
    status
}

async fn run() -> ExitCode {
    let mut args = env::args_os().skip(1).peekable();
    let root = if args.next_if(|a| a == "--root").is_some() {
        args.next().map(PathBuf::from)
    } else {
        env::current_exe().ok().and_then(|p| p.parent().map(PathBuf::from))
    };
    let Some(root) = root else { return ExitCode::FAILURE };
    let op = args.next().unwrap_or_else(|| "list".into());
    let output = match op.to_str() {
        Some("help" | "--help" | "-h") => {
            println!(
                "plughelm [--root DIR] [list | serve [--local] | daemon | request JSON]\nserve: list refresh status enable disable access grant revoke start stop restart reload call config preview commit stage exit"
            );
            return ExitCode::SUCCESS;
        }
        Some("--version") => Ok(json!({"version":env!("CARGO_PKG_VERSION"),"protocol":2})),
        Some("list") if args.len() == 0 => host::list(&root),
        Some("request") if args.len() == 1 => host::once(&root, &args.next().unwrap().to_string_lossy()).await,
        Some("serve" | "daemon") => {
            let daemon = op == "daemon";
            let local = daemon || args.next_if(|s| s == "--local").is_some();
            if args.len() != 0 {
                return ExitCode::FAILURE;
            }
            match host::serve(&root, local, daemon).await {
                Ok(()) => return ExitCode::SUCCESS,
                Err(error) => Err(error),
            }
        }
        _ => Err("invalid_arguments".into()),
    };
    match output {
        Ok(value) => {
            println!("{}", value);
            ExitCode::SUCCESS
        }
        Err(error) => {
            eprintln!("{}", json!({"error":error}));
            ExitCode::FAILURE
        }
    }
}
