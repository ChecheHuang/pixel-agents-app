//! `/ws`：`httpServer.ts` 的 WebSocket 部分（`registerWebSocketRoute`）。
//!
//! 1. 握手（[`admission`]，純計算）：Origin 跟 Host 不同源 → **先升級再**以 4003 `forbidden origin` 關閉（前端依關閉碼
//!    顯示原因；Node 也是升級後才關）。其他一律接受：token 對且 Host 是 loopback → 有權限；否則唯讀。
//!    token 對但 Host 不是 loopback（DNS rebinding 的樣子）記一行警告。
//! 2. 訂閱主 store 的廣播（[`WsBackend::connect`]，在 World 上 `Broadcaster::subscribe`，帶 `Access`：唯讀連線收不到
//!    帳號用量，由 core 的 `Broadcaster` 過濾）。
//! 3. 送出：一個 task 從連線的 channel 取已序列化的 `Arc<str>`，不複製內容直接包成 text frame（[`text_frame`]）。
//! 4. 收到：依序（一則處理完才讀下一則）交給 [`WsBackend::handle_message`]；壞 JSON、不是物件、沒有字串 `type` 的忽略，
//!    不斷線（TS 的 try/catch）。
//! 5. 任一方向結束 → 取消訂閱、關閉。server 關閉時不帶代碼關閉（TS 的 `client.close()`，客戶端看到 1005）。
//!
//! ## 慢的或死掉的連線
//!
//! 廣播在 World 執行緒上只是把 `Arc<str>` 放進每條連線的 unbounded channel（不會等），所以一條連線卡住不會拖慢
//! World 或其他連線；但它的佇列會一直長。兩道保險，觸發就斷線，前端會自動重連並重新拿到完整狀態：
//! - 佇列裡還沒送的訊息超過 [`MAX_PENDING_MESSAGES`] → 以 1013（Try Again Later）關閉。
//! - 一個 frame 寫了 [`SEND_STALL_TIMEOUT`] 還寫不進 socket（對方不讀、TCP 緩衝滿）→ 直接斷。
//!
//! TS 沒有應用層心跳（靠 TCP 與前端的重連），Rust 版也不加：多一個計時器就多一份閒置成本。每則訊息都不寫 log。

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use axum::body::Bytes;
use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket, WebSocketUpgrade};
use axum::extract::Request;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::Response;
use axum::routing::get;
use axum::Router;
use futures_util::stream::SplitSink;
use futures_util::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::sync::{mpsc, watch};

use super::reply;
use super::static_files::{self, StaticSite};
use crate::client::ClientConnection;
use crate::core::auth::{is_allowed_websocket_origin, standalone_handshake_verdict, Handshake, HandshakeVerdict};
use crate::core::constants::{WS_CLOSE_FORBIDDEN_ORIGIN, WS_PATH};
use crate::core::context::ServerContext;
use crate::core::store::{Access, ClientChannel};
use crate::core::world::WorldStopped;

/// 還沒送出的訊息上限。正常的量：連上時一批約數十則（素材、設定、每個 agent 幾則），之後每秒個位數到數十則；
/// 到這個數字代表對方已經好幾分鐘沒在讀，留著只是佔記憶體。
pub const MAX_PENDING_MESSAGES: usize = 2_048;
/// 一個 frame 寫不出去的上限。素材訊息可以到數 MB，手機經轉送連進來時可能要好幾十秒，所以抓寬一點。
pub const SEND_STALL_TIMEOUT: Duration = Duration::from_secs(60);
/// 落後太多被斷線時的關閉碼（RFC 6455 的 1013 Try Again Later）；前端任何關閉都會重連。
pub const WS_CLOSE_TOO_FAR_BEHIND: u16 = 1013;
const FORBIDDEN_ORIGIN_REASON: &str = "forbidden origin";
/// 被拒絕的連線等對方回 Close 的上限；不回的就直接斷。
const REFUSED_CLOSE_WAIT: Duration = Duration::from_secs(2);
const TOO_FAR_BEHIND_REASON: &str = "too far behind";

