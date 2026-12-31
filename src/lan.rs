//! 手機連線（同一個 Wi‑Fi）：在區網開一個小伺服器，手機掃 QR Code 打開精簡頁（lan-page.html）：
//! 看每個 agent 的狀態與最後一則回覆、回答它的選單（按數字或 Esc）、傳一句話（可以附圖片、影片）給它；
//! 也能看終端機畫面（最後幾十行）、按特殊鍵（Enter、方向鍵、Ctrl+C…）、在「+」清單的資料夾開新 agent、關掉 agent。
//! - 對話（GET /api/agents/{id}/conversation）：讀 Claude Code 的對話紀錄，你說的話、AI 的回覆，工具步驟縮成一行；
//!   手機帶上次的檔案長度來，沒變就只回「沒變」，不重讀
//! - 圖片、影片先 POST /api/upload 存成檔案（跟 LINE 的同一個資料夾，一天後清掉），再把路徑接在訊息後面送給 agent
//! - 綁定第一支手機：第一個用連線碼來 POST /api/pair 的裝置拿到裝置碼，之後所有 API 都要兩個碼都對；
//!   別台裝置拿到同一個 QR Code（例如偷拍螢幕）也綁不上。換手機就在電腦上關掉再開（換新的連線碼）
//! - 預設關，使用者在設定裡手動開；每次開都換一組新的隨機密碼（token），關掉或小程式結束就失效
//! - 只接受區網（私有 IP、loopback、link-local）來的連線，被轉送到公網也連不進來
//! - 頁面網址帶 token（QR Code 裡）；API 一律要 X-PA-Token 標頭，別的網站的網頁不能代替手機送請求（跨站送不了自訂標頭）
//! - agent 清單問主畫面（lan.js 的 snapshot，名字、狀態跟畫面上一致）；選單與回覆讀終端機與對話紀錄
//! - 區網走 http 不加密：同一個 Wi‑Fi 上的人看得到傳輸內容，設定裡會提醒只在信任的網路開
//! - 即時取景（相機）：瀏覽器只在 https 開相機，所以同一個埠也收 https（每次現做自簽憑證，見 lan_tls.rs）；
//!   手機按「開啟取景」後用 WebRTC 把畫面直接傳給主視窗右下角的小窗即時顯示（這裡只轉送連線資訊，見 lan_camera.rs、phone-camera.js）；
//!   Claude 用 MCP 工具 phone_camera_snapshot 向工坊要畫面，由主視窗從正在播的影片擷取一張；phone_camera_clip 要的是一段（連拍拼圖）
//!
//! 一條連線一條執行緒、一次一個請求（Connection: close），跟 tunnels.rs 的小伺服器同一種寫法。

use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{Read, Write},
    net::{IpAddr, SocketAddr, TcpListener, TcpStream, UdpSocket},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc, LazyLock, Mutex,
    },
    time::Duration,
};
use tauri::AppHandle;

use crate::browser::run_in_main;
use crate::lan_camera::{self, Waited, MAILBOX};
use crate::lan_tls;
use crate::page_notice::PageNotice;
use crate::line::logic::screen_excerpt;
use crate::terminal;
use pixel_agents_server::terminal::menu::{menu_of, Menu};

const PAGE: &str = include_str!("lan-page.html");
// 固定一個好記的埠，被佔用才讓系統挑
const PREFERRED_PORT: u16 = 3190;
// 接連線失敗（例如控制代碼用完）時等一下再試，不要空轉
const ACCEPT_RETRY: Duration = Duration::from_millis(100);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
const SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(5);
const MAX_HEAD_BYTES: usize = 8 * 1024;
const MAX_BODY_BYTES: usize = 16 * 1024;
// 取景連線資訊（SDP）放在 JSON 裡，上限比 SDP 本身多留一點給引號與跳脫字元
const MAX_CAMERA_BODY_BYTES: usize = 2 * lan_camera::MAX_SDP_BYTES;
// 手機錄 1～2 分鐘的影片放得下；邊收邊寫進檔案，不整個放在記憶體
const MAX_UPLOAD_BYTES: usize = 200 << 20;
// 判斷檔案類型要看的開頭長度（ftyp 的品牌在第 8～12 byte）
const SNIFF_BYTES: usize = 12;
const MAX_CONNECTIONS: usize = 32;
const TOKEN_BYTES: usize = 16;
const TOKEN_HEADER: &str = "x-pa-token";
const DEVICE_HEADER: &str = "x-pa-device";
// 手機上看的終端機畫面：一般手機直放大概看得到這麼多行
const SCREEN_LINES: usize = 60;
const LAUNCH_TIMEOUT: Duration = Duration::from_secs(15);
// 選單在終端機最下面，讀最後這麼多行就夠
const MENU_LINES: usize = 40;
// 一則訊息最多顯示這麼多字（超過的留最後面）
const REPLY_MAX_CHARS: usize = 4000;
// 手機上的對話：最近這麼多則
const CONVERSATION_MESSAGES: usize = 60;
const TOOL_SUMMARY_CHARS: usize = 80;
const QR_MIN_PX: u32 = 220;
// 用來找「往外連時用哪張網卡」：connect UDP 不會真的送封包
const ROUTE_PROBE: &str = "8.8.8.8:80";
const ESC: &str = "\u{1b}";

struct Server {
    stop: Arc<AtomicBool>,
    port: u16,
    url: String,
    // 綁定的那支手機的裝置碼；還沒綁就是 None
    device: Arc<Mutex<Option<String>>>,
}

impl Server {
    /// serve 平常停在 accept 等連線：立旗標後自己連一下叫醒它，它才會結束、放掉連接埠
    fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], self.port)), REQUEST_TIMEOUT);
    }
}

static SERVER: Mutex<Option<Server>> = Mutex::new(None);
// 對話紀錄檔的位置：sessionId → 路徑（找一次要掃 ~/.claude/projects 底下每個資料夾，記起來）
static TRANSCRIPTS: LazyLock<Mutex<HashMap<String, std::path::PathBuf>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

// ---- 純計算 ----

/// 只收區網來的：IPv4 私有、loopback、link-local；IPv6 loopback、ULA（fc00::/7）、link-local（fe80::/10）、IPv4 對映
pub(crate) fn is_lan_peer(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_loopback() || v4.is_link_local(),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_lan_peer(IpAddr::V4(v4));
            }
            let first = v6.segments()[0];
            v6.is_loopback() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
        }
    }
}

