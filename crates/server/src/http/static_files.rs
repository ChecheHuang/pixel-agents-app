//! 前端的靜態檔與 SPA 後備：`httpServer.ts` 的 `@fastify/static`（root＝`<dist_root>/webview`）＋
//! `setNotFoundHandler(() => reply.sendFile('index.html'))`。
//!
//! 為什麼自己寫、不用 tower-http 的 ServeDir：conformance（`golden/http.json`）比對的標頭跟 ServeDir 不一樣
//! （`Cache-Control: public, max-age=0`、弱 ETag `W/"<大小16進位>-<mtime毫秒16進位>"`、`.js` 是
//! `application/javascript; charset=utf-8`、`.ico` 是 `image/vnd.microsoft.icon`），路徑穿越的回應碼也不同（403 JSON）。
//!
//! 路徑規則（跟 `@fastify/static` 10＋`@fastify/send` 相同的外部行為）：
//! 1. 先做 JS 的 `decodeURI`：`%2F`、`%3A` 這類保留字元**不解開**，解不開（壞的 %XX、不是 UTF-8）就當找不到 → 首頁。
//! 2. 解開後任何一段（以 `/` 或 `\` 分段）是 `..` → 403。含 NUL → 400。
//! 3. 其他的只當成根目錄底下的檔名找；找不到 → 首頁（200，SPA 後備）。
//!
//! 比 Node 多擋的（Node 會讀、這裡當找不到）：含 `:` 的段（Windows 的磁碟代號與 `檔名::$DATA` 替代資料流）。
//! 沒搬的：Range／If-Match／If-Unmodified-Since（前端不用；Node 會回 206／412，這裡一律整個檔案 200）。

use std::future::Future;
use std::path::{Component, Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::Request;
use axum::http::request::Parts;
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::response::{IntoResponse, Response};

use super::reply;

/// 前端的 index（SPA 後備也回它）。
const INDEX_FILE: &str = "index.html";
/// `@fastify/send` 預設 maxAge 0。
const CACHE_CONTROL: &str = "public, max-age=0";
/// `mime.default_type`。
const DEFAULT_CONTENT_TYPE: &str = "application/octet-stream";
/// JS `decodeURI` 不解開的字元（URI 保留字元與 `#`）。
const DECODE_URI_RESERVED: &[u8] = b";/?:@&=+$,#";

/// 靜態檔的根目錄（`<dist_root>/webview`）。複製很便宜，每個路由各拿一份。
#[derive(Debug, Clone)]
pub struct StaticSite {
    root: Arc<PathBuf>,
}

impl StaticSite {
    pub fn new(root: PathBuf) -> Self {
        Self { root: Arc::new(root) }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }
}

// ── 路徑判斷（純計算）──

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StaticTarget {
    /// 根目錄底下的相對位置（每一段都是單純的檔名）。`directory`：路徑以 `/` 結尾或是根目錄，只找裡面的 index.html。
    Lookup { segments: Vec<String>, directory: bool },
    /// 有 `..` 段：403。
    Forbidden,
    /// 含 NUL：400。
    BadRequest,
    /// 不可能是根目錄底下的檔案：回首頁。
    NotFound,
}

/// JS 的 `decodeURI`：解開 %XX（連續的位元組要組成合法 UTF-8），保留字元維持原本的跳脫寫法；格式錯回 None。
pub fn decode_uri(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut decoded: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != b'%' {
            decoded.push(bytes[index]);
            index += 1;
            continue;
        }
        let lead = escaped_byte(bytes, index)?;
        let width = utf8_width(lead)?;
        if width == 1 {
            if DECODE_URI_RESERVED.contains(&lead) {
                decoded.extend_from_slice(&bytes[index..index + 3]);
            } else {
                decoded.push(lead);
            }
            index += 3;
            continue;
        }
        let sequence: Vec<u8> = (0..width).map(|k| escaped_byte(bytes, index + 3 * k)).collect::<Option<_>>()?;
        // 過長編碼、代理字元、錯的延續位元組都由 from_utf8 擋下（JS 同樣丟 URIError）。
        std::str::from_utf8(&sequence).ok()?;
        decoded.extend_from_slice(&sequence);
        index += 3 * width;
    }
    String::from_utf8(decoded).ok()
}