// ── 握手（純計算）──

#[derive(Debug, Clone, Copy)]
pub struct WsHandshake<'a> {
    /// 路徑＋查詢（含 `?token=`）。
    pub url: Option<&'a str>,
    pub host: Option<&'a str>,
    pub origin: Option<&'a str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WsClose {
    pub code: u16,
    pub reason: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Admission {
    Refuse(WsClose),
    Admit {
        access: Access,
        /// token 對但 Host 不是 loopback：照 TS 記一行警告（連線仍是唯讀）。
        untrusted_host: bool,
    },
}

pub fn admission(handshake: WsHandshake<'_>, token: &str) -> Admission {
    if !is_allowed_websocket_origin(handshake.origin, handshake.host) {
        return Admission::Refuse(WsClose { code: WS_CLOSE_FORBIDDEN_ORIGIN, reason: FORBIDDEN_ORIGIN_REASON });
    }
    match standalone_handshake_verdict(Handshake { url: handshake.url, host: handshake.host }, token) {
        HandshakeVerdict::Privileged => Admission::Admit { access: Access::Privileged, untrusted_host: false },
        HandshakeVerdict::BadToken => Admission::Admit { access: Access::ReadOnly, untrusted_host: false },
        HandshakeVerdict::UntrustedHost => Admission::Admit { access: Access::ReadOnly, untrusted_host: true },
    }
}

/// 收到的 frame → 要處理的訊息。TS 把 Buffer 也 `toString()` 再 `JSON.parse`，所以二進位 frame 一樣當文字解析。
pub fn parse_incoming(frame: &Message) -> Option<Value> {
    let value: Value = match frame {
        Message::Text(text) => serde_json::from_str(text.as_str()).ok()?,
        Message::Binary(bytes) => serde_json::from_str(&String::from_utf8_lossy(bytes)).ok()?,
        Message::Ping(_) | Message::Pong(_) | Message::Close(_) => return None,
    };
    value.get("type").is_some_and(Value::is_string).then_some(value)
}

// ── 送出 ──

/// 讓 `Bytes` 直接借用廣播的 `Arc<str>`：同一則廣播給 N 條連線不必複製 N 次內容。
struct SharedText(Arc<str>);

impl AsRef<[u8]> for SharedText {
    fn as_ref(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

pub fn text_frame(text: Arc<str>) -> Message {
    let bytes = Bytes::from_owner(SharedText(text));
    // 內容來自 `str`，一定是合法 UTF-8；try_from 只是重新掃一次（不配置記憶體）。
    Message::Text(Utf8Bytes::try_from(bytes).expect("Arc<str> 一定是合法 UTF-8"))
}

// ── 連線背後要做的事 ──

/// `/ws` 連線需要的三件事。正式的 server 用 [`WorldBackend`]；測試與範例可以換成不需要其他區塊的版本。
pub trait WsBackend: Send + Sync + 'static {
    /// 一條連線的身分（正式版是 `client::ClientConnection`）。
    type Connection: Send + Sync + 'static;

    /// 訂閱廣播。之後送給這條連線的訊息（廣播與直接回覆）都經過 `channel`。
    fn connect(&self, channel: ClientChannel, access: Access) -> impl Future<Output = Result<Self::Connection, WorldStopped>> + Send;

    /// 處理一則訊息（已確認是有 `type` 的 JSON 物件）。呼叫端等它做完才處理下一則。
    fn handle_message(&self, connection: &Self::Connection, message: Value) -> impl Future<Output = ()> + Send;

    /// 斷線：取消訂閱（不等）。
    fn disconnect(&self, connection: Self::Connection);
}

/// 正式版：訂閱 World 的主 store，訊息交給 client 區塊。
pub struct WorldBackend {
    pub context: Arc<ServerContext>,
}

impl WsBackend for WorldBackend {
    type Connection = ClientConnection;