/// 比對 token：花的時間不因為「前幾個字對了」而不同
pub(crate) fn is_same_token(expected: &str, given: &str) -> bool {
    expected.len() == given.len() && expected.bytes().zip(given.bytes()).fold(0u8, |diff, (a, b)| diff | (a ^ b)) == 0
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Debug, PartialEq)]
pub(crate) enum Route {
    Page,
    Agents,
    Key(u64),
    Text(u64),
    Upload,
    Screen(u64),
    // 即時終端機：一直開著的回應，逐行送終端機輸出；直接打字（原樣送進終端機）
    Stream(u64),
    Input(u64),
    // 即時終端機用的 xterm.js、「錄一段」用的 phone-clip.js（靜態檔，不含資料；<script> 帶不了標頭，跟頁面一樣不驗裝置碼）
    Vendor(&'static str),
    Conversation(u64),
    Control(u64),
    Close(u64),
    Folders,
    Launch,
    Pair,
    // 相機：手機送 WebRTC 的 offer、長輪詢等電腦的 answer、連線後長輪詢看電腦有沒有停止、自己停止（數字是第幾次連線）
    CameraOffer,
    CameraAnswer(u64),
    CameraAlive(u64),
    CameraOff,
    // 手機通知（ntfy，見 phone_push.rs）：看開了沒、從手機打開、送一則測試
    Notify,
    NotifyEnable,
    NotifyTest,
    NotFound,
}

pub(crate) fn route_of(method: &str, path_and_query: &str) -> Route {
    let path = path_and_query.split('?').next().unwrap_or_default();
    let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
    match (method, parts.as_slice()) {
        ("GET", [""]) => Route::Page,
        ("GET", ["api", "agents"]) => Route::Agents,
        ("POST", ["api", "agents", id, "key"]) => id.parse().map_or(Route::NotFound, Route::Key),
        ("POST", ["api", "agents", id, "text"]) => id.parse().map_or(Route::NotFound, Route::Text),
        ("POST", ["api", "upload"]) => Route::Upload,
        ("GET", ["api", "agents", id, "screen"]) => id.parse().map_or(Route::NotFound, Route::Screen),
        ("GET", ["api", "agents", id, "stream"]) => id.parse().map_or(Route::NotFound, Route::Stream),
        ("POST", ["api", "agents", id, "input"]) => id.parse().map_or(Route::NotFound, Route::Input),
        ("GET", ["vendor", "xterm.js"]) => Route::Vendor("xterm.js"),
        ("GET", ["vendor", "xterm.css"]) => Route::Vendor("xterm.css"),
        ("GET", ["vendor", "phone-clip.js"]) => Route::Vendor("phone-clip.js"),
        ("GET", ["api", "agents", id, "conversation"]) => id.parse().map_or(Route::NotFound, Route::Conversation),
        ("POST", ["api", "agents", id, "control"]) => id.parse().map_or(Route::NotFound, Route::Control),
        ("POST", ["api", "agents", id, "close"]) => id.parse().map_or(Route::NotFound, Route::Close),
        ("GET", ["api", "folders"]) => Route::Folders,
        ("POST", ["api", "launch"]) => Route::Launch,
        ("POST", ["api", "pair"]) => Route::Pair,
        ("POST", ["api", "camera", "offer"]) => Route::CameraOffer,
        ("GET", ["api", "camera", "answer"]) => query_number(path_and_query, "session").map_or(Route::NotFound, Route::CameraAnswer),
        ("GET", ["api", "camera", "alive"]) => query_number(path_and_query, "session").map_or(Route::NotFound, Route::CameraAlive),
        ("POST", ["api", "camera", "off"]) => Route::CameraOff,
        ("GET", ["api", "notify"]) => Route::Notify,
        ("POST", ["api", "notify", "enable"]) => Route::NotifyEnable,
        ("POST", ["api", "notify", "test"]) => Route::NotifyTest,
        _ => Route::NotFound,
    }
}

/// 網址查詢字串裡的數字參數（例如 seen=3）；沒有或不是數字回 None
pub(crate) fn query_number(path: &str, key: &str) -> Option<u64> {
    path.split_once('?')?.1.split('&').find_map(|pair| pair.strip_prefix(key)?.strip_prefix('='))?.parse().ok()
}

/// 網址查詢字串裡的 t=（頁面網址帶 token）
pub(crate) fn query_token(path: &str) -> Option<&str> {
    path.split_once('?')?.1.split('&').find_map(|pair| pair.strip_prefix("t="))
}

/// 選單的按鍵：數字直接送（Claude Code 的選單按數字就選），「esc」送 Esc
pub(crate) fn key_sequence(key: &str) -> Option<&'static str> {
    const DIGITS: [&str; 9] = ["1", "2", "3", "4", "5", "6", "7", "8", "9"];
    if key == "esc" {
        return Some(ESC);
    }
    DIGITS.iter().copied().find(|digit| *digit == key)
}

/// 手機直接操作終端機時能按的鍵：選單數字、Enter、Esc、方向鍵、Tab、Shift+Tab（切換模式）、Ctrl+C（中斷）
pub(crate) fn control_sequence(key: &str) -> Option<&'static str> {
    match key {
        "enter" => Some("\r"),
        "up" => Some("\u{1b}[A"),
        "down" => Some("\u{1b}[B"),
        "left" => Some("\u{1b}[D"),
        "right" => Some("\u{1b}[C"),
        "tab" => Some("\t"),
        "shift-tab" => Some("\u{1b}[Z"),
        "ctrl-c" => Some("\u{3}"),
        "backspace" => Some("\u{7f}"),
        _ => key_sequence(key),
    }
}

pub(crate) struct Head {
    pub method: String,
    pub path: String,
    pub token: Option<String>,
    pub device: Option<String>,
    pub content_length: usize,
}

pub(crate) fn parse_head(head: &str) -> Option<Head> {
    let mut lines = head.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let (method, path) = (first.next()?.to_string(), first.next()?.to_string());
    let headers: Vec<(String, &str)> = lines.filter_map(|line| line.split_once(':')).map(|(name, value)| (name.trim().to_ascii_lowercase(), value.trim())).collect();
    let header = |name: &str| headers.iter().find(|(key, _)| key == name).map(|(_, value)| *value);
    Some(Head {
        method,
        path,
        token: header(TOKEN_HEADER).map(str::to_string),
        device: header(DEVICE_HEADER).map(str::to_string),
        content_length: header("content-length").and_then(|value| value.parse().ok()).unwrap_or(0),
    })
}

#[derive(Debug, PartialEq)]
pub(crate) enum MediaKind {
    Image,
    Video,
}

/// 看檔案開頭判斷類型（不信手機給的檔名或 Content-Type）；不是圖片或影片就不收
pub(crate) fn media_type(bytes: &[u8]) -> Option<(MediaKind, &'static str)> {
    match bytes {
        [0xff, 0xd8, 0xff, ..] => Some((MediaKind::Image, "jpg")),
        [0x89, b'P', b'N', b'G', ..] => Some((MediaKind::Image, "png")),
        [b'G', b'I', b'F', b'8', ..] => Some((MediaKind::Image, "gif")),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some((MediaKind::Image, "webp")),
        [0x1a, 0x45, 0xdf, 0xa3, ..] => Some((MediaKind::Video, "webm")),
        [_, _, _, _, b'f', b't', b'y', b'p', brand @ ..] => Some(match brand.get(..4) {
            Some(b"heic" | b"heix" | b"heim" | b"heis" | b"mif1" | b"msf1") => (MediaKind::Image, "heic"),
            Some(b"qt  ") => (MediaKind::Video, "mov"),
            _ => (MediaKind::Video, "mp4"),
        }),
        _ => None,
    }
}

fn is_waiting(status: &str) -> bool {
    matches!(status, "question" | "permission")
}

fn clipped(text: &str) -> String {
    let count = text.chars().count();
    if count <= REPLY_MAX_CHARS {
        return text.to_string();
    }
    format!("…{}", text.chars().skip(count - REPLY_MAX_CHARS).collect::<String>())
}

// ---- 對話紀錄 ----

/// 工具步驟的一行摘要：「🔧 Bash：cargo build」；看得出 AI 在忙什麼就好，不放輸出
fn tool_line(block: &Value) -> String {
    let name = block["name"].as_str().unwrap_or("工具");
    let input = &block["input"];
    let detail = ["description", "file_path", "command", "pattern", "url", "query", "path", "prompt"]
        .iter()
        .find_map(|key| input[*key].as_str())
        .unwrap_or_default();
    let first_line = detail.lines().next().unwrap_or_default();
    let short: String = first_line.chars().take(TOOL_SUMMARY_CHARS).collect();
    let more = if first_line.chars().count() > TOOL_SUMMARY_CHARS { "…" } else { "" };
    if short.is_empty() { format!("🔧 {name}") } else { format!("🔧 {name}：{short}{more}") }
}

