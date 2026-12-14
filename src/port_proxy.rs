//! 轉送本機連接埠時的代理：通道接到這裡，這裡再轉給本機的服務（例如 localhost:3333 的 dev server）。
//! 經過這一層，訪客才看得到留言小工具與標註工具（直接轉送的話小黑工作室碰不到內容）：
//! - 網頁本身（瀏覽器載入頁面的那個 HTML 請求）：要未壓縮的版本、整份收下、插入工具（Hooks::inject），CSP 有限制就放行
//! - 其他請求（JS、CSS、圖片、API、SSE）：標頭改寫後邊收邊傳，不整包讀進記憶體
//! - WebSocket（Vite／Next 的熱更新）：看到 Upgrade 就雙向原樣轉送
//! - 留言送到 FEEDBACK_PATH，交給 Hooks::feedback；用這個少見的路徑，免得撞到服務自己的路由
//! - Host／Origin／Referer 改成 localhost:<port>：Vite 5 起預設擋陌生網域（Blocked request. This host is not allowed）
//!
//! 每條連線一條執行緒、一次只處理一個請求（回 Connection: close，瀏覽器下一個請求會開新連線），寫法簡單、不需要非同步套件。

use std::{
    io::{self, Read, Write},
    net::{Shutdown, SocketAddr, TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
    time::Duration,
};

pub const FEEDBACK_PATH: &str = "/__pixel-agents/feedback";
const MAX_HEAD_BYTES: usize = 64 * 1024;
// 要插入工具的網頁最大多少；更大的照原樣轉送，不插
const MAX_HTML_BYTES: usize = 16 * 1024 * 1024;
const MAX_CONNECTIONS: usize = 128;
const ACCEPT_POLL: Duration = Duration::from_millis(100);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);
// Next.js 這類 dev server 第一次編譯一頁可能要很久，等回應標頭等久一點
const RESPONSE_HEAD_TIMEOUT: Duration = Duration::from_secs(300);
const REQUEST_HEAD_TIMEOUT: Duration = Duration::from_secs(30);

pub type Inject = Box<dyn Fn(&str) -> String + Send + Sync>;
pub type ReceiveFeedback = Box<dyn Fn(&[u8]) -> bool + Send + Sync>;

pub struct Hooks {
    /// 網頁 HTML → 插好工具的 HTML
    pub inject: Inject,
    /// 插進去的 script 的 CSP hash（'sha256-…'），服務的 CSP 標頭要放行它們
    pub script_hashes: Vec<String>,
    /// 收到一則留言（JSON 內文）；回 false 表示沒收下
    pub feedback: ReceiveFeedback,
    pub max_feedback_bytes: usize,
}

// ---- 純計算：標頭的解析與改寫 ----

/// 「Name: value」的每一行（第一行是請求行／狀態行，不在裡面）
fn header_lines(head: &str) -> impl Iterator<Item = (&str, &str)> {
    head.split("\r\n").skip(1).filter_map(|line| line.split_once(':')).map(|(name, value)| (name.trim(), value.trim()))
}

fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    header_lines(head).find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value)
}

fn has_token(value: Option<&str>, token: &str) -> bool {
    value.is_some_and(|value| value.split(',').any(|part| part.trim().eq_ignore_ascii_case(token)))
}

/// 請求要什麼
#[derive(Debug, PartialEq)]
enum Request {
    /// 訪客送留言
    Feedback,
    /// WebSocket：雙向原樣轉送
    Upgrade,
    /// 瀏覽器載入一個頁面：回應是 HTML 就插入工具
    Document,
    Other,
}

fn classify(head: &str) -> Request {
    let mut parts = head.lines().next().unwrap_or_default().split_whitespace();
    let method = parts.next().unwrap_or_default();
    let path = parts.next().unwrap_or_default().split(['?', '#']).next().unwrap_or_default();
    if method == "POST" && path == FEEDBACK_PATH {
        return Request::Feedback;
    }
    if header(head, "upgrade").is_some() && has_token(header(head, "connection"), "upgrade") {
        return Request::Upgrade;
    }
    // Sec-Fetch-Dest 是瀏覽器說「這是要拿來顯示的頁面」；沒有這個標頭的舊瀏覽器看 Accept
    let is_navigation = match header(head, "sec-fetch-dest") {
        Some(dest) => dest.eq_ignore_ascii_case("document"),
        None => header(head, "accept").is_some_and(|accept| accept.contains("text/html")),
    };
    if method == "GET" && is_navigation {
        return Request::Document;
    }
    Request::Other
}

