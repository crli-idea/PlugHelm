// Isolated stand-in for a broken Runtime, never included in a Core build.
use std::{
    env,
    io::{Read, Write},
    thread,
    time::Duration,
};

/// 模拟协议或退出异常的运行端，验证管理端的失败处理。
fn main() {
    let mut frame = [0; 12];
    std::io::stdin().read_exact(&mut frame).unwrap();
    if env::current_exe().unwrap().with_file_name("stall").exists() {
        thread::sleep(Duration::from_secs(15));
        return;
    }
    frame[3] = 128;
    let pid = "0".repeat(std::process::id().to_string().len());
    frame[8..].copy_from_slice(&(pid.len() as u32).to_be_bytes());
    let mut out = std::io::stdout().lock();
    out.write_all(&frame).unwrap();
    out.write_all(pid.as_bytes()).unwrap();
}