/// 使用者那一則的文字；工具結果、系統插進來的（isMeta、<command-…>、<system-reminder> 這類標籤開頭）不算
fn user_text(entry: &Value) -> Option<String> {
    if entry["isMeta"] == true {
        return None;
    }
    let text = match &entry["message"]["content"] {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks
            .iter()
            .filter_map(|block| match block["type"].as_str() {
                Some("text") => block["text"].as_str().map(str::to_string),
                Some("image") => Some("［圖片］".to_string()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join("\n"),
        _ => String::new(),
    };
    let trimmed = text.trim();
    (!trimmed.is_empty() && !trimmed.starts_with('<')).then(|| trimmed.to_string())
}

/// 對話紀錄（每行一個 JSON）→ 手機要顯示的訊息：user／assistant／tool。子代理（isSidechain）的不算；
/// 從尾端讀時第一行可能被截斷，解析失敗的行略過
pub(crate) fn conversation_of(jsonl: &str) -> Vec<Value> {
    let messages: Vec<Value> = jsonl
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|entry| entry["isSidechain"] != true)
        .flat_map(|entry| match entry["type"].as_str() {
            Some("user") => user_text(&entry).map(|text| json!({ "role": "user", "text": clipped(&text) })).into_iter().collect::<Vec<_>>(),
            Some("assistant") => entry["message"]["content"]
                .as_array()
                .map(|blocks| {
                    blocks
                        .iter()
                        .filter_map(|block| match block["type"].as_str() {
                            Some("text") => block["text"].as_str().map(str::trim).filter(|text| !text.is_empty()).map(|text| json!({ "role": "assistant", "text": clipped(text) })),
                            Some("tool_use") => Some(json!({ "role": "tool", "text": tool_line(block) })),
                            _ => None,
                        })
                        .collect()
                })
                .unwrap_or_default(),
            _ => Vec::new(),
        })
        .collect();
    let skip = messages.len().saturating_sub(CONVERSATION_MESSAGES);
    messages.into_iter().skip(skip).collect()
}

fn transcript_path(session_id: &str) -> Option<std::path::PathBuf> {
    let cached = TRANSCRIPTS.lock().ok().and_then(|cache| cache.get(session_id).cloned());
    if let Some(path) = cached.filter(|path| path.is_file()) {
        return Some(path);
    }
    let path = crate::transcript::find_transcript(session_id)?;
    if let Ok(mut cache) = TRANSCRIPTS.lock() {
        cache.insert(session_id.to_string(), path.clone());
    }
    Some(path)
}

/// 網址查詢字串裡的 since=（手機上次拿到的紀錄檔長度）
fn query_since(path: &str) -> Option<u64> {
    path.split_once('?')?.1.split('&').find_map(|pair| pair.strip_prefix("since="))?.parse().ok()
}

fn conversation(app: &AppHandle, Conversation { agent_id, since }: Conversation) -> Result<Value, String> {
    let agents = snapshot(app)?;
    let agent = agent_in(&agents, agent_id)?;
    let session_id = agent["sessionId"].as_str().ok_or("讀不到這個 agent 的對話紀錄（不是從「+」清單的資料夾開的）")?;
    let path = transcript_path(session_id).ok_or("找不到這個 agent 的對話紀錄")?;
    let length = std::fs::metadata(&path).map_err(|e| e.to_string())?.len();
    // 檔案沒變長就不重讀（手機每 2 秒問一次，多半沒變）
    if since == Some(length) {
        return Ok(json!({ "length": length, "isUnchanged": true }));
    }
    let jsonl = crate::transcript::read_tail(&path).ok_or("讀不到對話紀錄")?;
    Ok(json!({ "length": length, "messages": conversation_of(&jsonl) }))
}

struct Conversation {
    agent_id: u64,
    since: Option<u64>,
}

// ---- HTTP ----

struct Response {
    status: &'static str,
    content_type: &'static str,
    body: String,
}

fn json_response(value: Value) -> Response {
    Response { status: "200 OK", content_type: "application/json; charset=utf-8", body: value.to_string() }
}

fn error_response(status: &'static str, message: &str) -> Response {
    Response { status, content_type: "application/json; charset=utf-8", body: json!({ "error": message }).to_string() }
}

/// http 與 https 的連線都用這個收發（https 是 TLS 包著 TcpStream）
trait Wire: Read + Write {}
impl<T: Read + Write> Wire for T {}

fn write_response(stream: &mut dyn Wire, response: Response) {
    // no-referrer：頁面網址帶 token，不要經由 Referer 外流；no-store：不要留在手機快取
    let head = format!(
        "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nX-Frame-Options: DENY\r\nConnection: close\r\n\r\n",
        response.status,
        response.content_type,
        response.body.len()
    );
    let _ = stream.write_all(head.as_bytes()).and_then(|_| stream.write_all(response.body.as_bytes()));
}

/// 讀到標頭結束為止；回傳標頭，以及跟著標頭一起讀進來的那一段內容
fn read_head(stream: &mut dyn Wire) -> Result<(Head, Vec<u8>), String> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 2048];
    // 標頭要在總時限內收齊：每次 read 的逾時是各自重算的，每隔幾秒送 1 byte 就能一直佔著連線名額
    let started = std::time::Instant::now();
    let head_end = loop {
        if let Some(end) = buffer.windows(4).position(|w| w == b"\r\n\r\n") {
            break end;
        }
        if buffer.len() > MAX_HEAD_BYTES {
            return Err("標頭太長".into());
        }
        if started.elapsed() > REQUEST_TIMEOUT {
            return Err("等標頭等太久".into());
        }
        let read = stream.read(&mut chunk).map_err(|e| e.to_string())?;
        if read == 0 {
            return Err("連線中斷".into());
        }
        buffer.extend_from_slice(&chunk[..read]);
    };
    let head = parse_head(&String::from_utf8_lossy(&buffer[..head_end])).ok_or("看不懂的請求")?;
    Ok((head, buffer[head_end + 4..].to_vec()))
}

/// 一般 API 的內容（很短）：整個讀進來
fn read_small_body(pending: Pending) -> Result<Vec<u8>, String> {
    read_body(pending, MAX_BODY_BYTES)
}

/// 整個內容讀進記憶體，超過 max_bytes 就拒絕（不讀）
fn read_body(Pending { stream, head, received }: Pending, max_bytes: usize) -> Result<Vec<u8>, String> {
    if head.content_length > max_bytes {
        return Err("內容太長".into());
    }
    let mut body = received;
    let mut chunk = [0u8; 2048];
    while body.len() < head.content_length {
        let read = stream.read(&mut chunk).map_err(|e| e.to_string())?;
        if read == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..read]);
    }
    body.truncate(head.content_length);
    Ok(body)
}

struct Pending<'a> {
    stream: &'a mut dyn Wire,
    head: &'a Head,
    received: Vec<u8>,
}

/// 上傳的圖片或影片：先讀開頭判斷類型，再把整個內容邊收邊寫進檔案；沒收完就刪掉半個檔案
fn receive_upload(Pending { stream, head, received }: Pending) -> Result<Value, String> {
    let total = head.content_length;
    if total == 0 {
        return Err("沒有收到檔案".into());
    }
    if total > MAX_UPLOAD_BYTES {
        return Err(format!("檔案太大（上限 {} MB）", MAX_UPLOAD_BYTES >> 20));
    }
    let mut first = received;
    let mut chunk = [0u8; 2048];
    while first.len() < SNIFF_BYTES.min(total) {
        let read = stream.read(&mut chunk).map_err(|e| e.to_string())?;
        if read == 0 {
            return Err("連線中斷".into());
        }
        first.extend_from_slice(&chunk[..read]);
    }
    first.truncate(total);
    let (kind, extension) = media_type(&first).ok_or("只能傳圖片或影片")?;
    let mut random = [0u8; 8];
    getrandom::fill(&mut random).map_err(|e| e.to_string())?;
    let number = u64::from_le_bytes(random) % 1_000_000_000;
    let (path, mut file) = crate::line::images::create_upload(crate::line::images::Upload { number, extension })?;
    let remaining = (total - first.len()) as u64;
    let written = file
        .write_all(&first)
        .and_then(|_| std::io::copy(&mut std::io::Read::take(&mut *stream, remaining), &mut file))
        .map_err(|e| e.to_string());
    let path_text = path.to_string_lossy().into_owned();
    match written {
        Ok(copied) if copied == remaining => Ok(json!({ "path": path_text, "kind": if kind == MediaKind::Image { "image" } else { "video" } })),
        Ok(_) | Err(_) => {
            drop(file);
            let _ = std::fs::remove_file(&path);
            Err("檔案沒有傳完（Wi‑Fi 斷了？），請再傳一次".into())
        }
    }
}

// ---- agent 資料 ----

/// 主畫面上的 agent 清單（lan.js 的 snapshot）
fn snapshot(app: &AppHandle) -> Result<Vec<Value>, String> {
    let text = run_in_main(app, "return window.__paLan?.snapshot() ?? [];", SNAPSHOT_TIMEOUT)?;
    serde_json::from_str::<Vec<Value>>(&text).map_err(|e| e.to_string())
}