fn local_origin(port: u16) -> String {
    format!("http://localhost:{port}")
}

/// 網址換成本機的來源，路徑不變：https://abc.trycloudflare.com/a?b → http://localhost:3333/a?b
fn with_local_origin(url: &str, port: u16) -> String {
    let path = url.find("://").and_then(|at| url[at + 3..].find('/').map(|slash| &url[at + 3 + slash..])).unwrap_or("/");
    format!("{}{path}", local_origin(port))
}

/// 轉給本機服務的請求標頭：Host／Origin／Referer 改成本機；不是 WebSocket 就要求用完關掉連線；要插工具的網頁不要壓縮
fn rewrite_request(head: &str, port: u16, kind: &Request) -> String {
    let is_upgrade = *kind == Request::Upgrade;
    let first = head.split("\r\n").next().unwrap_or_default();
    let kept = head.split("\r\n").skip(1).filter_map(|line| {
        let (name, value) = line.split_once(':')?;
        let value = value.trim();
        match name.trim().to_ascii_lowercase().as_str() {
            "host" => Some(format!("Host: localhost:{port}")),
            "origin" => Some(format!("Origin: {}", local_origin(port))),
            "referer" => Some(format!("Referer: {}", with_local_origin(value, port))),
            "connection" | "keep-alive" | "proxy-connection" if !is_upgrade => None,
            "accept-encoding" if *kind == Request::Document => None,
            _ => Some(line.to_string()),
        }
    });
    let added = [(!is_upgrade).then_some("Connection: close"), (*kind == Request::Document).then_some("Accept-Encoding: identity")];
    let lines: Vec<String> = std::iter::once(first.to_string()).chain(kept).chain(added.into_iter().flatten().map(str::to_string)).collect();
    format!("{}\r\n\r\n", lines.join("\r\n"))
}

/// 重新導向到 http://localhost:3333/x 這種本機絕對網址：訪客連不到，改成同一個網站的 /x
fn local_redirect(location: &str, port: u16) -> Option<&str> {
    [format!("http://localhost:{port}"), format!("http://127.0.0.1:{port}"), format!("http://[::1]:{port}")]
        .iter()
        .find_map(|prefix| location.strip_prefix(prefix.as_str()))
        .map(|rest| if rest.is_empty() { "/" } else { rest })
}

/// 照原樣轉送的回應標頭：用完關掉連線、本機的重新導向改成相對網址
fn rewrite_response(head: &str, port: u16) -> String {
    let first = head.split("\r\n").next().unwrap_or_default();
    let kept = head.split("\r\n").skip(1).filter_map(|line| {
        let (name, value) = line.split_once(':')?;
        match name.trim().to_ascii_lowercase().as_str() {
            "connection" | "keep-alive" => None,
            "location" => Some(match local_redirect(value.trim(), port) {
                Some(path) => format!("Location: {path}"),
                None => line.to_string(),
            }),
            _ => Some(line.to_string()),
        }
    });
    let lines: Vec<String> = std::iter::once(first.to_string()).chain(kept).chain(["Connection: close".to_string()]).collect();
    format!("{}\r\n\r\n", lines.join("\r\n"))
}