/// `bytes[at..]` 是 `%XX` 時回那個位元組。
fn escaped_byte(bytes: &[u8], at: usize) -> Option<u8> {
    let hex = bytes.get(at..at + 3).filter(|chunk| chunk[0] == b'%')?;
    let text = std::str::from_utf8(&hex[1..]).ok()?;
    u8::from_str_radix(text, 16).ok()
}

/// UTF-8 開頭位元組代表的長度；延續位元組或非法開頭回 None。
fn utf8_width(lead: u8) -> Option<usize> {
    match lead {
        0x00..=0x7F => Some(1),
        0xC2..=0xDF => Some(2),
        0xE0..=0xEF => Some(3),
        0xF0..=0xF4 => Some(4),
        _ => None,
    }
}

fn is_separator(c: char) -> bool {
    c == '/' || c == '\\'
}

/// 單純的檔名：不是 `.`／`..`、不含 `:`（Windows 磁碟代號與替代資料流），`Path` 也只看得到一個普通元件。
fn is_plain_name(segment: &str) -> bool {
    if segment.contains(':') {
        return false;
    }
    let mut components = Path::new(segment).components();
    matches!((components.next(), components.next()), (Some(Component::Normal(_)), None))
}

/// 請求路徑（不含查詢字串）→ 要找什麼。
pub fn classify(raw_path: &str) -> StaticTarget {
    let Some(decoded) = decode_uri(raw_path) else { return StaticTarget::NotFound };
    if decoded.split(is_separator).any(|segment| segment == "..") {
        return StaticTarget::Forbidden;
    }
    if decoded.contains('\0') {
        return StaticTarget::BadRequest;
    }
    let segments: Vec<String> =
        decoded.split(is_separator).filter(|segment| !segment.is_empty() && *segment != ".").map(str::to_owned).collect();
    if !segments.iter().all(|segment| is_plain_name(segment)) {
        return StaticTarget::NotFound;
    }
    let directory = segments.is_empty() || decoded.ends_with(is_separator);
    StaticTarget::Lookup { segments, directory }
}

// ── 標頭（純計算）──

/// `mime.getType`＋`@fastify/send` 的「文字類加 charset=utf-8」，只列 dist 裡會出現的副檔名。
pub fn content_type_for(path: &Path) -> &'static str {
    let extension = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
    match extension.as_str() {
        "html" | "htm" => "text/html; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json; charset=utf-8",
        "txt" => "text/plain; charset=utf-8",
        "webmanifest" => "application/manifest+json",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "ico" => "image/vnd.microsoft.icon",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "woff" => "font/woff",
        "woff2" => "font/woff2",
        "wasm" => "application/wasm",
        _ => DEFAULT_CONTENT_TYPE,
    }
}

/// `@fastify/send` 的弱 ETag。
pub fn weak_etag(size: u64, modified_ms: u64) -> String {
    format!("W/\"{size:x}-{modified_ms:x}\"")
}

#[derive(Debug, Clone, Copy)]
pub struct Freshness<'a> {
    pub if_none_match: Option<&'a str>,
    pub if_modified_since: Option<&'a str>,
    pub cache_control: Option<&'a str>,
    pub etag: &'a str,
    pub last_modified: SystemTime,
}

/// `@fastify/send` 的 `isNotModifiedFailure`：可以回 304 嗎。
pub fn is_not_modified(check: Freshness<'_>) -> bool {
    // 使用者按重新整理（no-cache）一律給新的。
    if check.cache_control.is_some_and(|value| value.contains("no-cache")) {
        return false;
    }
    if let Some(if_none_match) = check.if_none_match {
        // 有 If-None-Match 就不看 If-Modified-Since（RFC 9110 13.1.3）。
        return if_none_match == "*"
            || if_none_match
                .split(',')
                .map(str::trim)
                .any(|tag| tag == check.etag || format!("W/{tag}") == check.etag);
    }
    let Some(since) = check.if_modified_since.and_then(|value| httpdate::parse_http_date(value).ok()) else {
        return false;
    };
    // HTTP 日期只到秒：檔案時間也截到秒再比。
    truncate_to_seconds(check.last_modified) <= since
}