fn agent_in(agents: &[Value], agent_id: u64) -> Result<&Value, String> {
    agents.iter().find(|agent| agent["agentId"].as_u64() == Some(agent_id)).ok_or_else(|| "找不到這個 agent（可能已經關掉了）".to_string())
}

/// 終端機最下面的選單；已經回答過、讀不到畫面都是 None
fn menu_on_screen(agent_id: u64) -> Option<Menu> {
    terminal::read_output(agent_id, MENU_LINES).ok().as_deref().and_then(menu_of)
}

/// 選單給手機的樣子：內容（不含框線，窄螢幕會折成好幾行）與每個選項一顆按鈕
fn menu_json(menu: &Menu) -> Value {
    let options: Vec<Value> = menu.options.iter().map(|option| json!({ "digit": option.digit.to_string(), "label": option.label })).collect();
    json!({ "text": screen_excerpt(&menu.text), "options": options })
}

/// 給手機的清單：在等的 agent 附上終端機最下面的選單，選單已經不在就是 null（對話另外用 /conversation 讀）
fn agents_view(app: &AppHandle) -> Result<Value, String> {
    let agents = snapshot(app)?;
    let rows: Vec<Value> = agents
        .into_iter()
        .map(|mut agent| {
            let status = agent["status"].as_str().unwrap_or_default().to_string();
            let agent_id = agent["agentId"].as_u64().unwrap_or_default();
            let can_type = agent["hasTerminal"].as_bool().unwrap_or(false);
            if is_waiting(&status) && can_type {
                agent["menu"] = menu_on_screen(agent_id).as_ref().map_or(Value::Null, menu_json);
            }
            agent
        })
        .collect();
    Ok(json!({ "agents": rows }))
}

fn body_field(body: &[u8], key: &str) -> Result<String, String> {
    serde_json::from_slice::<Value>(body).ok().and_then(|value| value[key].as_str().map(str::to_string)).ok_or_else(|| format!("缺少 {key}"))
}

fn press_key(app: &AppHandle, agent_id: u64, body: &[u8]) -> Result<Value, String> {
    let key = key_sequence(&body_field(body, "key")?).ok_or("只能按 1～9 或 Esc")?;
    let agents = snapshot(app)?;
    let agent = agent_in(&agents, agent_id)?;
    if !agent["hasTerminal"].as_bool().unwrap_or(false) {
        return Err("這個 agent 不是工坊開的，沒辦法替它按鍵".into());
    }
    // 選單已經不在了（在電腦上回答過）就不按，免得數字被當成打字。看畫面不看狀態：狀態會晚一點才變
    if menu_on_screen(agent_id).is_none() && !terminal::shows_menu(agent_id) {
        return Err("它已經沒有在等你選了".into());
    }
    terminal::send_key(agent_id, key).map(|_| json!({ "ok": true }))
}

fn send_text(app: &AppHandle, agent_id: u64, body: &[u8]) -> Result<Value, String> {
    let text = terminal::sanitize_input(&body_field(body, "text")?)?;
    let agents = snapshot(app)?;
    let agent = agent_in(&agents, agent_id)?;
    if !agent["hasTerminal"].as_bool().unwrap_or(false) {
        return Err("這個 agent 不是工坊開的，沒辦法傳話給它".into());
    }
    // 選單在畫面上時打字＋Enter 會選到選項
    if is_waiting(agent["status"].as_str().unwrap_or_default()) || terminal::shows_menu(agent_id) {
        return Err("它正在等你從選單選一個，請用上面的按鈕回答".into());
    }
    // 普通終端機沒有對話，傳過去的就是指令；有對話的是 Claude，它結束了就不能送（會被當成指令執行）
    let send = if agent["sessionId"].is_string() { terminal::send_to_claude } else { terminal::send_text };
    send(agent_id, &text).map(|_| json!({ "ok": true }))
}

fn terminal_agent(app: &AppHandle, agent_id: u64) -> Result<Value, String> {
    let agents = snapshot(app)?;
    let agent = agent_in(&agents, agent_id)?.clone();
    if !agent["hasTerminal"].as_bool().unwrap_or(false) {
        return Err("這個 agent 不是工坊開的，沒辦法操作它".into());
    }
    Ok(agent)
}

fn screen(app: &AppHandle, agent_id: u64) -> Result<Value, String> {
    terminal_agent(app, agent_id)?;
    terminal::read_output(agent_id, SCREEN_LINES).map(|screen| json!({ "screen": screen }))
}

/// 即時終端機的 xterm.js（repo 的 src/vendor/xterm，MIT 授權），與跟主視窗共用的 phone-clip.js
fn vendor_file(name: &str) -> Response {
    match name {
        "xterm.js" => Response { status: "200 OK", content_type: "text/javascript; charset=utf-8", body: include_str!("vendor/xterm/xterm.js").to_string() },
        "xterm.css" => Response { status: "200 OK", content_type: "text/css; charset=utf-8", body: include_str!("vendor/xterm/xterm.css").to_string() },
        "phone-clip.js" => Response { status: "200 OK", content_type: "text/javascript; charset=utf-8", body: include_str!("phone-clip.js").to_string() },
        _ => error_response("404 Not Found", "沒有這個檔案"),
    }
}

/// 同時開著的即時終端機上限：每條佔一條執行緒與一條到 pixel-agents server 的連線
const MAX_STREAMS: usize = 4;
static OPEN_STREAMS: AtomicUsize = AtomicUsize::new(0);
/// 這麼久沒有輸出就送一個空行：寫不出去代表手機已經離開，收掉這條
const STREAM_IDLE: Duration = Duration::from_secs(5);

/// 一行一則 JSON（server 的 replay／output／exit 原樣轉送），回應不設長度、一直開著，手機用 fetch 邊收邊畫；
/// 手機關掉頁面或切走時中斷連線，這裡下一次寫入失敗就結束
fn stream_terminal(app: &AppHandle, stream: &mut dyn Wire, agent_id: u64) {
    if let Err(error) = terminal_agent(app, agent_id) {
        return write_response(stream, error_response("400 Bad Request", &error));
    }
    if OPEN_STREAMS.fetch_add(1, Ordering::SeqCst) >= MAX_STREAMS {
        OPEN_STREAMS.fetch_sub(1, Ordering::SeqCst);
        return write_response(stream, error_response("429 Too Many Requests", "即時終端機開太多了，先收起幾個"));
    }
    let head = "HTTP/1.1 200 OK\r\nContent-Type: application/x-ndjson; charset=utf-8\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nConnection: close\r\n\r\n";
    let mut send = |text: &str| stream.write_all(text.as_bytes()).and_then(|_| stream.flush()).is_ok();
    if send(head) {
        // 手機連線關掉（lan_stop）後，已經開著的即時終端機也要跟著結束，不能繼續送畫面
        let is_running = || SERVER.lock().is_ok_and(|server| server.is_some());
        let result = terminal::follow(agent_id, STREAM_IDLE, |frame| is_running() && send(&format!("{}\n", frame.unwrap_or_default())));
        if let Err(error) = result {
            send(&format!("{}\n", json!({ "type": "error", "message": error })));
        }
    }
    OPEN_STREAMS.fetch_sub(1, Ordering::SeqCst);
}

/// 即時終端機的打字：原樣送進終端機（含 Enter、方向鍵、Ctrl 組合），跟看著電腦打字一樣
fn type_input(app: &AppHandle, agent_id: u64, body: &[u8]) -> Result<Value, String> {
    let data = body_field(body, "data")?;
    if data.is_empty() || data.chars().count() > terminal::MAX_INPUT_CHARS {
        return Err(format!("一次最多送 {} 字", terminal::MAX_INPUT_CHARS));
    }
    terminal_agent(app, agent_id)?;
    terminal::send_key(agent_id, &data).map(|_| json!({ "ok": true }))
}

/// 直接按鍵：不像選單按鈕那樣先確認「在等你選」，看著終端機畫面按什麼就送什麼
fn press_control(app: &AppHandle, agent_id: u64, body: &[u8]) -> Result<Value, String> {
    let key = control_sequence(&body_field(body, "key")?).ok_or("沒有這個按鍵")?;
    terminal_agent(app, agent_id)?;
    terminal::send_key(agent_id, key).map(|_| json!({ "ok": true }))
}