/// CSP 標頭放行插進去的 script：script-src、script-src-elem 加上它們的 hash。
/// 已經有 'unsafe-inline'（又沒有 hash／nonce）的不動：加了 hash 反而會讓 'unsafe-inline' 失效，擋掉服務自己的 inline script
pub fn allow_in_policy(policy: &str, hashes: &[String]) -> String {
    policy
        .split(';')
        .map(|directive| {
            let lower = directive.trim().to_ascii_lowercase();
            let name = lower.split_whitespace().next().unwrap_or_default();
            let is_script = name == "script-src" || name == "script-src-elem";
            let allows_all_inline = lower.contains("'unsafe-inline'") && !lower.contains("'sha") && !lower.contains("'nonce-");
            if is_script && !allows_all_inline {
                format!("{} {}", directive.trim_end(), hashes.join(" "))
            } else {
                directive.to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(";")
}

/// 「text/html」→「text/html; charset=utf-8」；原本寫的 charset 換掉
fn with_utf8_charset(content_type: &str) -> String {
    let media = content_type.split(';').next().unwrap_or("text/html").trim();
    let others: Vec<&str> = content_type.split(';').skip(1).map(str::trim).filter(|part| !part.to_ascii_lowercase().starts_with("charset=")).collect();
    std::iter::once(media).chain(others).chain(["charset=utf-8"]).collect::<Vec<_>>().join("; ")
}

/// 插好工具的網頁的回應標頭：長度重算、不壓縮、不分塊、CSP 放行
fn injected_response(head: &str, body_len: usize, hashes: &[String]) -> String {
    let first = head.split("\r\n").next().unwrap_or_default();
    let kept = head.split("\r\n").skip(1).filter_map(|line| {
        let (name, value) = line.split_once(':')?;
        match name.trim().to_ascii_lowercase().as_str() {
            "content-length" | "transfer-encoding" | "content-encoding" | "connection" | "keep-alive" => None,
            // 插好工具的網頁一律是 UTF-8（from_utf8_lossy 轉過）。標頭沒寫 charset 時，網頁自己的 <meta charset> 會被插在
            // <head> 後面的工具推到 1024 位元組之後、瀏覽器看不到，改用系統語系（Big5）解讀就變亂碼
            "content-type" => Some(format!("Content-Type: {}", with_utf8_charset(value.trim()))),
            "content-security-policy" => Some(format!("{}: {}", name.trim(), allow_in_policy(value.trim(), hashes))),
            _ => Some(line.to_string()),
        }
    });
    let added = [format!("Content-Length: {body_len}"), "Connection: close".to_string()];
    let lines: Vec<String> = std::iter::once(first.to_string()).chain(kept).chain(added).collect();
    format!("{}\r\n\r\n", lines.join("\r\n"))
}

/// 分塊傳送（Transfer-Encoding: chunked）的內文還原成一整段；格式不對就回 None
fn decode_chunked(data: &[u8]) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut at = 0;
    loop {
        let line_end = at + data.get(at..)?.windows(2).position(|pair| pair == b"\r\n")?;
        let size_text = std::str::from_utf8(&data[at..line_end]).ok()?;
        let size = usize::from_str_radix(size_text.split(';').next()?.trim(), 16).ok()?;
        let start = line_end + 2;
        if size == 0 {
            return Some(out);
        }
        out.extend_from_slice(data.get(start..start + size)?);
        at = start + size + 2;
    }
}

/// 解壓縮；不認得的壓縮（br、zstd）回 None，照原樣轉送、不插工具
fn decode_content(body: Vec<u8>, encoding: Option<&str>) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    match encoding.map(|value| value.trim().to_ascii_lowercase()).as_deref() {
        None | Some("") | Some("identity") => Some(body),
        Some("gzip") | Some("x-gzip") => flate2::read::GzDecoder::new(body.as_slice()).read_to_end(&mut out).ok().map(|_| out),
        Some("deflate") => flate2::read::ZlibDecoder::new(body.as_slice()).read_to_end(&mut out).ok().map(|_| out),
        _ => None,
    }
}

fn status_of(head: &str) -> u16 {
    head.split_whitespace().nth(1).and_then(|code| code.parse().ok()).unwrap_or(0)
}

fn is_html(head: &str) -> bool {
    header(head, "content-type").is_some_and(|value| value.to_ascii_lowercase().starts_with("text/html"))
}

// ---- 連線 ----

/// 讀到標頭結束（\r\n\r\n）為止：回傳（標頭文字, 已經多讀到的內文）
fn read_head(stream: &mut TcpStream) -> io::Result<(String, Vec<u8>)> {
    let mut data = Vec::new();
    let mut buffer = [0u8; 8192];
    loop {
        if let Some(end) = data.windows(4).position(|window| window == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&data[..end]).into_owned();
            return Ok((head, data[end + 4..].to_vec()));
        }
        if data.len() > MAX_HEAD_BYTES {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "標頭太大"));
        }
        let count = stream.read(&mut buffer)?;
        if count == 0 {
            return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "連線在標頭結束前就關了"));
        }
        data.extend_from_slice(&buffer[..count]);
    }
}

/// 讀到 limit 位元組或對方關掉為止；超過 limit 回 Ok(false)（已讀的還在 data 裡）
fn read_until_end(stream: &mut TcpStream, data: &mut Vec<u8>, limit: usize) -> io::Result<bool> {
    let mut buffer = [0u8; 16384];
    loop {
        if data.len() > limit {
            return Ok(false);
        }
        let count = stream.read(&mut buffer)?;
        if count == 0 {
            return Ok(true);
        }
        data.extend_from_slice(&buffer[..count]);
    }
}