    async fn connect(&self, channel: ClientChannel, access: Access) -> Result<ClientConnection, WorldStopped> {
        let subscribed = channel.clone();
        let subscriber = self.context.runtime.call(move |world| world.store.bus().subscribe(subscribed, access)).await?;
        Ok(ClientConnection { channel, access, subscriber })
    }

    async fn handle_message(&self, connection: &ClientConnection, message: Value) {
        crate::client::handle_client_message(&self.context, connection, message).await;
    }

    fn disconnect(&self, connection: ClientConnection) {
        let subscriber = connection.subscriber;
        // Err＝World 已經停了（server 關閉中），沒有訂閱要取消，不是錯誤；
        // 即使沒取消，下一次廣播送不出去時 Broadcaster 也會自動移除。
        let _ = self.context.runtime.exec(move |world| world.store.bus().unsubscribe(subscriber));
    }
}

/// `/ws` 路由需要的東西。
pub struct WsDeps<B> {
    pub token: Arc<str>,
    pub backend: Arc<B>,
    /// 變成 true＝server 正在關閉：關掉所有連線。
    pub shutdown: watch::Receiver<bool>,
    /// 非 WebSocket 的其他方法（例如 POST /ws）交給靜態檔處理，跟 Fastify 的 notFound handler 一樣。
    pub site: StaticSite,
}

impl<B> Clone for WsDeps<B> {
    fn clone(&self) -> Self {
        Self { token: Arc::clone(&self.token), backend: Arc::clone(&self.backend), shutdown: self.shutdown.clone(), site: self.site.clone() }
    }
}

pub fn routes<S: Clone + Send + Sync + 'static, B: WsBackend>(deps: WsDeps<B>) -> Router<S> {
    let site = deps.site.clone();
    let handler = move |upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>, request: Request| {
        let deps = deps.clone();
        async move { upgrade_ws(deps, upgrade, request) }
    };
    Router::new().route(WS_PATH, get(handler).fallback(static_files::handler(site)))
}

fn header_text(headers: &HeaderMap, name: header::HeaderName) -> Option<String> {
    headers.get(name).map(|value| String::from_utf8_lossy(value.as_bytes()).into_owned())
}

fn upgrade_ws<B: WsBackend>(deps: WsDeps<B>, upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>, request: Request) -> Response {
    // websocket 路由收到普通的 GET：`@fastify/websocket` 回 404、沒有內容。
    let Ok(upgrade) = upgrade else { return reply::empty(StatusCode::NOT_FOUND) };
    let host = header_text(request.headers(), header::HOST);
    let origin = header_text(request.headers(), header::ORIGIN);
    let url = request.uri().path_and_query().map(|p| p.as_str());
    let decision = admission(WsHandshake { url, host: host.as_deref(), origin: origin.as_deref() }, &deps.token);
    if let Admission::Admit { untrusted_host: true, .. } = decision {
        eprintln!("[Pixel Agents] 帶 token 的連線經由 Host \"{}\" 進來，不是本機位址，只給唯讀。", host.as_deref().unwrap_or(""));
    }
    upgrade.on_upgrade(move |socket| async move {
        match decision {
            Admission::Refuse(close) => refuse(socket, close).await,
            Admission::Admit { access, .. } => run_connection(socket, ConnectionSetup { access, deps }).await,
        }
    })
}

async fn refuse(socket: WebSocket, close: WsClose) {
    let frame = CloseFrame { code: close.code, reason: Utf8Bytes::from_static(close.reason) };
    close_and_wait(socket, Some(frame)).await;
}

/// 送出 Close 後等對方回 Close 再放手：對方連上就先送了訊息時，我們沒讀就關 socket 會變成 TCP reset，
/// 對方收不到關閉碼（前端靠 4003 顯示原因），只看到連線被重設。
pub(super) async fn close_and_wait(mut socket: WebSocket, frame: Option<CloseFrame>) {
    let _ = socket.send(Message::Close(frame)).await;
    let until_peer_closes = async {
        while let Some(Ok(frame)) = socket.recv().await {
            if matches!(frame, Message::Close(_)) {
                break;
            }
        }
    };
    let _ = tokio::time::timeout(REFUSED_CLOSE_WAIT, until_peer_closes).await;
}