/// 主畫面的 lan.js 去做（關 agent、開 agent 都要用 pixel-agents 畫面裡的功能）；參數一律 JSON 編碼後才放進腳本
fn ask_main(app: &AppHandle, call: &str, args: Value, timeout: Duration) -> Result<Value, String> {
    let text = run_in_main(app, &format!("return await window.__paLan.{call}({args});"), timeout)?;
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

fn close_agent(app: &AppHandle, agent_id: u64) -> Result<Value, String> {
    terminal_agent(app, agent_id)?;
    ask_main(app, "closeAgent", json!(agent_id), LAUNCH_TIMEOUT)
}

fn launch(app: &AppHandle, body: &[u8]) -> Result<Value, String> {
    let request: Value = serde_json::from_slice(body).map_err(|_| "看不懂的請求".to_string())?;
    let path = request["path"].as_str().ok_or("缺少 path")?;
    let name = request["name"].as_str().unwrap_or_default();
    ask_main(app, "launch", json!({ "path": path, "name": name }), LAUNCH_TIMEOUT)
}

/// 綁定的結果：這次才綁上（電腦畫面要跟著變），還是原本那支再確認一次
#[derive(Debug, PartialEq)]
enum Paired {
    Fresh(String),
    Again(String),
}

impl Paired {
    fn device(&self) -> &str {
        match self {
            Paired::Fresh(device) | Paired::Again(device) => device,
        }
    }
}

/// 綁定手機：還沒綁就發一組新的裝置碼；已經綁了，只有原本那支（帶著對的裝置碼）能再確認一次
fn pair(device: &Mutex<Option<String>>, given: Option<&str>) -> Result<Paired, String> {
    let mut slot = device.lock().map_err(|e| e.to_string())?;
    if let Some(bound) = slot.as_deref() {
        return match given {
            Some(given) if is_same_token(bound, given) => Ok(Paired::Again(bound.to_string())),
            _ => Err("已經有別支手機綁定了。要換手機，請在電腦的工坊把手機連線關掉再打開，掃新的 QR Code".into()),
        };
    }
    let mut random = [0u8; TOKEN_BYTES];
    getrandom::fill(&mut random).map_err(|e| format!("產生不了裝置碼：{e}"))?;
    let fresh = hex(&random);
    *slot = Some(fresh.clone());
    Ok(Paired::Fresh(fresh))
}

/// 手機剛綁上：通知主畫面重問 lan_status（lan.js 的 __paLanChanged：📱 鈕變綠、開著的 QR Code 視窗顯示「已連上」）
static LAN_CHANGED: PageNotice = PageNotice::new("window.__paLanChanged?.()");

fn is_paired_device(device: &Mutex<Option<String>>, given: Option<&str>) -> bool {
    let Ok(slot) = device.lock() else { return false };
    matches!((slot.as_deref(), given), (Some(bound), Some(given)) if is_same_token(bound, given))
}

fn handle(app: &AppHandle, stream: &mut dyn Wire, Auth { token, device }: Auth) {
    let Ok((head, received)) = read_head(stream) else { return };
    let route = route_of(&head.method, &head.path);
    let given = if matches!(route, Route::Page | Route::Vendor(_)) { query_token(&head.path).map(str::to_string) } else { head.token.clone() };
    // 先驗連線碼，才讀內容（上傳的檔案也是驗過才開始收）
    if !given.is_some_and(|given| is_same_token(token, &given)) {
        return write_response(stream, error_response("403 Forbidden", "連線碼不對或已經過期。請在電腦的工坊重新掃 QR Code"));
    }
    // 頁面本身不含資料，誰拿到連線碼都能打開；API 要再對裝置碼（綁定的那支手機才有）
    if route == Route::Pair {
        let paired = pair(device, head.device.as_deref());
        if matches!(paired, Ok(Paired::Fresh(_))) {
            LAN_CHANGED.send(app);
        }
        let response = paired.map_or_else(|error| error_response("403 Forbidden", &error), |paired| json_response(json!({ "device": paired.device() })));
        return write_response(stream, response);
    }
    if !matches!(route, Route::Page | Route::Vendor(_)) && !is_paired_device(device, head.device.as_deref()) {
        return write_response(stream, error_response("403 Forbidden", "這支手機沒有綁定。請在電腦的工坊重新打開手機連線，掃新的 QR Code"));
    }
    let pending = Pending { stream: &mut *stream, head: &head, received };
    let result = match route {
        Route::Page => return write_response(pending.stream, Response { status: "200 OK", content_type: "text/html; charset=utf-8", body: PAGE.to_string() }),
        Route::NotFound => return write_response(pending.stream, error_response("404 Not Found", "沒有這個路徑")),
        Route::Vendor(name) => return write_response(pending.stream, vendor_file(name)),
        Route::Stream(agent_id) => return stream_terminal(app, pending.stream, agent_id),
        Route::Input(agent_id) => read_small_body(pending).and_then(|body| type_input(app, agent_id, &body)),
        Route::Upload => receive_upload(pending),
        Route::Agents => agents_view(app),
        Route::Key(agent_id) => read_small_body(pending).and_then(|body| press_key(app, agent_id, &body)),
        Route::Text(agent_id) => read_small_body(pending).and_then(|body| send_text(app, agent_id, &body)),
        Route::Screen(agent_id) => screen(app, agent_id),
        Route::Conversation(agent_id) => conversation(app, Conversation { agent_id, since: query_since(&head.path) }),
        Route::Control(agent_id) => read_small_body(pending).and_then(|body| press_control(app, agent_id, &body)),
        Route::Close(agent_id) => close_agent(app, agent_id),
        Route::Folders => ask_main(app, "folders", Value::Null, SNAPSHOT_TIMEOUT),
        Route::Notify => Ok(crate::phone_push::ntfy_status()),
        Route::NotifyEnable => crate::phone_push::enable_ntfy().inspect(|_| {
            // 電腦這邊的手機通知要重讀設定，不然它以為還沒開任何管道，不會把事件送出去
            if let Some(main) = tauri::Manager::get_webview(app, "main") {
                let _ = main.eval("window.__paPhonePush?.reload?.()");
            }
        }),
        Route::NotifyTest => Ok(json!({ "failures": crate::phone_push::send_test() })),
        Route::Launch => read_small_body(pending).and_then(|body| launch(app, &body)),
        Route::CameraOffer => read_body(pending, MAX_CAMERA_BODY_BYTES).and_then(|body| start_camera(app, &body)),
        // 長輪詢：等的是 Condvar，不佔 socket 的讀取逾時；沒事 15 秒回一次「還沒」，手機立刻再問
        Route::CameraAnswer(session) => Ok(match MAILBOX.wait_answer(session, lan_camera::POLL_WAIT) {
            Waited::Ready(sdp) => json!({ "sdp": sdp }),
            Waited::Pending => json!({ "isPending": true }),
            Waited::Gone => json!({ "isGone": true }),
        }),
        Route::CameraAlive(session) => Ok(json!({ "isGone": MAILBOX.wait_gone(session, lan_camera::POLL_WAIT) })),
        Route::CameraOff => {
            MAILBOX.close();
            tell_app_to_stop_camera(app);
            Ok(json!({ "ok": true }))
        }
        Route::Pair => unreachable!("上面已經處理"),
    };
    let response = result.map_or_else(|error| error_response("400 Bad Request", &error), json_response);
    write_response(stream, response);
}

/// 手機開了取景：存下它的 offer，通知主畫面開小窗接收。主畫面還沒載入也沒關係，它載入時會用 phone_camera_pending 補問
fn start_camera(app: &AppHandle, body: &[u8]) -> Result<Value, String> {
    let sdp = body_field(body, "sdp")?;
    if !lan_camera::is_sdp(&sdp) {
        return Err("看不懂的取景連線資訊".into());
    }
    let session = MAILBOX.offer(sdp.clone());
    let script = format!("return window.__paPhoneCam?.offer({{ session: {session}, sdp: {} }}) ?? false;", json!(sdp));
    let is_shown = run_in_main(app, &script, SNAPSHOT_TIMEOUT).is_ok_and(|reply| reply == "true");
    Ok(json!({ "session": session, "isShown": is_shown }))
}

/// 通知主畫面收掉取景小窗與連線。通知不到（主畫面已經關了）也沒事：沒有小窗要收，信箱那邊已經結束
fn tell_app_to_stop_camera(app: &AppHandle) {
    let _ = run_in_main(app, "window.__paPhoneCam?.stop({ isFromPhone: true }); return true;", SNAPSHOT_TIMEOUT);
}

/// Claude 要手機相機的一張畫面（MCP 工具 phone_camera_snapshot 經瀏覽器控制埠來這裡）：
/// 由主畫面從正在播的即時影片擷取一張；手機沒開取景、或使用者在小窗按了停止就沒有畫面可拿，直接回說明。
/// 存成圖片（跟手機上傳的同一個資料夾，一天後清），回傳路徑讓 Claude 用 Read 看
pub(crate) fn camera_snapshot(app: &AppHandle) -> Result<String, String> {
    let reply = run_in_main(app, "if (!window.__paPhoneCam) throw new Error('工坊的畫面還沒準備好，稍等再試'); return await window.__paPhoneCam.snapshot();", LAUNCH_TIMEOUT)?;
    let encoded: String = serde_json::from_str(&reply).map_err(|e| format!("看不懂主畫面回的畫面：{e}"))?;
    let path = save_picture(&encoded)?;
    Ok(format!("已從使用者手機的即時取景擷取一張畫面，存在：{}\n用 Read 工具打開這個檔案就能看到。", path.to_string_lossy()))
}

/// 主畫面回的圖（base64）存成檔案，跟手機上傳的同一個資料夾，一天後清
fn save_picture(encoded: &str) -> Result<std::path::PathBuf, String> {
    let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, encoded).map_err(|e| format!("畫面格式不對：{e}"))?;
    let Some((MediaKind::Image, extension)) = media_type(&bytes) else {
        return Err("主畫面回的不是圖片".into());
    };
    let mut random = [0u8; 8];
    getrandom::fill(&mut random).map_err(|e| e.to_string())?;
    let number = u64::from_le_bytes(random) % 1_000_000_000;
    let (path, mut file) = crate::line::images::create_upload(crate::line::images::Upload { number, extension })?;
    file.write_all(&bytes).map_err(|e| format!("存不了畫面：{e}"))?;
    Ok(path)
}