fn respond(stream: &mut TcpStream, status: &str, body: &[u8]) {
    let head = format!("HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", body.len());
    let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(body));
}

fn close_both(a: &TcpStream, b: &TcpStream) {
    let _ = a.shutdown(Shutdown::Both);
    let _ = b.shutdown(Shutdown::Both);
}

fn receive_feedback(client: &mut TcpStream, head: &str, mut body: Vec<u8>, hooks: &Hooks) {
    let length = header(head, "content-length").and_then(|value| value.parse::<usize>().ok()).unwrap_or(0);
    if length > hooks.max_feedback_bytes {
        return respond(client, "413 Payload Too Large", b"{\"ok\":false}");
    }
    let mut buffer = [0u8; 16384];
    while body.len() < length {
        match client.read(&mut buffer) {
            Ok(count) if count > 0 => body.extend_from_slice(&buffer[..count]),
            _ => break,
        }
    }
    body.truncate(length);
    if (hooks.feedback)(&body) {
        respond(client, "200 OK", b"{\"ok\":true}");
    } else {
        respond(client, "400 Bad Request", b"{\"ok\":false}");
    }
}

/// 回應是網頁：整份收下、插入工具再送出。太大、壓縮看不懂就照原樣送出已收的部分並接著轉送
fn forward_document(client: &mut TcpStream, upstream: &mut TcpStream, head: &str, rest: Vec<u8>, port: u16, hooks: &Hooks) -> io::Result<()> {
    let declared = header(head, "content-length").and_then(|value| value.parse::<usize>().ok());
    let mut raw = rest;
    let is_complete = match declared {
        Some(length) if length > MAX_HTML_BYTES => false,
        _ => read_until_end(upstream, &mut raw, MAX_HTML_BYTES)?,
    };
    let is_chunked = has_token(header(head, "transfer-encoding"), "chunked");
    let body = if !is_complete {
        None
    } else if is_chunked {
        decode_chunked(&raw)
    } else {
        Some(declared.map_or(raw.clone(), |length| raw.iter().copied().take(length).collect()))
    };
    let html = body.and_then(|body| decode_content(body, header(head, "content-encoding"))).map(|bytes| String::from_utf8_lossy(&bytes).into_owned());
    match html {
        Some(html) => {
            let injected = (hooks.inject)(&html);
            client.write_all(injected_response(head, injected.len(), &hooks.script_hashes).as_bytes())?;
            client.write_all(injected.as_bytes())
        }
        None => {
            client.write_all(rewrite_response(head, port).as_bytes())?;
            client.write_all(&raw)?;
            io::copy(upstream, client).map(|_| ())
        }
    }
}

fn handle(mut client: TcpStream, target: SocketAddr, port: u16, hooks: &Hooks) -> io::Result<()> {
    client.set_read_timeout(Some(REQUEST_HEAD_TIMEOUT))?;
    let (head, rest) = read_head(&mut client)?;
    let kind = classify(&head);
    if kind == Request::Feedback {
        receive_feedback(&mut client, &head, rest, hooks);
        return Ok(());
    }
    let mut upstream = TcpStream::connect_timeout(&target, CONNECT_TIMEOUT)?;
    upstream.write_all(rewrite_request(&head, port, &kind).as_bytes())?;
    upstream.write_all(&rest)?;
    client.set_read_timeout(None)?;
    // 請求內文（POST 上傳之類）與 WebSocket 的訪客 → 服務方向：另一條執行緒一直轉，直到有一邊關掉
    let mut client_reader = client.try_clone()?;
    let mut upstream_writer = upstream.try_clone()?;
    std::thread::spawn(move || {
        let _ = io::copy(&mut client_reader, &mut upstream_writer);
        let _ = upstream_writer.shutdown(Shutdown::Write);
    });
    let result = if kind == Request::Upgrade {
        io::copy(&mut upstream, &mut client).map(|_| ())
    } else {
        upstream.set_read_timeout(Some(RESPONSE_HEAD_TIMEOUT))?;
        let (response_head, response_rest) = read_head(&mut upstream)?;
        upstream.set_read_timeout(None)?;
        if kind == Request::Document && status_of(&response_head) == 200 && is_html(&response_head) {
            forward_document(&mut client, &mut upstream, &response_head, response_rest, port, hooks)
        } else {
            client.write_all(rewrite_response(&response_head, port).as_bytes())?;
            client.write_all(&response_rest)?;
            io::copy(&mut upstream, &mut client).map(|_| ())
        }
    };
    let _ = client.flush();
    close_both(&client, &upstream);
    result
}

