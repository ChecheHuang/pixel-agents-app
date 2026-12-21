//! 本機的 webhook 接收端：只聽 127.0.0.1，外面的請求由 devtunnel 轉進來。
//! 只收 POST /line，讀完先回 200 再交給 on_webhook 在別的執行緒處理（LINE 要求很快回應，不然會當成失敗）。
//! accept 是阻塞的（閒置時不吃 CPU）；要停的時候設 stop 旗標，再自己連一下把 accept 叫醒。

use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};

pub const WEBHOOK_PATH: &str = "/line";
const SIGNATURE_HEADER: &str = "x-line-signature";
/// 一次 webhook 最多這麼大（文字訊息上限 5000 字，一次可能好幾則事件）
const MAX_BODY_BYTES: usize = 1 << 20;
const MAX_HEAD_BYTES: usize = 16 << 10;
/// 一個請求從開始到收齊的總時間（不是每次 read 重算，慢速連線才佔不久）
const READ_TIMEOUT: Duration = Duration::from_secs(10);
/// 同時處理的連線上限：網址一旦被人知道，不能讓亂連的把執行緒開光
const MAX_CONNECTIONS: usize = 16;
static ACTIVE_CONNECTIONS: AtomicUsize = AtomicUsize::new(0);

pub struct Webhook {
    pub body: Vec<u8>,
    pub signature: String,
}

pub struct Receiver {
    address: SocketAddr,
    stop: Arc<AtomicBool>,
}

impl Receiver {
    pub fn stop(self) {
        self.stop.store(true, Ordering::SeqCst);
        // 叫醒阻塞中的 accept，它看到旗標就結束
        let _ = TcpStream::connect_timeout(&self.address, Duration::from_secs(1));
    }
}

/// 綁不上（例如另一個工坊已經在用這個連接埠）就回 Err；同一台電腦只會有一個接收端
pub fn start(Start { port, on_webhook }: Start) -> Result<Receiver, String> {
    let listener = TcpListener::bind(("127.0.0.1", port)).map_err(|e| format!("本機連接埠 {port} 開不起來（可能另一個工坊已經開了 LINE 遙控）：{e}"))?;
    let address = listener.local_addr().map_err(|e| e.to_string())?;
    let stop = Arc::new(AtomicBool::new(false));
    let should_stop = stop.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            if should_stop.load(Ordering::SeqCst) {
                break;
            }
            let Ok(stream) = stream else { continue };
            if ACTIVE_CONNECTIONS.fetch_add(1, Ordering::SeqCst) >= MAX_CONNECTIONS {
                ACTIVE_CONNECTIONS.fetch_sub(1, Ordering::SeqCst);
                continue;
            }
            let on_webhook = on_webhook.clone();
            std::thread::spawn(move || {
                handle(stream, on_webhook.as_ref());
                ACTIVE_CONNECTIONS.fetch_sub(1, Ordering::SeqCst);
            });
        }
    });
    Ok(Receiver { address, stop })
}

pub struct Start {
    pub port: u16,
    pub on_webhook: Arc<dyn Fn(Webhook) + Send + Sync>,
}

/// 挑一個現在沒人用的連接埠（第一次啟用時用，之後固定用同一個，網址才不會變）
pub fn free_port() -> Result<u16, String> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("找不到可用的連接埠：{e}"))?;
    Ok(listener.local_addr().map_err(|e| e.to_string())?.port())
}

fn header_value(Lookup { head, name }: Lookup) -> Option<String> {
    head.lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(key, _)| key.trim().eq_ignore_ascii_case(name))
        .map(|(_, value)| value.trim().to_owned())
}

struct Lookup<'a> {
    head: &'a str,
    name: &'a str,
}

fn is_webhook_request(head: &str) -> bool {
    let mut parts = head.lines().next().unwrap_or_default().split_whitespace();
    let (Some(method), Some(target)) = (parts.next(), parts.next()) else {
        return false;
    };
    method == "POST" && target.split('?').next() == Some(WEBHOOK_PATH)
}

/// 讀到 head 結束（空行）再照 Content-Length 讀 body；太大或格式不對回 None
fn read_request(stream: &mut TcpStream) -> Option<(String, Vec<u8>)> {
    let mut data = Vec::new();
    let mut buffer = [0u8; 8192];
    let deadline = std::time::Instant::now() + READ_TIMEOUT;
    loop {
        if let Some(end) = data.windows(4).position(|window| window == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&data[..end]).into_owned();
            let length = header_value(Lookup { head: &head, name: "content-length" }).and_then(|value| value.parse::<usize>().ok()).unwrap_or(0);
            if length > MAX_BODY_BYTES {
                return None;
            }
            let body_start = end + 4;
            if data.len() >= body_start + length {
                return Some((head, data[body_start..body_start + length].to_vec()));
            }
        } else if data.len() > MAX_HEAD_BYTES {
            return None;
        }
        let remaining = deadline.checked_duration_since(std::time::Instant::now())?;
        let _ = stream.set_read_timeout(Some(remaining));
        match stream.read(&mut buffer) {
            Ok(count) if count > 0 => data.extend_from_slice(&buffer[..count]),
            _ => return None,
        }
    }
}

fn respond(stream: &mut TcpStream, status: &str) {
    let head = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
    let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.flush());
}

fn handle(mut stream: TcpStream, on_webhook: &(dyn Fn(Webhook) + Send + Sync)) {
    let Some((head, body)) = read_request(&mut stream) else {
        return respond(&mut stream, "400 Bad Request");
    };
    if !is_webhook_request(&head) {
        return respond(&mut stream, "404 Not Found");
    }
    let Some(signature) = header_value(Lookup { head: &head, name: SIGNATURE_HEADER }) else {
        return respond(&mut stream, "401 Unauthorized");
    };
    respond(&mut stream, "200 OK");
    drop(stream);
    on_webhook(Webhook { body, signature });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_headers_case_insensitively() {
        let head = "POST /line HTTP/1.1\r\nHost: localhost\r\nX-Line-Signature: abc=\r\nContent-Length: 12";
        assert_eq!(header_value(Lookup { head, name: SIGNATURE_HEADER }).as_deref(), Some("abc="));
        assert_eq!(header_value(Lookup { head, name: "content-length" }).as_deref(), Some("12"));
        assert_eq!(header_value(Lookup { head, name: "missing" }), None);
    }

    #[test]
    fn only_post_line_is_a_webhook() {
        assert!(is_webhook_request("POST /line HTTP/1.1"));
        assert!(is_webhook_request("POST /line?x=1 HTTP/1.1"));
        assert!(!is_webhook_request("GET /line HTTP/1.1"));
        assert!(!is_webhook_request("POST / HTTP/1.1"));
    }

    #[test]
    fn serves_a_webhook_end_to_end() {
        let port = free_port().unwrap();
        let (sender, received) = std::sync::mpsc::channel();
        let sender = std::sync::Mutex::new(sender);
        let on_webhook: Arc<dyn Fn(Webhook) + Send + Sync> = Arc::new(move |webhook: Webhook| {
            let _ = sender.lock().unwrap().send((webhook.body, webhook.signature));
        });
        let receiver = start(Start { port, on_webhook }).unwrap();
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream.write_all(b"POST /line HTTP/1.1\r\nX-Line-Signature: sig\r\nContent-Length: 2\r\n\r\n{}").unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.1 200"));
        assert_eq!(received.recv_timeout(Duration::from_secs(5)).unwrap(), (b"{}".to_vec(), "sig".to_string()));
        receiver.stop();
    }
}