fn truncate_to_seconds(time: SystemTime) -> SystemTime {
    let seconds = time.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    UNIX_EPOCH + std::time::Duration::from_secs(seconds)
}

fn millis_since_epoch(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX)).unwrap_or(0)
}

// ── 讀檔與回應（動作）──

/// 找得到的檔案。
struct Located {
    path: PathBuf,
    size: u64,
    modified: SystemTime,
}

/// 只回一般檔案：資料夾找裡面的 index.html；Windows 的 `NUL`、`CON` 這類裝置名稱不是一般檔案，自然被排除。
async fn locate(site: &StaticSite, target: &StaticTarget) -> Option<Located> {
    let StaticTarget::Lookup { segments, directory } = target else { return None };
    let path = segments.iter().fold(site.root().to_path_buf(), |path, segment| path.join(segment));
    let metadata = tokio::fs::metadata(&path).await.ok()?;
    if metadata.is_file() && !directory {
        return Some(Located { size: metadata.len(), modified: metadata.modified().ok()?, path });
    }
    if !metadata.is_dir() {
        return None;
    }
    // 沒有結尾斜線的資料夾：Node 版也是「有 index.html 就當作有斜線」。
    let index = path.join(INDEX_FILE);
    let index_metadata = tokio::fs::metadata(&index).await.ok().filter(std::fs::Metadata::is_file)?;
    Some(Located { size: index_metadata.len(), modified: index_metadata.modified().ok()?, path: index })
}

fn header_str<'a>(headers: &'a HeaderMap, name: header::HeaderName) -> Option<&'a str> {
    headers.get(name).and_then(|value| value.to_str().ok())
}

async fn send_file(file: Located, request_headers: &HeaderMap) -> Response {
    let etag = weak_etag(file.size, millis_since_epoch(file.modified));
    let last_modified = httpdate::fmt_http_date(file.modified);
    let fresh = is_not_modified(Freshness {
        if_none_match: header_str(request_headers, header::IF_NONE_MATCH),
        if_modified_since: header_str(request_headers, header::IF_MODIFIED_SINCE),
        cache_control: header_str(request_headers, header::CACHE_CONTROL),
        etag: &etag,
        last_modified: file.modified,
    });
    let validators = [
        (header::CACHE_CONTROL, HeaderValue::from_static(CACHE_CONTROL)),
        (header::LAST_MODIFIED, header_value(last_modified)),
        (header::ETAG, header_value(etag)),
    ];
    if fresh {
        return (StatusCode::NOT_MODIFIED, validators).into_response();
    }
    match tokio::fs::read(&file.path).await {
        Ok(contents) => (
            StatusCode::OK,
            validators,
            [(header::CONTENT_TYPE, HeaderValue::from_static(content_type_for(&file.path)))],
            Body::from(contents),
        )
            .into_response(),
        Err(error) => {
            eprintln!("[Pixel Agents] 讀不到靜態檔 {}：{error}", file.path.display());
            reply::error(StatusCode::INTERNAL_SERVER_ERROR)
        }
    }
}

fn header_value(text: String) -> HeaderValue {
    // ETag 與 HTTP 日期都是我們自己組的 ASCII，不可能含不合法的標頭字元。
    HeaderValue::try_from(text).expect("ETag／日期是 ASCII")
}

/// SPA 後備：回 index.html（跟 Fastify 的 notFound handler 一樣，不分方法）。
async fn send_index(site: &StaticSite, request_headers: &HeaderMap) -> Response {
    let target = StaticTarget::Lookup { segments: vec![INDEX_FILE.to_owned()], directory: false };
    match locate(site, &target).await {
        Some(file) => send_file(file, request_headers).await,
        None => {
            eprintln!("[Pixel Agents] 前端的 {} 不存在（{}）", INDEX_FILE, site.root().display());
            reply::error(StatusCode::NOT_FOUND)
        }
    }
}