/// 一直收連線直到 stop 變成 true；每條連線一條執行緒，同時最多 MAX_CONNECTIONS 條
pub fn serve(listener: TcpListener, target: SocketAddr, port: u16, hooks: Arc<Hooks>, stop: Arc<AtomicBool>) {
    if listener.set_nonblocking(true).is_err() {
        return;
    }
    let active = Arc::new(AtomicUsize::new(0));
    while !stop.load(Ordering::SeqCst) {
        let Ok((stream, _)) = listener.accept() else {
            std::thread::sleep(ACCEPT_POLL);
            continue;
        };
        if active.load(Ordering::SeqCst) >= MAX_CONNECTIONS || stream.set_nonblocking(false).is_err() {
            continue;
        }
        active.fetch_add(1, Ordering::SeqCst);
        let (hooks, active) = (hooks.clone(), active.clone());
        std::thread::spawn(move || {
            let _ = handle(stream, target, port, &hooks);
            active.fetch_sub(1, Ordering::SeqCst);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_classified() {
        assert_eq!(classify("POST /__pixel-agents/feedback HTTP/1.1\r\nContent-Length: 2"), Request::Feedback);
        assert_eq!(classify("GET /hmr HTTP/1.1\r\nConnection: keep-alive, Upgrade\r\nUpgrade: websocket"), Request::Upgrade);
        assert_eq!(classify("GET / HTTP/1.1\r\nSec-Fetch-Dest: document\r\nAccept: text/html"), Request::Document);
        assert_eq!(classify("GET /app.js HTTP/1.1\r\nSec-Fetch-Dest: script\r\nAccept: */*"), Request::Other);
        assert_eq!(classify("GET / HTTP/1.1\r\nAccept: text/html,*/*"), Request::Document);
        assert_eq!(classify("POST /feedback HTTP/1.1\r\nAccept: text/html"), Request::Other);
    }

    #[test]
    fn request_goes_to_localhost_and_closes() {
        let head = "GET /a HTTP/1.1\r\nHost: x.trycloudflare.com\r\nOrigin: https://x.trycloudflare.com\r\nReferer: https://x.trycloudflare.com/b?c=1\r\nConnection: keep-alive\r\nAccept-Encoding: gzip, br\r\nSec-Fetch-Dest: document";
        let rewritten = rewrite_request(head, 3333, &Request::Document);
        assert!(rewritten.starts_with("GET /a HTTP/1.1\r\nHost: localhost:3333\r\nOrigin: http://localhost:3333\r\nReferer: http://localhost:3333/b?c=1\r\n"));
        assert!(!rewritten.contains("keep-alive") && !rewritten.contains("gzip"));
        assert!(rewritten.ends_with("Connection: close\r\nAccept-Encoding: identity\r\n\r\n"));
        // WebSocket 的 Connection: Upgrade 要留著，也不能要求關掉
        let upgrade = rewrite_request("GET /hmr HTTP/1.1\r\nHost: x\r\nConnection: Upgrade\r\nUpgrade: websocket", 3333, &Request::Upgrade);
        assert!(upgrade.contains("Connection: Upgrade") && !upgrade.contains("Connection: close"));
        // 一般資源保留壓縮
        assert!(rewrite_request("GET /a.js HTTP/1.1\r\nAccept-Encoding: gzip", 3333, &Request::Other).contains("Accept-Encoding: gzip"));
    }

    #[test]
    fn local_redirects_become_relative() {
        let head = "HTTP/1.1 302 Found\r\nLocation: http://localhost:3333/login?next=/\r\nConnection: keep-alive";
        assert_eq!(rewrite_response(head, 3333), "HTTP/1.1 302 Found\r\nLocation: /login?next=/\r\nConnection: close\r\n\r\n");
        assert_eq!(local_redirect("http://127.0.0.1:3333", 3333), Some("/"));
        assert_eq!(local_redirect("https://example.com/", 3333), None);
    }

    #[test]
    fn csp_lets_the_tools_run_without_breaking_inline_scripts() {
        let hashes = ["'sha256-A='".to_string()];
        assert_eq!(allow_in_policy("default-src 'self'; script-src 'self' 'nonce-x'", &hashes), "default-src 'self'; script-src 'self' 'nonce-x' 'sha256-A='");
        assert_eq!(allow_in_policy("script-src 'self' 'unsafe-inline'", &hashes), "script-src 'self' 'unsafe-inline'");
        assert_eq!(allow_in_policy("script-src-elem 'self'", &hashes), "script-src-elem 'self' 'sha256-A='");
        let head = "HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nContent-Encoding: gzip\r\nTransfer-Encoding: chunked\r\nContent-Security-Policy: script-src 'self'";
        assert_eq!(
            injected_response(head, 42, &hashes),
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Security-Policy: script-src 'self' 'sha256-A='\r\nContent-Length: 42\r\nConnection: close\r\n\r\n"
        );
    }

    #[test]
    fn chunked_and_gzip_bodies_are_decoded() {
        assert_eq!(with_utf8_charset("text/html; charset=ISO-8859-1"), "text/html; charset=utf-8");
        assert_eq!(decode_chunked(b"5\r\nhello\r\n6;ext=1\r\n world\r\n0\r\n\r\n").as_deref(), Some(&b"hello world"[..]));
        assert_eq!(decode_chunked(b"zz\r\n"), None);
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        encoder.write_all(b"<html>hi</html>").unwrap();
        assert_eq!(decode_content(encoder.finish().unwrap(), Some("gzip")).as_deref(), Some(&b"<html>hi</html>"[..]));
        assert_eq!(decode_content(b"x".to_vec(), Some("br")), None);
    }

    #[test]
    fn proxies_a_page_injects_the_tools_and_takes_feedback() {
        // 假的本機服務：回一個網頁（分塊傳送）
        let service = TcpListener::bind("127.0.0.1:0").unwrap();
        let service_addr = service.local_addr().unwrap();
        std::thread::spawn(move || {
            for stream in service.incoming().take(2) {
                let mut stream = stream.unwrap();
                let (head, _) = read_head(&mut stream).unwrap();
                let body = if head.contains("Host: localhost:") { "<html><body>ok</body></html>" } else { "wrong host" };
                let reply = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{body}\r\n0\r\n\r\n", body.len());
                stream.write_all(reply.as_bytes()).unwrap();
            }
        });
        let received = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink = received.clone();
        let hooks = Arc::new(Hooks {
            inject: Box::new(|html: &str| html.replace("</body>", "<script>tool()</script></body>")),
            script_hashes: vec![],
            feedback: Box::new(move |body: &[u8]| {
                sink.lock().unwrap().push(body.to_vec());
                true
            }),
            max_feedback_bytes: 1024,
        });
        let proxy = TcpListener::bind("127.0.0.1:0").unwrap();
        let proxy_addr = proxy.local_addr().unwrap();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        std::thread::spawn(move || serve(proxy, service_addr, service_addr.port(), hooks, flag));
        let fetch = |request: &str| {
            let mut stream = TcpStream::connect(proxy_addr).unwrap();
            stream.write_all(request.as_bytes()).unwrap();
            let mut reply = String::new();
            stream.read_to_string(&mut reply).unwrap();
            reply
        };
        let page = fetch("GET / HTTP/1.1\r\nHost: abc.trycloudflare.com\r\nSec-Fetch-Dest: document\r\n\r\n");
        assert!(page.ends_with("<html><body>ok<script>tool()</script></body></html>"), "{page}");
        let expected = "<html><body>ok<script>tool()</script></body></html>";
        assert!(page.contains(&format!("Content-Length: {}", expected.len())) && !page.contains("chunked"));
        let other = fetch("GET /a.js HTTP/1.1\r\nHost: abc.trycloudflare.com\r\nSec-Fetch-Dest: script\r\n\r\n");
        assert!(other.contains("Transfer-Encoding: chunked") && !other.contains("tool()"));
        let saved = fetch(&format!("POST {FEEDBACK_PATH} HTTP/1.1\r\nContent-Length: 2\r\n\r\n{{}}"));
        assert!(saved.starts_with("HTTP/1.1 200 OK"));
        assert_eq!(received.lock().unwrap().as_slice(), [b"{}".to_vec()]);
        stop.store(true, Ordering::SeqCst);
    }
}