struct ConnectionSetup<B> {
    access: Access,
    deps: WsDeps<B>,
}

async fn run_connection<B: WsBackend>(socket: WebSocket, setup: ConnectionSetup<B>) {
    let ConnectionSetup { access, deps } = setup;
    let (channel, outbound) = ClientChannel::new();
    let Ok(connection) = deps.backend.connect(channel, access).await else {
        // World 已經停了：server 正在關閉。
        close_quietly(socket, None).await;
        return;
    };
    let (sink, mut incoming) = socket.split();
    let mut writer = tokio::spawn(pump_outbound(Outbound { sink, queue: outbound, shutdown: deps.shutdown.clone() }));
    loop {
        // 只在「等下一則」的時候看送出端有沒有結束；處理中的訊息不中斷（client 區塊的處理不一定能被中途取消）。
        let frame = tokio::select! {
            frame = incoming.next() => frame,
            _ = &mut writer => break,
        };
        let Some(Ok(frame)) = frame else { break };
        if let Message::Close(_) = frame {
            break;
        }
        if let Some(message) = parse_incoming(&frame) {
            deps.backend.handle_message(&connection, message).await;
        }
    }
    deps.backend.disconnect(connection);
    writer.abort();
}

async fn close_quietly(mut socket: WebSocket, frame: Option<CloseFrame>) {
    // 盡力而為：對方可能已經斷了，這條連線本來就要結束。
    let _ = socket.send(Message::Close(frame)).await;
}

struct Outbound {
    sink: SplitSink<WebSocket, Message>,
    queue: mpsc::UnboundedReceiver<Arc<str>>,
    shutdown: watch::Receiver<bool>,
}

/// 為什麼送出端停下來。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutboundEnd {
    /// 所有送出端都放掉了（已取消訂閱）。
    Unsubscribed,
    ShuttingDown,
    TooFarBehind,
    /// 寫入失敗或卡住太久（對方斷線或不讀）。
    SocketGone,
}

/// 下一則要送的訊息排在多少則之後時要斷線（純計算）。
pub fn is_too_far_behind(pending: usize) -> bool {
    pending > MAX_PENDING_MESSAGES
}

async fn pump_outbound(mut outbound: Outbound) -> OutboundEnd {
    let end = loop {
        let next = tokio::select! {
            text = outbound.queue.recv() => text,
            () = shutdown_requested(outbound.shutdown.clone()) => break OutboundEnd::ShuttingDown,
        };
        let Some(text) = next else { break OutboundEnd::Unsubscribed };
        if is_too_far_behind(outbound.queue.len()) {
            break OutboundEnd::TooFarBehind;
        }
        match tokio::time::timeout(SEND_STALL_TIMEOUT, outbound.sink.send(text_frame(text))).await {
            Ok(Ok(())) => {}
            Ok(Err(_)) | Err(_) => break OutboundEnd::SocketGone,
        }
    };
    let close = match end {
        OutboundEnd::TooFarBehind => Some(Some(CloseFrame { code: WS_CLOSE_TOO_FAR_BEHIND, reason: Utf8Bytes::from_static(TOO_FAR_BEHIND_REASON) })),
        OutboundEnd::ShuttingDown => Some(None),
        OutboundEnd::Unsubscribed | OutboundEnd::SocketGone => None,
    };
    if let Some(frame) = close {
        // 盡力而為（同上）；關閉訊框也可能寫不出去，給同樣的時間上限。
        let _ = tokio::time::timeout(SEND_STALL_TIMEOUT, outbound.sink.send(Message::Close(frame))).await;
    }
    end
}