const MIN_CLIP_SECONDS: f64 = 0.2;
// 跟主畫面留著的長度一樣（phone-clip.js 的 KEEP_MS）
const MAX_CLIP_SECONDS: f64 = 30.0;
const MIN_CLIP_FRAMES: u64 = 2;
const MAX_CLIP_FRAMES: u64 = 24;

#[derive(Debug, PartialEq)]
struct ClipRequest {
    is_next: bool,
    seconds: f64,
    // 沒說就由主畫面用預設格數
    frames: Option<u64>,
    start_at: Option<String>,
}

fn clip_frames(args: &Value) -> Result<Option<u64>, String> {
    let Some(frames) = args.get("frames") else { return Ok(None) };
    match frames.as_u64() {
        Some(count) if (MIN_CLIP_FRAMES..=MAX_CLIP_FRAMES).contains(&count) => Ok(Some(count)),
        _ => Err(format!("frames 要是 {MIN_CLIP_FRAMES}～{MAX_CLIP_FRAMES} 的整數")),
    }
}

/// phone_camera_clip 的參數（純計算）。超出範圍直接回錯誤，免得 Claude 以為拿到的是它要的那段
fn clip_request(args: &Value) -> Result<ClipRequest, String> {
    let seconds = args["seconds"].as_f64().ok_or("缺少 seconds（要看幾秒）")?;
    if !(MIN_CLIP_SECONDS..=MAX_CLIP_SECONDS).contains(&seconds) {
        return Err(format!("seconds 要在 {MIN_CLIP_SECONDS}～{MAX_CLIP_SECONDS} 之間"));
    }
    let start_at = args["start_at"].as_str().map(str::to_string);
    let is_next = match args["when"].as_str() {
        None | Some("past") => false,
        Some("next") if start_at.is_some() => return Err("start_at 是細看已經拍到的畫面，不能跟 when=next 一起用".into()),
        Some("next") => true,
        Some(_) => return Err("when 只能是 past（剛剛過去）或 next（從現在起）".into()),
    };
    Ok(ClipRequest { is_next, seconds, frames: clip_frames(args)?, start_at })
}

/// Claude 要一段畫面（MCP 工具 phone_camera_clip）：主畫面從留著的最近 30 秒（或接下來幾秒）挑幾格排成一張拼圖，這裡存成檔案
pub(crate) fn camera_clip(app: &AppHandle, args: &Value) -> Result<String, String> {
    let ClipRequest { is_next, seconds, frames, start_at } = clip_request(args)?;
    let mut request = json!({ "when": if is_next { "next" } else { "past" }, "seconds": seconds, "startAt": start_at });
    if let Some(count) = frames {
        request["frames"] = count.into();
    }
    let script = format!("if (!window.__paPhoneCam) throw new Error('工坊的畫面還沒準備好，稍等再試'); return await window.__paPhoneCam.clip({request});");
    let recording = if is_next { Duration::from_secs_f64(seconds) } else { Duration::ZERO };
    let reply = run_in_main(app, &script, LAUNCH_TIMEOUT + recording)?;
    let clip: Value = serde_json::from_str(&reply).map_err(|e| format!("看不懂主畫面回的畫面：{e}"))?;
    let path = save_picture(clip["png"].as_str().ok_or("主畫面沒有回畫面")?)?;
    let summary = clip["summary"].as_str().unwrap_or_default();
    Ok(format!("已把手機取景的一段排成連拍拼圖，存在：{}\n{summary}\n用 Read 工具打開這個檔案就能看到。", path.to_string_lossy()))
}

/// 主畫面剛載入時補問：有沒有手機送來、還沒回的取景連線
#[tauri::command]
pub fn phone_camera_pending() -> Option<Value> {
    MAILBOX.pending_offer().map(|(session, sdp)| json!({ "session": session, "sdp": sdp }))
}

/// 主畫面接下取景連線後，把 answer 交給等著的手機
#[tauri::command]
pub fn phone_camera_answer(session: u64, sdp: String) -> Result<(), String> {
    if !lan_camera::is_sdp(&sdp) {
        return Err("看不懂的連線資訊".into());
    }
    MAILBOX.answer(session, sdp)
}

/// 使用者在主畫面小窗按了停止：結束這次，手機的等待會被放走並收掉相機
#[tauri::command]
pub fn phone_camera_ended() {
    MAILBOX.close();
}

struct Auth<'a> {
    token: &'a str,
    device: &'a Mutex<Option<String>>,
}

fn serve(Serving { app, listener, token, device, stop, tls }: Serving) {
    let active = Arc::new(AtomicUsize::new(0));
    while !stop.load(Ordering::Relaxed) {
        match listener.accept() {
            // lan_stop 叫醒的那一次
            Ok(_) if stop.load(Ordering::Relaxed) => break,
            Ok((stream, peer)) => {
                if !is_lan_peer(peer.ip()) || active.load(Ordering::Relaxed) >= MAX_CONNECTIONS {
                    continue;
                }
                // 終端機輸出與按鍵都是小封包：不要等湊滿才送
                let _ = stream.set_nodelay(true);
                let (app, token, device, active, tls) = (app.clone(), token.clone(), device.clone(), active.clone(), tls.clone());
                active.fetch_add(1, Ordering::Relaxed);
                std::thread::spawn(move || {
                    serve_connection(&app, stream, &tls, Auth { token: &token, device: &device });
                    active.fetch_sub(1, Ordering::Relaxed);
                });
            }
            Err(_) => std::thread::sleep(ACCEPT_RETRY),
        }
    }
}

struct Serving {
    app: AppHandle,
    listener: TcpListener,
    token: String,
    device: Arc<Mutex<Option<String>>>,
    stop: Arc<AtomicBool>,
    tls: Arc<rustls::ServerConfig>,
}

