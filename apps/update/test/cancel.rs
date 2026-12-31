use super::*;
use std::{
    io::{Read, Write},
    net::TcpListener,
    thread,
    time::Instant,
};

/// 验证取消能中断等待响应头和读取响应体两个阶段。
#[test]
fn cancellation_interrupts_headers_and_body() {
    for partial in [false, true] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/release.zip", listener.local_addr().unwrap());
        let (stop, signal) = watch::channel(false);
        let mut feed = Feed::new(&signal).unwrap();
        feed.client = Client::builder().no_proxy().build().unwrap();
        let worker = thread::spawn(move || feed.get(&url, 60, 1024));
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        let mut request = [0; 1024];
        assert!(stream.read(&mut request).unwrap() > 0);
        if partial {
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 128\r\n\r\nx")
                .unwrap();
        }
        thread::sleep(Duration::from_millis(100));
        let start = Instant::now();
        stop.send_replace(true);
        assert_eq!(
            worker.join().unwrap().unwrap_err().to_string(),
            "操作已取消"
        );
        assert!(start.elapsed() < Duration::from_secs(2));
    }
}
