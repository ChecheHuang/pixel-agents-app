//! 真的開一個 HTTP server（127.0.0.1 隨機埠）測路由、靜態檔、CORS、`/ws` 的連線流程。
//! 其他區塊還沒實作，所以用測試版的 [`ApiSink`]／[`WsBackend`]；廣播的路徑用 core 真正的 World 執行緒測。

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;
use tokio_tungstenite::tungstenite::Message as ClientMessage;

use super::api::{ApiDeps, ApiSink, UsageReportPost};
use super::static_files::StaticSite;
use super::ws::{WsBackend, WsDeps, MAX_PENDING_MESSAGES, WS_CLOSE_TOO_FAR_BEHIND};
use super::{bind_loopback, build_router, serve, RouterParts};
use crate::core::constants::{MAX_HOOK_BODY_SIZE, WS_CLOSE_FORBIDDEN_ORIGIN};
use crate::core::messages::ServerMessage;
use crate::core::paths::AppPaths;
use crate::core::provider::test_support::FakeProvider;
use crate::core::store::{Access, ClientChannel, SubscriberId};
use crate::core::world::{RuntimeHandle, WorldDeps, WorldStopped, WorldThread};
use crate::hooks::IncomingHookEvent;

const TOKEN: &str = "test-token-0123456789";
const SECRET: &str = "conformance-secret-marker";
const INDEX_HTML: &str = "<!doctype html><html><script src=\"/assets/app.js\"></script></html>";
const WAIT: Duration = Duration::from_secs(5);

// ── 測試用的依賴 ──

#[derive(Default)]
struct RecordingSink {
    hooks: Mutex<Vec<IncomingHookEvent>>,
    usage: Mutex<Vec<UsageReportPost>>,
}

impl ApiSink for RecordingSink {
    fn hook_event(&self, incoming: IncomingHookEvent) -> Result<(), WorldStopped> {
        self.hooks.lock().expect("測試鎖").push(incoming);
        Ok(())
    }

    fn usage_report(&self, report: UsageReportPost) -> Result<(), WorldStopped> {
        self.usage.lock().expect("測試鎖").push(report);
        Ok(())
    }
}

/// 記下每條連線的權限與收到的訊息；收到 `{type:"echo"}` 時用連線自己的 channel 回 `{type:"echoed", n}`。
/// `flood_on_connect`：連上時先塞這麼多則訊息（模擬對方完全不讀）。
#[derive(Default)]
struct RecordingBackend {
    connections: Mutex<Vec<Access>>,
    messages: Mutex<Vec<Value>>,
    disconnects: Mutex<usize>,
    flood_on_connect: usize,
}

impl WsBackend for RecordingBackend {
    type Connection = ClientChannel;

    async fn connect(&self, channel: ClientChannel, access: Access) -> Result<ClientChannel, WorldStopped> {
        self.connections.lock().expect("測試鎖").push(access);
        let filler: Arc<str> = Arc::from(r#"{"type":"filler"}"#);
        (0..self.flood_on_connect).for_each(|_| {
            channel.send_text(Arc::clone(&filler));
        });
        Ok(channel)
    }

    async fn handle_message(&self, connection: &ClientChannel, message: Value) {
        let count = {
            let mut messages = self.messages.lock().expect("測試鎖");
            messages.push(message.clone());
            messages.len()
        };
        if message["type"] == "echo" {
            connection.send_text(Arc::from(json!({ "type": "echoed", "n": count }).to_string()));
        }
    }

    fn disconnect(&self, _connection: ClientChannel) {
        *self.disconnects.lock().expect("測試鎖") += 1;
    }
}

/// 跟正式的 `WorldBackend` 一樣經過 World 的主 store 訂閱，只是不接 client 區塊。
struct WorldOnlyBackend {
    runtime: RuntimeHandle,
}

impl WsBackend for WorldOnlyBackend {
    type Connection = SubscriberId;