/// server 開始關閉時完成。送出端（`RunningServer`）被丟掉而沒有呼叫 shutdown 時永遠不完成：
/// 「drop 不會關閉 server」，連線也跟著保持。
pub async fn shutdown_requested(mut shutdown: watch::Receiver<bool>) {
    if shutdown.wait_for(|requested| *requested).await.is_err() {
        std::future::pending::<()>().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const TOKEN: &str = "secret-token-1234";

    fn admit(url: &str, host: Option<&str>, origin: Option<&str>) -> Admission {
        admission(WsHandshake { url: Some(url), host, origin }, TOKEN)
    }

    const READ_ONLY: Admission = Admission::Admit { access: Access::ReadOnly, untrusted_host: false };
    const PRIVILEGED: Admission = Admission::Admit { access: Access::Privileged, untrusted_host: false };
    const FORBIDDEN: Admission = Admission::Refuse(WsClose { code: WS_CLOSE_FORBIDDEN_ORIGIN, reason: FORBIDDEN_ORIGIN_REASON });

    /// `golden/ws-auth.json` 的握手表。
    #[test]
    fn handshakes_match_the_golden() {
        let tokened = format!("/ws?token={TOKEN}");
        let local = Some("127.0.0.1:3555");
        assert_eq!(admit("/ws", local, None), READ_ONLY);
        assert_eq!(admit(&tokened, local, None), PRIVILEGED);
        assert_eq!(admit("/ws?token=wrong", local, None), READ_ONLY);
        assert_eq!(admit("/ws?token=", local, None), READ_ONLY);
        assert_eq!(admit(&format!("/ws?auth={TOKEN}"), local, None), READ_ONLY);
        assert_eq!(admit(&tokened, local, Some("http://127.0.0.1:3555")), PRIVILEGED);
        assert_eq!(admit(&tokened, local, Some("http://evil.com")), FORBIDDEN);
        assert_eq!(admit(&tokened, local, Some("http://localhost:3555")), FORBIDDEN);
        assert_eq!(admit(&tokened, Some("localhost:3555"), Some("http://localhost:3555")), PRIVILEGED);
        assert_eq!(admit(&tokened, Some("[::1]:3555"), None), PRIVILEGED);
        let untrusted = Admission::Admit { access: Access::ReadOnly, untrusted_host: true };
        assert_eq!(admit(&tokened, Some("evil.com:3555"), None), untrusted);
        assert_eq!(admit(&tokened, Some("evil.com:3555"), Some("http://evil.com:3555")), untrusted);
        assert_eq!(admit(&tokened, Some("192.168.1.10:3555"), None), untrusted);
        assert_eq!(admit("/ws", local, Some("null")), FORBIDDEN);
    }

    #[test]
    fn incoming_frames_need_a_string_type() {
        assert_eq!(parse_incoming(&Message::Text(r#"{"type":"webviewReady"}"#.into())), Some(json!({ "type": "webviewReady" })));
        assert_eq!(parse_incoming(&Message::Binary(Bytes::from_static(br#"{"type":"x"}"#))), Some(json!({ "type": "x" })));
        assert_eq!(parse_incoming(&Message::Text("{not json".into())), None);
        assert_eq!(parse_incoming(&Message::Text(r#"{"noType":true}"#.into())), None);
        assert_eq!(parse_incoming(&Message::Text(r#"{"type":3}"#.into())), None);
        assert_eq!(parse_incoming(&Message::Text("[1]".into())), None);
        assert_eq!(parse_incoming(&Message::Ping(Bytes::new())), None);
    }

    #[test]
    fn shared_text_frames_keep_the_content() {
        let text: Arc<str> = Arc::from(r#"{"type":"agentClosed","id":1}"#);
        let Message::Text(frame) = text_frame(Arc::clone(&text)) else { panic!("要是文字訊框") };
        assert_eq!(frame.as_str(), &*text);
    }

    #[test]
    fn backlog_limit() {
        assert!(!is_too_far_behind(MAX_PENDING_MESSAGES));
        assert!(is_too_far_behind(MAX_PENDING_MESSAGES + 1));
    }
}