/// 看第一個位元組分 https 與 http，包好之後交給 handle（同一個埠兩種都收）
fn serve_connection(app: &AppHandle, stream: TcpStream, tls: &Arc<rustls::ServerConfig>, auth: Auth) {
    let _ = stream.set_read_timeout(Some(REQUEST_TIMEOUT));
    let _ = stream.set_write_timeout(Some(REQUEST_TIMEOUT));
    // peek 不會取走位元組；逾時或對方沒送東西就關掉
    let mut first = [0u8; 1];
    if !matches!(stream.peek(&mut first), Ok(1)) {
        return;
    }
    if !lan_tls::is_tls_hello(first[0]) {
        let mut stream = stream;
        return handle(app, &mut stream, auth);
    }
    let Ok(connection) = rustls::ServerConnection::new(tls.clone()) else { return };
    let mut secure = rustls::StreamOwned::new(connection, stream);
    handle(app, &mut secure, auth);
    // 正常結束 TLS：不然瀏覽器會把「沒收到結束通知」當成連線被截斷
    secure.conn.send_close_notify();
    let _ = secure.flush();
}

// ---- 開關 ----

fn lan_ip() -> Result<IpAddr, String> {
    let socket = UdpSocket::bind("0.0.0.0:0").map_err(|e| e.to_string())?;
    socket.connect(ROUTE_PROBE).map_err(|_| "這台電腦沒有連上網路（找不到區網 IP）".to_string())?;
    let ip = socket.local_addr().map_err(|e| e.to_string())?.ip();
    if !is_lan_peer(ip) {
        return Err(format!("這台電腦的 IP（{ip}）不是區網位址，手機連線只在家裡或公司的 Wi‑Fi 用"));
    }
    Ok(ip)
}

fn bind() -> Result<TcpListener, String> {
    TcpListener::bind(("0.0.0.0", PREFERRED_PORT))
        .or_else(|_| TcpListener::bind(("0.0.0.0", 0)))
        .map_err(|e| format!("開不了區網連接埠：{e}"))
}

pub(crate) fn qr_svg(url: &str) -> Result<String, String> {
    let code = qrcode::QrCode::new(url.as_bytes()).map_err(|e| e.to_string())?;
    Ok(code.render::<qrcode::render::svg::Color>().min_dimensions(QR_MIN_PX, QR_MIN_PX).build())
}

fn status_of(server: Option<&Server>) -> Result<Value, String> {
    let Some(server) = server else { return Ok(json!({ "isRunning": false })) };
    let is_paired = server.device.lock().is_ok_and(|device| device.is_some());
    Ok(json!({ "isRunning": true, "url": server.url, "qrSvg": qr_svg(&server.url)?, "isPaired": is_paired }))
}

fn start(app: AppHandle) -> Result<Value, String> {
    let mut slot = SERVER.lock().map_err(|e| e.to_string())?;
    if slot.is_some() {
        return status_of(slot.as_ref());
    }
    let ip = lan_ip()?;
    let tls = lan_tls::server_config(ip)?;
    let listener = bind()?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let mut random = [0u8; TOKEN_BYTES];
    getrandom::fill(&mut random).map_err(|e| format!("產生不了連線碼：{e}"))?;
    let token = hex(&random);
    let url = format!("http://{}/?t={token}", SocketAddr::new(ip, port));
    let stop = Arc::new(AtomicBool::new(false));
    let device = Arc::new(Mutex::new(None));
    // 上一輪的取景不能帶到新的連線
    MAILBOX.close();
    let serving = Serving { app, listener, token, device: device.clone(), stop: stop.clone(), tls };
    std::thread::spawn(move || serve(serving));
    *slot = Some(Server { stop, port, url, device });
    status_of(slot.as_ref())
}

#[tauri::command]
pub fn lan_status() -> Result<Value, String> {
    status_of(SERVER.lock().map_err(|e| e.to_string())?.as_ref())
}

#[tauri::command]
pub async fn lan_start(app: AppHandle) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || start(app)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn lan_stop(app: AppHandle) -> Result<(), String> {
    if let Some(server) = SERVER.lock().map_err(|e| e.to_string())?.take() {
        server.stop();
    }
    // 關掉手機連線就沒有取景了：放走手機的等待，也收掉主畫面的小窗（要等主畫面回覆，所以放到背景執行緒，不卡住指令執行緒）
    MAILBOX.close();
    tauri::async_runtime::spawn_blocking(move || tell_app_to_stop_camera(&app)).await.map_err(|e| e.to_string())
}