    async fn connect(&self, channel: ClientChannel, access: Access) -> Result<SubscriberId, WorldStopped> {
        self.runtime.call(move |w| w.store.bus().subscribe(channel, access)).await
    }

    async fn handle_message(&self, _connection: &SubscriberId, _message: Value) {}

    fn disconnect(&self, connection: SubscriberId) {
        // 測試結束時 World 可能已經停了，沒有訂閱要取消。
        let _ = self.runtime.exec(move |w| w.store.bus().unsubscribe(connection));
    }
}

struct TestServer {
    port: u16,
    shutdown: watch::Sender<bool>,
    serving: tokio::task::JoinHandle<std::io::Result<()>>,
    _dist: tempfile::TempDir,
}

impl TestServer {
    async fn start<B: WsBackend>(sink: Arc<RecordingSink>, backend: Arc<B>) -> Self {
        let dist = tempfile::tempdir().expect("暫存資料夾");
        let webview = super::static_dir(dist.path());
        std::fs::create_dir_all(webview.join("assets")).expect("建資料夾");
        std::fs::write(webview.join("index.html"), INDEX_HTML).expect("寫檔");
        std::fs::write(webview.join("assets").join("app.js"), "console.log(1)").expect("寫檔");
        std::fs::write(webview.join("favicon.ico"), [0u8, 0, 1, 0]).expect("寫檔");
        // 根目錄外面的「秘密」：路徑穿越讀得到就是漏洞。
        std::fs::write(dist.path().join("secret.txt"), SECRET).expect("寫檔");

        let site = StaticSite::new(webview);
        let (shutdown, signal) = watch::channel(false);
        let token: Arc<str> = Arc::from(TOKEN);
        let router = build_router(
            RouterParts {
                api: ApiDeps { token: Arc::clone(&token), sink, site: site.clone(), started: Instant::now() },
                ws: WsDeps { token, backend, shutdown: signal.clone(), site },
            },
            axum::Router::new(),
        );
        let listener = bind_loopback(0).await.expect("綁得了");
        let port = listener.local_addr().expect("有位址").port();
        let serving = serve(listener, router, signal);
        Self { port, shutdown, serving, _dist: dist }
    }

    async fn stop(self) {
        self.shutdown.send_replace(true);
        let finished = tokio::time::timeout(WAIT, self.serving).await;
        assert!(matches!(finished, Ok(Ok(Ok(())))), "要正常結束：{finished:?}");
    }
}

// ── 原始 HTTP（路徑原封不動送出，跟 conformance 的 lib/http.mjs 一樣）──

struct RawResponse {
    status: u16,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl RawResponse {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(key, _)| key == name).map(|(_, value)| value.as_str())
    }

    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

#[derive(Default)]
struct Raw<'a> {
    method: &'a str,
    path: &'a str,
    headers: Vec<(&'a str, String)>,
    body: Vec<u8>,
}

async fn raw(port: u16, request: Raw<'_>) -> RawResponse {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.expect("連得上");
    let length = (!request.body.is_empty() || request.method == "POST").then(|| ("Content-Length", request.body.len().to_string()));
    let head: String = [("Host", format!("127.0.0.1:{port}")), ("Connection", "close".to_owned())]
        .into_iter()
        .chain(length)
        .chain(request.headers)
        .map(|(name, value)| format!("{name}: {value}\r\n"))
        .collect();
    let method = if request.method.is_empty() { "GET" } else { request.method };
    stream.write_all(format!("{method} {} HTTP/1.1\r\n{head}\r\n", request.path).as_bytes()).await.expect("寫得出去");
    stream.write_all(&request.body).await.expect("寫得出去");
    let mut all = Vec::new();
    tokio::time::timeout(WAIT, stream.read_to_end(&mut all)).await.expect("沒逾時").expect("讀得到");
    let split = all.windows(4).position(|w| w == b"\r\n\r\n").expect("有標頭");
    let head = String::from_utf8_lossy(&all[..split]).into_owned();
    let mut lines = head.split("\r\n");
    let status = lines.next().and_then(|line| line.split(' ').nth(1)).and_then(|code| code.parse().ok()).expect("狀態行");
    let headers = lines
        .filter_map(|line| line.split_once(':'))
        .map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim().to_owned()))
        .collect::<Vec<_>>();
    let body = all[split + 4..].to_vec();
    let chunked = headers.iter().any(|(name, value)| name == "transfer-encoding" && value.contains("chunked"));
    RawResponse { status, headers, body: if chunked { dechunk(&body) } else { body } }
}

