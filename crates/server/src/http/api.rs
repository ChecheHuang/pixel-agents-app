//! HTTP 路由：`httpServer.ts` 的非 WebSocket 部分。
//!
//! - `GET /api/health`：`{ status: "ok", uptime: <秒>, pid }`（照 TS）。
//! - `POST /api/hooks/{provider_id}`：hook 程式送來的事件。有 `hook_event_name` 與 `session_id`
//!   （`core::schemas::hook_event_identity`）才交給 [`ApiSink::hook_event`]；立刻回 `ok`（hook 程式不等處理結果）。
//! - `POST /api/usage/{provider_id}`：狀態列橋接送來的方案用量與 context，交給 [`ApiSink::usage_report`]。
//! - 這三個路徑的其他方法、以及所有沒有路由的請求：靜態檔／SPA 後備（[`super::static_files`]）。
//!   例如 `GET /api/hooks/claude` 回首頁 200（Fastify 的 notFound handler 不分方法）。
//!
//! 兩個 POST 的檢查順序照 Fastify 的請求生命週期（[`check_post`]），所以錯誤碼跟 Node 版一樣：
//! 解析 body（超過 `MAX_HOOK_BODY_SIZE` → 413、壞 JSON／空的 JSON → 400、不支援的型別 → 415）→
//! provider id 格式 `^[a-z0-9-]+$`（→ 400）→ Bearer token（→ 401 `unauthorized`）。
//!
//! 實際要做的事（交給 World）抽成 [`ApiSink`]：正式的 server 用 [`WorldApiSink`]，測試與 `http_only_server`
//! 範例可以換成不需要其他區塊的版本。
//!
//! 不搬：`--allowed-host`、非 loopback 綁定相關的檢查（工坊只綁 127.0.0.1）。

use std::sync::Arc;
use std::time::Instant;

use axum::body::Bytes;
use axum::extract::rejection::BytesRejection;
use axum::extract::{DefaultBodyLimit, Path};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::{get, post};
use axum::Router;
use serde_json::{json, Value};

use super::reply;
use super::static_files::{self, StaticSite};
use crate::core::constants::{HEALTH_API_PATH, HOOK_API_PREFIX, MAX_HOOK_BODY_SIZE, USAGE_API_PREFIX};
use crate::core::provider::HookProvider;
use crate::core::schemas::{hook_event_identity, HookEvent};
use crate::core::world::{RuntimeHandle, WorldStopped};
use crate::hooks::IncomingHookEvent;

/// 兩個 POST 端點要做的事。實作要很快（只排工作、不等結果）：hook 程式每個事件都 POST 一次。
pub trait ApiSink: Send + Sync + 'static {
    fn hook_event(&self, incoming: IncomingHookEvent) -> Result<(), WorldStopped>;
    fn usage_report(&self, report: UsageReportPost) -> Result<(), WorldStopped>;
}

/// `POST /api/usage/{provider_id}` 的內容（body 不是 JSON 時：文字是字串，沒有 body 是 null，跟 Fastify 給 TS 的一樣）。
#[derive(Debug, Clone, PartialEq)]
pub struct UsageReportPost {
    pub provider_id: String,
    pub body: Value,
}

/// 路由需要的東西。
#[derive(Clone)]
pub struct ApiDeps {
    pub token: Arc<str>,
    pub sink: Arc<dyn ApiSink>,
    pub site: StaticSite,
    /// `uptime` 的起點（TS 是模組載入的時間，等同 server 啟動）。
    pub started: Instant,
}

// ── POST 的檢查（純計算）──

#[derive(Debug, Clone, Copy)]
pub struct PostRequest<'a> {
    pub provider_id: &'a str,
    pub authorization: Option<&'a str>,
    pub content_type: Option<&'a str>,
    pub body: &'a [u8],
    pub token: &'a str,
}

/// Fastify 解析後的 body。
#[derive(Debug, Clone, PartialEq)]
pub enum PostBody {
    Json(Value),
    Text(String),
    /// 沒有 body 也沒有 Content-Type。
    Absent,
}