/// 結束程式、或程式留在背景只等別的視窗時：關掉手機連線（不經過前端）
pub fn shutdown() {
    if let Some(server) = SERVER.lock().ok().and_then(|mut server| server.take()) {
        server.stop();
    }
    MAILBOX.close();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_lan_peers_are_allowed() {
        let allowed = ["192.168.1.5", "10.0.0.2", "172.16.3.4", "127.0.0.1", "169.254.1.1", "::1", "fd12::1", "fe80::1", "::ffff:192.168.0.9"];
        let refused = ["8.8.8.8", "172.32.0.1", "100.64.0.1", "2001:4860::8888", "::ffff:1.1.1.1"];
        assert!(allowed.iter().all(|ip| is_lan_peer(ip.parse().unwrap())), "允許的被擋了");
        assert!(refused.iter().all(|ip| !is_lan_peer(ip.parse().unwrap())), "外面的被放行了");
    }

    #[test]
    fn token_comparison() {
        assert!(is_same_token("abc123", "abc123"));
        assert!(!is_same_token("abc123", "abc124"));
        assert!(!is_same_token("abc123", "abc12"));
        assert!(!is_same_token("abc", ""));
    }

    #[test]
    fn routes() {
        assert_eq!(route_of("GET", "/?t=x"), Route::Page);
        assert_eq!(route_of("GET", "/api/agents"), Route::Agents);
        assert_eq!(route_of("POST", "/api/agents/7/key"), Route::Key(7));
        assert_eq!(route_of("POST", "/api/agents/12/text"), Route::Text(12));
        assert_eq!(route_of("POST", "/api/upload"), Route::Upload);
        assert_eq!(route_of("GET", "/api/agents/4/screen"), Route::Screen(4));
        assert_eq!(route_of("GET", "/api/agents/4/stream"), Route::Stream(4));
        assert_eq!(route_of("POST", "/api/agents/4/input"), Route::Input(4));
        assert_eq!(route_of("GET", "/vendor/xterm.js?t=abc"), Route::Vendor("xterm.js"));
        assert_eq!(route_of("GET", "/vendor/phone-clip.js?t=abc"), Route::Vendor("phone-clip.js"));
        assert_eq!(route_of("GET", "/vendor/other.js"), Route::NotFound);
        assert_eq!(route_of("POST", "/api/agents/4/control"), Route::Control(4));
        assert_eq!(route_of("POST", "/api/agents/4/close"), Route::Close(4));
        assert_eq!(route_of("GET", "/api/folders"), Route::Folders);
        assert_eq!(route_of("POST", "/api/launch"), Route::Launch);
        assert_eq!(route_of("POST", "/api/camera/offer"), Route::CameraOffer);
        assert_eq!(route_of("GET", "/api/notify"), Route::Notify);
        assert_eq!(route_of("POST", "/api/notify/enable"), Route::NotifyEnable);
        assert_eq!(route_of("POST", "/api/notify/test"), Route::NotifyTest);
        assert_eq!(route_of("GET", "/api/camera/answer?session=3"), Route::CameraAnswer(3));
        assert_eq!(route_of("GET", "/api/camera/alive?session=3"), Route::CameraAlive(3));
        assert_eq!(route_of("GET", "/api/camera/answer"), Route::NotFound, "沒說是哪一次連線就不回");
        assert_eq!(route_of("POST", "/api/camera/off"), Route::CameraOff);
        assert_eq!(route_of("GET", "/api/camera/offer"), Route::NotFound);
        assert_eq!(route_of("POST", "/api/pair"), Route::Pair);
        assert_eq!(route_of("GET", "/api/agents/4/close"), Route::NotFound);
        assert_eq!(route_of("GET", "/api/upload"), Route::NotFound);
        assert_eq!(route_of("GET", "/api/agents/7/key"), Route::NotFound);
        assert_eq!(route_of("POST", "/api/agents/x/key"), Route::NotFound);
        assert_eq!(route_of("GET", "/../etc"), Route::NotFound);
    }

    #[test]
    fn head_and_query_token() {
        let head = parse_head("POST /api/agents/3/text HTTP/1.1\r\nHost: 192.168.1.2:3190\r\nX-PA-Token: abc\r\nContent-Length: 12").unwrap();
        assert_eq!((head.method.as_str(), head.path.as_str(), head.token.as_deref(), head.content_length), ("POST", "/api/agents/3/text", Some("abc"), 12));
        assert_eq!(query_token("/?t=abc&x=1"), Some("abc"));
        assert_eq!(query_token("/?x=1"), None);
        assert_eq!(query_token("/"), None);
    }

    #[test]
    fn clip_requests_are_checked_before_reaching_the_page() {
        let past = clip_request(&json!({ "seconds": 10 })).unwrap();
        assert_eq!(past, ClipRequest { is_next: false, seconds: 10.0, frames: None, start_at: None });
        let next = clip_request(&json!({ "when": "next", "seconds": 1.5, "frames": 24 })).unwrap();
        assert_eq!(next, ClipRequest { is_next: true, seconds: 1.5, frames: Some(24), start_at: None });
        assert_eq!(clip_request(&json!({ "seconds": 1, "start_at": "14:03:22.4" })).unwrap().start_at.as_deref(), Some("14:03:22.4"));
        let bad = [
            json!({}),
            json!({ "seconds": 0 }),
            json!({ "seconds": 31 }),
            json!({ "seconds": 5, "frames": 25 }),
            json!({ "seconds": 5, "frames": 1 }),
            json!({ "seconds": 5, "when": "later" }),
            json!({ "seconds": 5, "when": "next", "start_at": "14:03:22" }),
        ];
        bad.iter().for_each(|args| assert!(clip_request(args).is_err(), "{args}"));
    }

    #[test]
    fn only_menu_keys() {
        assert_eq!(key_sequence("3"), Some("3"));
        assert_eq!(key_sequence("esc"), Some(ESC));
        assert_eq!(key_sequence("0"), None);
        assert_eq!(key_sequence("12"), None);
        assert_eq!(key_sequence("\u{3}"), None);
    }

    #[test]
    fn menu_for_the_phone_has_text_and_one_button_per_option() {
        let menu = menu_of("────────────\n Bash command\n╌╌╌╌╌╌╌╌\n   ls\n ❯ 1. Yes\n   2. No").unwrap();
        assert_eq!(
            menu_json(&menu),
            json!({ "text": "Bash command\n   ls\n ❯ 1. Yes\n   2. No", "options": [{ "digit": "1", "label": "Yes" }, { "digit": "2", "label": "No" }] })
        );
    }

    #[test]
    fn control_keys() {
        assert_eq!(control_sequence("enter"), Some("\r"));
        assert_eq!(control_sequence("shift-tab"), Some("\u{1b}[Z"));
        assert_eq!(control_sequence("ctrl-c"), Some("\u{3}"));
        assert_eq!(control_sequence("2"), Some("2"));
        assert_eq!(control_sequence("esc"), Some(ESC));
        assert_eq!(control_sequence("ctrl-d"), None, "沒列出來的組合鍵不送");
        assert_eq!(control_sequence("rm -rf"), None);
    }

    #[test]
    fn first_device_pairs_and_others_are_refused() {
        let device = Mutex::new(None);
        assert!(!is_paired_device(&device, Some("x")), "還沒綁就不能用");
        let Ok(Paired::Fresh(first)) = pair(&device, None) else { panic!("第一支要是新綁的") };
        assert!(is_paired_device(&device, Some(&first)));
        assert_eq!(pair(&device, Some(&first)), Ok(Paired::Again(first.clone())), "原本那支重新整理頁面可以再確認，不算新綁");
        assert!(pair(&device, None).is_err(), "第二支手機綁不上");
        assert!(pair(&device, Some("guess")).is_err());
        assert!(!is_paired_device(&device, Some("guess")));
        assert!(!is_paired_device(&device, None));
    }

    #[test]
    fn conversation_keeps_text_and_summarizes_tools() {
        let lines = [
            json!({ "type": "user", "message": { "content": "幫我編譯" } }),
            json!({ "type": "user", "isMeta": true, "message": { "content": "系統插的" } }),
            json!({ "type": "user", "message": { "content": "<command-name>/clear</command-name>" } }),
            json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": "好，開始。" }, { "type": "tool_use", "name": "Bash", "input": { "command": "cargo build\n--release", "description": "編譯" } }] } }),
            json!({ "type": "user", "message": { "content": [{ "type": "tool_result", "content": "很長的輸出" }] } }),
            json!({ "type": "assistant", "isSidechain": true, "message": { "content": [{ "type": "text", "text": "子代理的" }] } }),
            json!({ "type": "assistant", "message": { "content": [{ "type": "tool_use", "name": "Read", "input": { "file_path": "C:/a/lan.rs" } }, { "type": "text", "text": "編好了。" }] } }),
        ];
        let jsonl = format!("{{\"type\":\"assi\n{}", lines.iter().map(Value::to_string).collect::<Vec<_>>().join("\n"));
        let got: Vec<(String, String)> = conversation_of(&jsonl).iter().map(|m| (m["role"].as_str().unwrap().into(), m["text"].as_str().unwrap().into())).collect();
        let want = [("user", "幫我編譯"), ("assistant", "好，開始。"), ("tool", "🔧 Bash：編譯"), ("tool", "🔧 Read：C:/a/lan.rs"), ("assistant", "編好了。")];
        assert_eq!(got, want.map(|(role, text)| (role.to_string(), text.to_string())));
    }

    #[test]
    fn conversation_keeps_only_the_latest_messages() {
        let jsonl = (0..CONVERSATION_MESSAGES + 5).map(|n| json!({ "type": "user", "message": { "content": format!("第{n}則") } }).to_string()).collect::<Vec<_>>().join("\n");
        let got = conversation_of(&jsonl);
        assert_eq!(got.len(), CONVERSATION_MESSAGES);
        assert_eq!(got[0]["text"], "第5則");
        assert_eq!(query_since("/api/agents/1/conversation?since=123"), Some(123));
        assert_eq!(query_since("/api/agents/1/conversation"), None);
    }

    #[test]
    fn long_replies_keep_the_end() {
        let long = "字".repeat(REPLY_MAX_CHARS + 10);
        let kept = clipped(&long);
        assert!(kept.starts_with('…'));
        assert_eq!(kept.chars().count(), REPLY_MAX_CHARS + 1);
        assert_eq!(clipped("短"), "短");
    }

    #[test]
    fn media_types_by_content() {
        let ftyp = |brand: &[u8; 4]| [&[0, 0, 0, 0x18][..], b"ftyp", brand].concat();
        assert_eq!(media_type(&[0xff, 0xd8, 0xff, 0xe0]), Some((MediaKind::Image, "jpg")));
        assert_eq!(media_type(b"\x89PNG\r\n"), Some((MediaKind::Image, "png")));
        assert_eq!(media_type(b"RIFF\0\0\0\0WEBPVP8"), Some((MediaKind::Image, "webp")));
        assert_eq!(media_type(&ftyp(b"heic")), Some((MediaKind::Image, "heic")));
        assert_eq!(media_type(&ftyp(b"qt  ")), Some((MediaKind::Video, "mov")));
        assert_eq!(media_type(&ftyp(b"isom")), Some((MediaKind::Video, "mp4")));
        assert_eq!(media_type(&[0x1a, 0x45, 0xdf, 0xa3]), Some((MediaKind::Video, "webm")));
        assert_eq!(media_type(b"MZ\x90\0"), None, "執行檔不收");
        assert_eq!(media_type(b"<html>"), None);
        assert_eq!(media_type(&[]), None);
    }

    #[test]
    fn qr_code_is_svg() {
        assert!(qr_svg("http://192.168.1.2:3190/?t=abc").unwrap().contains("<svg"));
    }
}