fn dechunk(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut rest = body;
    while let Some(line_end) = rest.windows(2).position(|w| w == b"\r\n") {
        let size = usize::from_str_radix(String::from_utf8_lossy(&rest[..line_end]).trim(), 16).unwrap_or(0);
        if size == 0 {
            break;
        }
        out.extend_from_slice(&rest[line_end + 2..line_end + 2 + size]);
        rest = &rest[line_end + 2 + size + 2..];
    }
    out
}

async fn get(port: u16, path: &str) -> RawResponse {
    raw(port, Raw { path, ..Raw::default() }).await
}

async fn post_json(port: u16, path: &str, auth: Option<&str>, body: &[u8]) -> RawResponse {
    let headers = [("Content-Type", "application/json".to_owned())]
        .into_iter()
        .chain(auth.map(|token| ("Authorization", format!("Bearer {token}"))))
        .collect();
    raw(port, Raw { method: "POST", path, headers, body: body.to_vec() }).await
}

fn recording() -> (Arc<RecordingSink>, Arc<RecordingBackend>) {
    (Arc::new(RecordingSink::default()), Arc::new(RecordingBackend::default()))
}

// ── 給工坊嵌入用的型別條件 ──

/// 工坊要能把 `start` 丟進 `tauri::async_runtime::spawn`、把 `RunningServer` 放進 Tauri 的 state：兩者都要是 Send。
#[test]
fn start_future_and_running_server_are_send() {
    fn is_send<T: Send>(_: &T) {}
    fn type_is_send<T: Send + Sync>() {}
    type_is_send::<super::RunningServer>();
    let home = AppPaths::new(std::env::temp_dir());
    let options = super::ServerOptions {
        port: 0,
        paths: home,
        dist_root: std::env::temp_dir(),
        host_directory: std::env::temp_dir(),
        hook_binary_source: None,
        debug_log: None,
    };
    // 只檢查型別，不執行（其他區塊還是 todo!()）。
    let future = super::start(options);
    is_send(&future);
    drop(future);
}

// ── HTTP ──

#[tokio::test]
async fn health_reports_status_uptime_and_pid() {
    let (sink, backend) = recording();
    let server = TestServer::start(sink, backend).await;
    let response = get(server.port, "/api/health").await;
    assert_eq!(response.status, 200);
    assert_eq!(response.header("content-type"), Some("application/json; charset=utf-8"));
    let body: Value = serde_json::from_slice(&response.body).expect("JSON");
    assert_eq!(body["status"], "ok");
    assert_eq!(body["pid"], std::process::id());
    assert!(body["uptime"].as_u64().is_some());
    server.stop().await;
}