/// 一般的 HTTP 請求（GET／HEAD 找檔案，其他方法直接回首頁）。HEAD 的內容由 hyper 省略。
pub async fn serve(site: &StaticSite, request: &Parts) -> Response {
    if request.method != Method::GET && request.method != Method::HEAD {
        return send_index(site, &request.headers).await;
    }
    let target = classify(request.uri.path());
    match &target {
        StaticTarget::Forbidden => reply::error(StatusCode::FORBIDDEN),
        StaticTarget::BadRequest => reply::error(StatusCode::BAD_REQUEST),
        StaticTarget::NotFound | StaticTarget::Lookup { .. } => match locate(site, &target).await {
            Some(file) => send_file(file, &request.headers).await,
            None => send_index(site, &request.headers).await,
        },
    }
}

/// 後備處理的 future（axum 的處理函式要具名的回傳型別才能放進閉包）。
pub type FallbackFuture = Pin<Box<dyn Future<Output = Response> + Send>>;

/// 給路由用的後備處理函式：全域的 `fallback`，以及 `/api/*`、`/ws` 不接受的方法（Fastify 一樣交給 notFound handler）。
pub fn handler(
    site: StaticSite,
) -> impl Fn(Result<WebSocketUpgrade, WebSocketUpgradeRejection>, Request) -> FallbackFuture + Clone + Send + Sync + 'static {
    move |upgrade, request| {
        let site = site.clone();
        Box::pin(async move { fallback(site, upgrade, request).await })
    }
}

/// 整個 server 的後備處理：靜態檔；WebSocket 升級請求則照 `@fastify/websocket` 先升級再不帶代碼關閉
/// （客戶端看到 1005），因為那條路徑沒有 WebSocket 處理。
pub async fn fallback(site: StaticSite, upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>, request: Request) -> Response {
    match upgrade {
        Ok(upgrade) => upgrade.on_upgrade(close_without_status),
        Err(_) => {
            // body 用不到（也不是 Sync，不能跨 await 借用），只留標頭與路徑。
            let (parts, _body) = request.into_parts();
            serve(&site, &parts).await
        }
    }
}