impl PostBody {
    /// 交給 TS 處理函式的值（`request.body`）。
    pub fn into_value(self) -> Value {
        match self {
            Self::Json(value) => value,
            Self::Text(text) => Value::String(text),
            Self::Absent => Value::Null,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PostRejection {
    /// 有 body 但沒有／不支援的 Content-Type（Fastify 只解析 JSON 與純文字）。
    UnsupportedMediaType,
    /// 壞 JSON 或 `application/json` 卻沒有內容。
    BadJson,
    /// provider id 不符合 `^[a-z0-9-]+$`。
    BadProviderId,
    Unauthorized,
}

impl PostRejection {
    pub fn into_response(self) -> Response {
        match self {
            Self::UnsupportedMediaType => reply::error(StatusCode::UNSUPPORTED_MEDIA_TYPE),
            Self::BadJson | Self::BadProviderId => reply::error(StatusCode::BAD_REQUEST),
            Self::Unauthorized => reply::text(StatusCode::UNAUTHORIZED, reply::UNAUTHORIZED_BODY),
        }
    }
}

/// `providerId: { type: 'string', pattern: '^[a-z0-9-]+$' }`。
pub fn is_valid_provider_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Content-Type 的本體（去掉參數、轉小寫）。
fn media_type(content_type: &str) -> String {
    content_type.split(';').next().unwrap_or_default().trim().to_ascii_lowercase()
}

fn parse_body(content_type: Option<&str>, body: &[u8]) -> Result<PostBody, PostRejection> {
    let Some(content_type) = content_type else {
        return if body.is_empty() { Ok(PostBody::Absent) } else { Err(PostRejection::UnsupportedMediaType) };
    };
    match media_type(content_type).as_str() {
        "application/json" => serde_json::from_slice(body).map(PostBody::Json).map_err(|_| PostRejection::BadJson),
        "text/plain" => Ok(PostBody::Text(String::from_utf8_lossy(body).into_owned())),
        _ => Err(PostRejection::UnsupportedMediaType),
    }
}

/// Fastify 的順序：解析 body → 驗證路徑參數 → preHandler 的 Bearer 檢查。
pub fn check_post(request: PostRequest<'_>) -> Result<PostBody, PostRejection> {
    let body = parse_body(request.content_type, request.body)?;
    if !is_valid_provider_id(request.provider_id) {
        return Err(PostRejection::BadProviderId);
    }
    if !crate::core::auth::bearer_token_valid(request.authorization, request.token) {
        return Err(PostRejection::Unauthorized);
    }
    Ok(body)
}

/// 要轉交的 hook 事件（TS：`if (event.session_id && event.hook_event_name)`）；不是物件或缺欄位回 None。
pub fn forwardable_hook_event(body: PostBody) -> Option<HookEvent> {
    let PostBody::Json(Value::Object(event)) = body else { return None };
    hook_event_identity(&event).is_some().then_some(event)
}

// ── 路由 ──

/// 路由（不含 `/ws`、`/terminal/*` 與整體的後備；[`super::build_router`] 合併）。state 不限型別：處理函式用的東西都在 `deps` 裡。
pub fn routes<S: Clone + Send + Sync + 'static>(deps: ApiDeps) -> Router<S> {
    let deps = Arc::new(deps);
    let health = {
        let deps = Arc::clone(&deps);
        move || {
            let deps = Arc::clone(&deps);
            async move { health_response(deps.started) }
        }
    };
    let hook = {
        let deps = Arc::clone(&deps);
        move |Path(provider_id): Path<String>, headers: HeaderMap, body: Result<Bytes, BytesRejection>| {
            let deps = Arc::clone(&deps);
            async move { post_hook(&deps, PostParts { provider_id, headers, body }) }
        }
    };
    let usage = {
        let deps = Arc::clone(&deps);
        move |Path(provider_id): Path<String>, headers: HeaderMap, body: Result<Bytes, BytesRejection>| {
            let deps = Arc::clone(&deps);
            async move { post_usage(&deps, PostParts { provider_id, headers, body }) }
        }
    };
    let site = deps.site.clone();
    Router::new()
        .route(HEALTH_API_PATH, get(health).fallback(static_files::handler(site.clone())))
        .route(
            &format!("{HOOK_API_PREFIX}/{{provider_id}}"),
            post(hook).layer(DefaultBodyLimit::max(MAX_HOOK_BODY_SIZE)).fallback(static_files::handler(site.clone())),
        )
        .route(
            &format!("{USAGE_API_PREFIX}/{{provider_id}}"),
            post(usage).layer(DefaultBodyLimit::max(MAX_HOOK_BODY_SIZE)).fallback(static_files::handler(site)),
        )
}

fn health_response(started: Instant) -> Response {
    let body = json!({ "status": "ok", "uptime": started.elapsed().as_secs(), "pid": std::process::id() });
    reply::json_body(StatusCode::OK, body.to_string())
}

struct PostParts {
    provider_id: String,
    headers: HeaderMap,
    body: Result<Bytes, BytesRejection>,
}

/// 共同的前半段：body 上限、解析、provider id、token。
fn accept_post(deps: &ApiDeps, parts: &PostParts) -> Result<PostBody, Response> {
    // 超過上限（axum 依 Content-Length 或讀到一半判斷）→ 413；其他讀取失敗照 axum 的狀態碼。
    let body = parts.body.as_ref().map_err(|rejection| reply::error(rejection.status()))?;
    check_post(PostRequest {
        provider_id: &parts.provider_id,
        authorization: header_text(&parts.headers, header::AUTHORIZATION),
        content_type: header_text(&parts.headers, header::CONTENT_TYPE),
        body,
        token: &deps.token,
    })
    .map_err(PostRejection::into_response)
}

fn header_text(headers: &HeaderMap, name: header::HeaderName) -> Option<&str> {
    headers.get(name).and_then(|value| value.to_str().ok())
}

/// World 已經停了（server 正在關閉）：Node 版這時已經不收連線，回 503 讓 hook 程式當作送不到。
fn sink_result(result: Result<(), WorldStopped>) -> Response {
    match result {
        Ok(()) => reply::text(StatusCode::OK, reply::OK_BODY),
        Err(WorldStopped) => reply::error(StatusCode::SERVICE_UNAVAILABLE),
    }
}

fn post_hook(deps: &ApiDeps, parts: PostParts) -> Response {
    let body = match accept_post(deps, &parts) {
        Ok(body) => body,
        Err(response) => return response,
    };
    let Some(event) = forwardable_hook_event(body) else { return reply::text(StatusCode::OK, reply::OK_BODY) };
    sink_result(deps.sink.hook_event(IncomingHookEvent { provider_id: parts.provider_id, event }))
}

fn post_usage(deps: &ApiDeps, parts: PostParts) -> Response {
    let body = match accept_post(deps, &parts) {
        Ok(body) => body,
        Err(response) => return response,
    };
    sink_result(deps.sink.usage_report(UsageReportPost { provider_id: parts.provider_id, body: body.into_value() }))
}

// ── 正式的 sink：交給 World ──

/// 把事件排進 World（不等結果）。
pub struct WorldApiSink {
    pub runtime: RuntimeHandle,
    /// 這個 server 的提供者。TS 用 `hookProviderById(id)` 找；工坊只有一個提供者，直接比對 id，
    /// 用的是啟動時以正確家目錄建立的那一個（不另外建）。
    pub provider: Arc<dyn HookProvider>,
}

impl ApiSink for WorldApiSink {
    fn hook_event(&self, incoming: IncomingHookEvent) -> Result<(), WorldStopped> {
        self.runtime.exec(move |world| crate::hooks::handle_hook_event(world, incoming))
    }

    fn usage_report(&self, report: UsageReportPost) -> Result<(), WorldStopped> {
        // 未知的提供者：TS 什麼都不做，照樣回 ok。
        if self.provider.id() != report.provider_id {
            return Ok(());
        }
        let provider = Arc::clone(&self.provider);
        // context 的解析是純計算，在這裡做完；記錄與套用在 World 上依序做（跟 TS 先用量、後 context 同順序）。
        let context = provider.usage_report_parser().and_then(|parser| parser.normalize_context(&report.body));
        self.runtime.exec(move |world| {
            let paths = Arc::clone(&world.paths);
            let now = world.scheduler.now_ms();
            let changed = crate::persistence::usage_limits::record_usage_report(
                world,
                crate::persistence::usage_limits::UsageReport {
                    paths: &paths,
                    provider: provider.as_ref(),
                    raw: &report.body,
                    now,
                },
            );
            if let Some(message) = changed {
                world.store.broadcast(message);
            }
            if let Some(context) = context {
                crate::transcript::context_usage::apply_reported_context(world, &context);
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "secret-token-1234";

    fn request<'a>(provider_id: &'a str, authorization: Option<&'a str>, content_type: Option<&'a str>, body: &'a [u8]) -> PostRequest<'a> {
        PostRequest { provider_id, authorization, content_type, body, token: TOKEN }
    }

    const BEARER: &str = "Bearer secret-token-1234";
    const JSON: Option<&str> = Some("application/json");
    const EVENT: &[u8] = br#"{"session_id":"s","hook_event_name":"Stop"}"#;

    #[test]
    fn valid_posts_pass_with_their_body() {
        let body = check_post(request("claude", Some(BEARER), JSON, EVENT)).expect("要通過");
        assert!(matches!(body, PostBody::Json(Value::Object(_))));
        assert_eq!(check_post(request("codex", Some(BEARER), Some("application/json; charset=utf-8"), b"{}")), Ok(PostBody::Json(json!({}))));
        assert_eq!(check_post(request("claude", Some(BEARER), Some("text/plain"), b"hi")), Ok(PostBody::Text("hi".into())));
        assert_eq!(check_post(request("claude", Some(BEARER), None, b"")), Ok(PostBody::Absent));
    }

    /// `golden/http.json` 的 hooks／usage 部分。
    #[test]
    fn rejections_match_node_status_codes() {
        assert_eq!(check_post(request("claude", None, JSON, EVENT)), Err(PostRejection::Unauthorized));
        assert_eq!(check_post(request("claude", Some("Bearer wrong-token"), JSON, EVENT)), Err(PostRejection::Unauthorized));
        assert_eq!(check_post(request("Bad_Id", Some(BEARER), JSON, EVENT)), Err(PostRejection::BadProviderId));
        assert_eq!(check_post(request("claude", Some(BEARER), JSON, b"{not json")), Err(PostRejection::BadJson));
        assert_eq!(check_post(request("claude", Some(BEARER), JSON, b"")), Err(PostRejection::BadJson));
        assert_eq!(check_post(request("claude", Some(BEARER), None, b"{}")), Err(PostRejection::UnsupportedMediaType));
        assert_eq!(check_post(request("claude", Some(BEARER), Some("application/xml"), b"<a/>")), Err(PostRejection::UnsupportedMediaType));
    }

    #[test]
    fn body_and_path_errors_come_before_auth() {
        assert_eq!(check_post(request("Bad_Id", None, JSON, EVENT)), Err(PostRejection::BadProviderId));
        assert_eq!(check_post(request("claude", None, JSON, b"{not json")), Err(PostRejection::BadJson));
    }

    #[test]
    fn provider_ids() {
        assert!(is_valid_provider_id("claude"));
        assert!(is_valid_provider_id("my-cli-2"));
        assert!(!is_valid_provider_id("Bad_Id"));
        assert!(!is_valid_provider_id(""));
        assert!(!is_valid_provider_id("a b"));
    }

    #[test]
    fn only_complete_hook_events_are_forwarded() {
        assert!(forwardable_hook_event(PostBody::Json(json!({ "session_id": "s", "hook_event_name": "Stop" }))).is_some());
        assert!(forwardable_hook_event(PostBody::Json(json!({ "hook_event_name": "Stop" }))).is_none());
        assert!(forwardable_hook_event(PostBody::Json(json!(null))).is_none());
        assert!(forwardable_hook_event(PostBody::Text("x".into())).is_none());
        assert!(forwardable_hook_event(PostBody::Absent).is_none());
    }

    #[test]
    fn usage_bodies_become_the_value_ts_saw() {
        assert_eq!(PostBody::Text("x".into()).into_value(), json!("x"));
        assert_eq!(PostBody::Absent.into_value(), Value::Null);
    }
}