#[tokio::test]
async fn static_files_and_spa_fallback_have_node_headers() {
    let (sink, backend) = recording();
    let server = TestServer::start(sink, backend).await;
    for path in ["/", "/index.html", "/some/client/route", "/missing.png", &format!("/?token={TOKEN}")] {
        let response = get(server.port, path).await;
        assert_eq!(response.status, 200, "{path}");
        assert_eq!(response.text(), INDEX_HTML, "{path}");
        assert_eq!(response.header("content-type"), Some("text/html; charset=utf-8"), "{path}");
        assert_eq!(response.header("cache-control"), Some("public, max-age=0"), "{path}");
        assert_eq!(response.header("vary"), Some("Origin"), "{path}");
        assert!(response.header("etag").is_some_and(|tag| tag.starts_with("W/\"")), "{path}");
        assert!(response.header("last-modified").is_some(), "{path}");
        assert_eq!(response.header("access-control-allow-origin"), None, "{path}");
    }
    let script = get(server.port, "/assets/app.js").await;
    assert_eq!(script.header("content-type"), Some("application/javascript; charset=utf-8"));
    assert_eq!(script.text(), "console.log(1)");
    assert_eq!(get(server.port, "/favicon.ico").await.header("content-type"), Some("image/vnd.microsoft.icon"));

    let cors = raw(server.port, Raw { path: "/", headers: vec![("Origin", "http://example.com".into())], ..Raw::default() }).await;
    assert_eq!(cors.header("access-control-allow-origin"), Some("http://example.com"));

    let head = raw(server.port, Raw { method: "HEAD", path: "/", ..Raw::default() }).await;
    assert_eq!(head.status, 200);
    assert!(head.body.is_empty());
    server.stop().await;
}

#[tokio::test]
async fn conditional_requests_get_304() {
    let (sink, backend) = recording();
    let server = TestServer::start(sink, backend).await;
    let first = get(server.port, "/").await;
    let etag = first.header("etag").expect("有 ETag").to_owned();
    let again = raw(server.port, Raw { path: "/", headers: vec![("If-None-Match", etag.clone())], ..Raw::default() }).await;
    assert_eq!(again.status, 304);
    assert!(again.body.is_empty());
    assert_eq!(again.header("etag"), Some(etag.as_str()));
    let forced = raw(server.port, Raw { path: "/", headers: vec![("If-None-Match", etag), ("Cache-Control", "no-cache".into())], ..Raw::default() }).await;
    assert_eq!(forced.status, 200);
    server.stop().await;
}

/// `golden/http.json` 的路徑穿越：狀態碼一樣，而且都讀不到根目錄外面的檔案。
#[tokio::test]
async fn traversal_never_leaks_and_matches_node_codes() {
    let (sink, backend) = recording();
    let server = TestServer::start(sink, backend).await;
    let cases = [
        ("/../secret.txt", 403),
        ("/../../secret.txt", 403),
        ("/..%2f..%2fsecret.txt", 200),
        ("/%2e%2e/%2e%2e/secret.txt", 403),
        ("/assets/..%5c..%5c..%5csecret.txt", 403),
        ("/..\\..\\secret.txt", 403),
        ("/%2e%2e%2f%2e%2e%2f%2e%2e%2f%2e%2e%2f%2e%2e%2f%2e%2e%2fWindows/win.ini", 200),
        ("/assets/%252e%252e/%252e%252e/secret.txt", 200),
        ("/C:/Windows/win.ini", 200),
    ];
    for (path, status) in cases {
        let response = get(server.port, path).await;
        assert_eq!(response.status, status, "{path}");
        assert!(!response.text().contains(SECRET), "{path} 洩漏了檔案");
        let expected_type = if status == 200 { "text/html; charset=utf-8" } else { "application/json; charset=utf-8" };
        assert_eq!(response.header("content-type"), Some(expected_type), "{path}");
        assert_eq!(response.header("etag").is_some(), status == 200, "{path}");
    }
    server.stop().await;
}