async fn close_without_status(mut socket: WebSocket) {
    // 盡力而為：對方可能已經斷了，這條連線本來就要丟掉，送不出關閉訊框也沒有別的事可做（不是要回報的錯誤）。
    let _ = socket.send(Message::Close(None)).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lookup(segments: &[&str], directory: bool) -> StaticTarget {
        StaticTarget::Lookup { segments: segments.iter().map(|s| s.to_string()).collect(), directory }
    }

    #[test]
    fn decode_uri_keeps_reserved_escapes_like_javascript() {
        assert_eq!(decode_uri("/a%20b").as_deref(), Some("/a b"));
        assert_eq!(decode_uri("/..%2f..%2fx").as_deref(), Some("/..%2f..%2fx"));
        assert_eq!(decode_uri("/%2e%2e/x").as_deref(), Some("/../x"));
        assert_eq!(decode_uri("/%5c").as_deref(), Some("/\\"));
        assert_eq!(decode_uri("/%252e").as_deref(), Some("/%2e"));
        assert_eq!(decode_uri("/%E4%B8%AD").as_deref(), Some("/中"));
        assert_eq!(decode_uri("/%3A%3a").as_deref(), Some("/%3A%3a"));
    }

    #[test]
    fn decode_uri_rejects_malformed_sequences() {
        assert_eq!(decode_uri("/%zz"), None);
        assert_eq!(decode_uri("/%"), None);
        assert_eq!(decode_uri("/%E4%B8"), None);
        assert_eq!(decode_uri("/%C0%AF"), None);
        assert_eq!(decode_uri("/%80"), None);
    }

    /// `golden/http.json` 的八種路徑穿越。
    #[test]
    fn traversal_attempts_match_node() {
        assert_eq!(classify("/../secret.txt"), StaticTarget::Forbidden);
        assert_eq!(classify("/../../secret.txt"), StaticTarget::Forbidden);
        assert_eq!(classify("/..%2f..%2fsecret.txt"), lookup(&["..%2f..%2fsecret.txt"], false));
        assert_eq!(classify("/%2e%2e/%2e%2e/secret.txt"), StaticTarget::Forbidden);
        assert_eq!(classify("/assets/..%5c..%5c..%5csecret.txt"), StaticTarget::Forbidden);
        assert_eq!(classify("/..\\..\\secret.txt"), StaticTarget::Forbidden);
        assert_eq!(
            classify("/%2e%2e%2f%2e%2e%2f%2e%2e%2f%2e%2e%2f%2e%2e%2f%2e%2e%2fWindows/win.ini"),
            lookup(&["..%2f..%2f..%2f..%2f..%2f..%2fWindows", "win.ini"], false)
        );
        assert_eq!(classify("/assets/%252e%252e/%252e%252e/secret.txt"), lookup(&["assets", "%2e%2e", "%2e%2e", "secret.txt"], false));
    }

    #[test]
    fn ordinary_paths() {
        assert_eq!(classify("/"), lookup(&[], true));
        assert_eq!(classify("/index.html"), lookup(&["index.html"], false));
        assert_eq!(classify("/assets/"), lookup(&["assets"], true));
        assert_eq!(classify("/./assets//x.png"), lookup(&["assets", "x.png"], false));
        assert_eq!(classify("/%00"), StaticTarget::BadRequest);
        assert_eq!(classify("/%zz"), StaticTarget::NotFound);
    }

    #[test]
    fn drive_letters_and_streams_are_never_files() {
        assert_eq!(classify("/C:/Windows/win.ini"), StaticTarget::NotFound);
        assert_eq!(classify("/index.html::$DATA"), StaticTarget::NotFound);
        assert_eq!(classify("/C%3A/Windows/win.ini"), lookup(&["C%3A", "Windows", "win.ini"], false));
    }

    #[test]
    fn content_types_match_the_node_server() {
        assert_eq!(content_type_for(Path::new("index.html")), "text/html; charset=utf-8");
        assert_eq!(content_type_for(Path::new("a/index-x.js")), "application/javascript; charset=utf-8");
        assert_eq!(content_type_for(Path::new("x.CSS")), "text/css; charset=utf-8");
        assert_eq!(content_type_for(Path::new("default-layout-1.json")), "application/json; charset=utf-8");
        assert_eq!(content_type_for(Path::new("favicon.ico")), "image/vnd.microsoft.icon");
        assert_eq!(content_type_for(Path::new("noext")), DEFAULT_CONTENT_TYPE);
    }

    #[test]
    fn etag_is_hex_size_and_millis() {
        assert_eq!(weak_etag(255, 4096), "W/\"ff-1000\"");
    }

    #[test]
    fn not_modified_rules() {
        let modified = UNIX_EPOCH + std::time::Duration::from_millis(1_700_000_000_500);
        let base = Freshness { if_none_match: None, if_modified_since: None, cache_control: None, etag: "W/\"a-b\"", last_modified: modified };
        assert!(!is_not_modified(base));
        assert!(is_not_modified(Freshness { if_none_match: Some("W/\"a-b\""), ..base }));
        assert!(is_not_modified(Freshness { if_none_match: Some("\"x\", W/\"a-b\""), ..base }));
        assert!(is_not_modified(Freshness { if_none_match: Some("\"a-b\""), ..base }));
        assert!(is_not_modified(Freshness { if_none_match: Some("*"), ..base }));
        assert!(!is_not_modified(Freshness { if_none_match: Some("\"other\""), ..base }));
        assert!(!is_not_modified(Freshness { if_none_match: Some("*"), cache_control: Some("no-cache"), ..base }));
        let same_second = httpdate::fmt_http_date(modified);
        assert!(is_not_modified(Freshness { if_modified_since: Some(&same_second), ..base }));
        let earlier = httpdate::fmt_http_date(modified - std::time::Duration::from_secs(10));
        assert!(!is_not_modified(Freshness { if_modified_since: Some(&earlier), ..base }));
        assert!(!is_not_modified(Freshness { if_modified_since: Some("not a date"), ..base }));
    }
}