/// `golden/http.json` 的 hooks 部分，加上「只有完整的事件才交出去」。
#[tokio::test]
async fn hook_endpoint_status_codes_and_forwarding() {
    let (sink, backend) = recording();
    let server = TestServer::start(Arc::clone(&sink), backend).await;
    let event = br#"{"session_id":"s1","hook_event_name":"Stop"}"#;
    let port = server.port;

    let no_auth = post_json(port, "/api/hooks/claude", None, event).await;
    assert_eq!((no_auth.status, no_auth.text().as_str()), (401, "unauthorized"));
    assert_eq!(post_json(port, "/api/hooks/claude", Some("wrong-token"), event).await.status, 401);
    let ok = post_json(port, "/api/hooks/claude", Some(TOKEN), event).await;
    assert_eq!((ok.status, ok.text().as_str()), (200, "ok"));
    assert_eq!(ok.header("content-type"), Some("text/plain; charset=utf-8"));
    assert_eq!(post_json(port, "/api/hooks/codex", Some(TOKEN), event).await.status, 200);
    assert_eq!(post_json(port, "/api/hooks/Bad_Id", Some(TOKEN), event).await.status, 400);
    assert_eq!(post_json(port, "/api/hooks/claude", Some(TOKEN), br#"{"hook_event_name":"Stop"}"#).await.status, 200);
    assert_eq!(post_json(port, "/api/hooks/claude", Some(TOKEN), b"{not json").await.status, 400);
    let padding = "x".repeat(MAX_HOOK_BODY_SIZE);
    let huge = json!({ "session_id": "s1", "hook_event_name": "Stop", "padding": padding }).to_string();
    assert_eq!(post_json(port, "/api/hooks/claude", Some(TOKEN), huge.as_bytes()).await.status, 413);

    let wrong_method = get(port, "/api/hooks/claude").await;
    assert_eq!((wrong_method.status, wrong_method.text()), (200, INDEX_HTML.to_owned()));

    let forwarded = sink.hooks.lock().expect("測試鎖").clone();
    let providers: Vec<&str> = forwarded.iter().map(|e| e.provider_id.as_str()).collect();
    assert_eq!(providers, vec!["claude", "codex"]);
    assert_eq!(forwarded[0].event.get("session_id"), Some(&json!("s1")));
    server.stop().await;
}

#[tokio::test]
async fn usage_endpoint_forwards_every_authorized_body() {
    let (sink, backend) = recording();
    let server = TestServer::start(Arc::clone(&sink), backend).await;
    let body = br#"{"rate_limits":{"five_hour":{"used_percentage":10}}}"#;
    assert_eq!(post_json(server.port, "/api/usage/claude", None, body).await.status, 401);
    assert_eq!(post_json(server.port, "/api/usage/claude", Some(TOKEN), body).await.status, 200);
    assert_eq!(post_json(server.port, "/api/usage/nope", Some(TOKEN), br#"{"hello":1}"#).await.status, 200);
    let reports = sink.usage.lock().expect("測試鎖").clone();
    assert_eq!(reports.len(), 2);
    assert_eq!(reports[0].body["rate_limits"]["five_hour"]["used_percentage"], 10);
    assert_eq!(reports[1].provider_id, "nope");
    server.stop().await;
}

#[tokio::test]
async fn preflight_is_answered_by_cors() {
    let (sink, backend) = recording();
    let server = TestServer::start(sink, backend).await;
    let headers = vec![
        ("Origin", "http://example.com".into()),
        ("Access-Control-Request-Method", "POST".into()),
        ("Access-Control-Request-Headers", "authorization".into()),
    ];
    let response = raw(server.port, Raw { method: "OPTIONS", path: "/api/hooks/claude", headers, ..Raw::default() }).await;
    assert_eq!(response.status, 204);
    assert_eq!(response.header("access-control-allow-origin"), Some("http://example.com"));
    assert_eq!(response.header("access-control-allow-headers"), Some("authorization"));
    let invalid = raw(server.port, Raw { method: "OPTIONS", path: "/", ..Raw::default() }).await;
    assert_eq!((invalid.status, invalid.text().as_str()), (400, "Invalid Preflight Request"));
    server.stop().await;
}

// ── WebSocket ──

type Client = tokio_tungstenite::WebSocketStream<TcpStream>;

async fn connect_ws(port: u16, path: &str, headers: &[(&'static str, &str)]) -> Client {
    let mut request = format!("ws://127.0.0.1:{port}{path}").into_client_request().expect("合法網址");
    for (name, value) in headers {
        request.headers_mut().insert(*name, value.parse().expect("合法標頭"));
    }
    let stream = TcpStream::connect(("127.0.0.1", port)).await.expect("連得上");
    let (client, _) = tokio_tungstenite::client_async(request, stream).await.expect("升級成功");
    client
}

/// 讀到關閉訊框為止，回傳它的關閉碼（None＝沒有代碼，瀏覽器看到 1005）。
async fn close_code(client: &mut Client) -> Option<u16> {
    let wait = async {
        while let Some(frame) = client.next().await {
            if let Ok(ClientMessage::Close(frame)) = frame {
                return frame.map(|f| u16::from(f.code));
            }
        }
        Some(u16::from(CloseCode::Abnormal))
    };
    tokio::time::timeout(WAIT, wait).await.expect("要在時限內關閉")
}

async fn next_json(client: &mut Client) -> Value {
    let wait = async {
        loop {
            match client.next().await {
                Some(Ok(ClientMessage::Text(text))) => return serde_json::from_str::<Value>(text.as_str()).expect("JSON"),
                Some(Ok(_)) => continue,
                other => panic!("連線意外結束：{other:?}"),
            }
        }
    };
    tokio::time::timeout(WAIT, wait).await.expect("要在時限內收到")
}

#[tokio::test]
async fn foreign_origin_is_upgraded_then_closed_with_4003() {
    let (sink, backend) = recording();
    let server = TestServer::start(sink, Arc::clone(&backend)).await;
    let mut client = connect_ws(server.port, &format!("/ws?token={TOKEN}"), &[("Origin", "http://evil.com")]).await;
    assert_eq!(close_code(&mut client).await, Some(WS_CLOSE_FORBIDDEN_ORIGIN));
    let mut null_origin = connect_ws(server.port, "/ws", &[("Origin", "null")]).await;
    assert_eq!(close_code(&mut null_origin).await, Some(WS_CLOSE_FORBIDDEN_ORIGIN));
    assert!(backend.connections.lock().expect("測試鎖").is_empty(), "被拒絕的不能訂閱");
    server.stop().await;
}

#[tokio::test]
async fn other_paths_upgrade_and_close_without_status() {
    let (sink, backend) = recording();
    let server = TestServer::start(sink, backend).await;
    let mut client = connect_ws(server.port, "/wsx", &[]).await;
    assert_eq!(close_code(&mut client).await, None);
    let plain = get(server.port, "/ws").await;
    assert_eq!((plain.status, plain.body.len()), (404, 0));
    server.stop().await;
}

#[tokio::test]
async fn access_is_decided_per_connection_and_messages_stay_in_order() {
    let (sink, backend) = recording();
    let server = TestServer::start(sink, Arc::clone(&backend)).await;
    let mut privileged = connect_ws(server.port, &format!("/ws?token={TOKEN}"), &[]).await;
    let mut read_only = connect_ws(server.port, "/ws", &[]).await;
    let mut rebinding = connect_ws(server.port, &format!("/ws?token={TOKEN}"), &[("Host", "evil.com")]).await;

    for frame in ["{not json", r#"{"noType":true}"#, r#"{"type":"a"}"#, r#"{"type":"echo"}"#] {
        privileged.send(ClientMessage::Text(frame.into())).await.expect("送得出去");
    }
    assert_eq!(next_json(&mut privileged).await, json!({ "type": "echoed", "n": 2 }));
    read_only.send(ClientMessage::Text(r#"{"type":"echo"}"#.into())).await.expect("送得出去");
    assert_eq!(next_json(&mut read_only).await, json!({ "type": "echoed", "n": 3 }));
    rebinding.send(ClientMessage::Text(r#"{"type":"echo"}"#.into())).await.expect("送得出去");
    assert_eq!(next_json(&mut rebinding).await, json!({ "type": "echoed", "n": 4 }));

    let accesses = backend.connections.lock().expect("測試鎖").clone();
    assert_eq!(accesses, vec![Access::Privileged, Access::ReadOnly, Access::ReadOnly]);
    let types: Vec<Value> = backend.messages.lock().expect("測試鎖").iter().map(|m| m["type"].clone()).collect();
    assert_eq!(types, vec![json!("a"), json!("echo"), json!("echo"), json!("echo")]);

    privileged.close(None).await.expect("關得掉");
    let deadline = Instant::now() + WAIT;
    while *backend.disconnects.lock().expect("測試鎖") < 1 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(*backend.disconnects.lock().expect("測試鎖"), 1);

    // server 關閉：其他連線收到不帶代碼的關閉。
    server.shutdown.send_replace(true);
    assert_eq!(close_code(&mut read_only).await, None);
    assert_eq!(close_code(&mut rebinding).await, None);
    let finished = tokio::time::timeout(WAIT, server.serving).await;
    assert!(matches!(finished, Ok(Ok(Ok(())))));
}

#[tokio::test]
async fn a_connection_too_far_behind_is_dropped_with_1013() {
    let sink = Arc::new(RecordingSink::default());
    let backend = Arc::new(RecordingBackend { flood_on_connect: MAX_PENDING_MESSAGES + 10, ..RecordingBackend::default() });
    let server = TestServer::start(sink, Arc::clone(&backend)).await;
    let mut client = connect_ws(server.port, &format!("/ws?token={TOKEN}"), &[]).await;
    assert_eq!(close_code(&mut client).await, Some(WS_CLOSE_TOO_FAR_BEHIND));
    let deadline = Instant::now() + WAIT;
    while *backend.disconnects.lock().expect("測試鎖") < 1 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(*backend.disconnects.lock().expect("測試鎖"), 1, "斷線後要取消訂閱");
    server.stop().await;
}

/// 廣播經過 core 真正的 World：序列化一次、兩條連線都收到；唯讀連線收不到帳號用量；斷線後取消訂閱。
#[tokio::test]
async fn store_broadcasts_reach_every_subscriber() {
    let home = tempfile::tempdir().expect("暫存資料夾");
    let world = WorldThread::spawn(WorldDeps {
        provider: Arc::new(FakeProvider::default()),
        paths: Arc::new(AppPaths::new(home.path().to_path_buf())),
        adapter: None,
    })
    .expect("開得了 World");
    let runtime = world.handle();
    let backend = Arc::new(WorldOnlyBackend { runtime: runtime.clone() });
    let server = TestServer::start(Arc::new(RecordingSink::default()), backend).await;
    let mut privileged = connect_ws(server.port, &format!("/ws?token={TOKEN}"), &[]).await;
    let mut read_only = connect_ws(server.port, "/ws", &[]).await;
    let deadline = Instant::now() + WAIT;
    while runtime.call(|w| w.store.bus().subscriber_count()).await.expect("World 還在") < 2 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    runtime
        .call(|w| {
            w.store.broadcast(ServerMessage::UsageLimits { provider_id: "claude".into(), five_hour: None, seven_day: None, updated_at: None });
            w.store.broadcast(ServerMessage::AgentClosed { id: 7 });
        })
        .await
        .expect("World 還在");
    assert_eq!(next_json(&mut privileged).await["type"], "usageLimits");
    assert_eq!(next_json(&mut privileged).await, json!({ "type": "agentClosed", "id": 7 }));
    assert_eq!(next_json(&mut read_only).await, json!({ "type": "agentClosed", "id": 7 }));

    privileged.close(None).await.expect("關得掉");
    read_only.close(None).await.expect("關得掉");
    let deadline = Instant::now() + WAIT;
    while runtime.call(|w| w.store.bus().subscriber_count()).await.expect("World 還在") > 0 && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(runtime.call(|w| w.store.bus().subscriber_count()).await, Ok(0));
    server.stop().await;
    let stopped = tokio::task::spawn_blocking(move || world.stop(|_| {})).await;
    assert!(matches!(stopped, Ok(Ok(()))));
}
