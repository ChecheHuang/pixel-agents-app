//! `/terminal/<agentId>` WebSocket：`terminal/terminalRoutes.ts`。
//!
//! 安全性：這條連線把瀏覽器的按鍵送進真的程序，等於任意執行程式，是整個 server 最敏感的入口。
//! WebSocket 不受 CORS 限制，任何網頁都能嘗試連 `ws://127.0.0.1:<port>/terminal/1`，所以：
//! - 權限關卡跟 `/ws` 用同一個判斷（[`crate::core::auth::standalone_handshake_verdict`]），只有一個地方要審。
//! - 先完成 WebSocket 升級，再用關閉碼拒絕（跟 Node 一樣；前端依關閉碼顯示原因）：
//!   token 錯 → 4001 `unauthorized`；Host 不是 loopback 或 Origin 不同源 → 4003 `forbidden origin`；
//!   沒有這個 agent 的終端機 → 4004 `no terminal for agent`（只能接上既有的，永遠不能從這裡開新的）。
//! - 路徑參數只收數字（TS 的 schema `^[0-9]+$`；不符合時 Fastify 回 400，不升級）。
//!
//! 連上之後：
//! 1. `session.attach()`，第一個 frame 一定是 replay（`{type:'replay', data, cols, rows}`），之後依序轉送 output，
//!    程序結束送 exit（`exitCode`、`signal`）。frame 編碼用 [`crate::core::frames::encode_server_frame`]。
//! 2. 收到的文字訊息用 [`crate::core::frames::parse_client_frame`] 解析：input → `write`，resize → `resize`
//!    （先經 [`super::sessions::TerminalSize::checked`]）；解析不了的忽略，不要斷線。
//! 3. 連線關閉只是放開 attach（drop），PTY 繼續跑，重新整理後還接得回來。
//! 4. 終端機輸出是整個程式量最大的資料流：轉送迴圈裡不要做每個 chunk 都配置的多餘工作，也不要經過 World。

use std::sync::Arc;

use axum::extract::ws::rejection::WebSocketUpgradeRejection;
use axum::extract::ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade};
use axum::extract::{OriginalUri, Path, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use serde::Serialize;

use crate::core::auth::{is_allowed_websocket_origin, standalone_handshake_verdict, Handshake, HandshakeVerdict};
use crate::core::constants::{TERMINAL_WS_PREFIX, WS_CLOSE_FORBIDDEN_ORIGIN, WS_CLOSE_NO_SESSION, WS_CLOSE_UNAUTHORIZED};
use crate::core::context::ServerContext;
use crate::core::frames::{encode_server_frame, parse_client_frame, TerminalClientFrame, TerminalServerFrame};
use crate::core::messages::AgentId;

use super::menu::clear_answered_permission;
use super::nap::{is_shell_in_front, running_processes};
use super::sessions::{RequestedSize, TerminalAttachment, TerminalSession, TerminalSize};

/// 拒絕連線時送的關閉碼與原因。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CloseReason {
    pub code: u16,
    pub reason: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct TerminalHandshake<'a> {
    /// 路徑＋查詢（含 `?token=`）。
    pub url: Option<&'a str>,
    pub host: Option<&'a str>,
    pub origin: Option<&'a str>,
}

/// 終端機連線的權限判斷（純函式）。通過回 Ok；session 存不存在由呼叫端另外查（4004）。
pub fn terminal_gate(handshake: TerminalHandshake<'_>, token: &str) -> Result<(), CloseReason> {
    let verdict = standalone_handshake_verdict(Handshake { url: handshake.url, host: handshake.host }, token);
    if verdict == HandshakeVerdict::BadToken {
        return Err(CloseReason { code: WS_CLOSE_UNAUTHORIZED, reason: "unauthorized" });
    }
    if verdict == HandshakeVerdict::UntrustedHost || !is_allowed_websocket_origin(handshake.origin, handshake.host) {
        return Err(CloseReason { code: WS_CLOSE_FORBIDDEN_ORIGIN, reason: "forbidden origin" });
    }
    Ok(())
}

/// 沒有這個 agent 的終端機時的關閉原因。
const NO_SESSION: CloseReason = CloseReason { code: WS_CLOSE_NO_SESSION, reason: "no terminal for agent" };

/// `/terminal/{agent_id}` 的路由，由 http 區塊 `merge` 進主路由。
pub fn routes() -> Router<Arc<ServerContext>> {
    Router::new().route(&format!("{TERMINAL_WS_PREFIX}/{{agent_id}}"), get(terminal_socket))
}

/// TS 的路徑 schema（`^[0-9]+$`）。
fn is_agent_id_param(raw: &str) -> bool {
    !raw.is_empty() && raw.bytes().all(|byte| byte.is_ascii_digit())
}

/// Fastify 的 schema 驗證失敗回應（升級之前就回 400）。
fn invalid_agent_id() -> Response {
    let body = serde_json::json!({
        "statusCode": 400,
        "code": "FST_ERR_VALIDATION",
        "error": "Bad Request",
        "message": "params/agentId must match pattern \"^[0-9]+$\"",
    });
    (StatusCode::BAD_REQUEST, [(header::CONTENT_TYPE, "application/json; charset=utf-8")], body.to_string()).into_response()
}

async fn terminal_socket(
    State(context): State<Arc<ServerContext>>,
    Path(agent_id): Path<String>,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    upgrade: Result<WebSocketUpgrade, WebSocketUpgradeRejection>,
) -> Response {
    if !is_agent_id_param(&agent_id) {
        return invalid_agent_id();
    }
    let upgrade = match upgrade {
        Ok(upgrade) => upgrade,
        Err(rejection) => return rejection.into_response(),
    };
    // 權限先判斷（任何東西碰到程序之前）；跟 Node 一樣先完成升級，再用關閉碼拒絕
    let verdict = terminal_gate(
        TerminalHandshake {
            url: uri.path_and_query().map(|value| value.as_str()),
            host: headers.get(header::HOST).and_then(|value| value.to_str().ok()),
            origin: headers.get(header::ORIGIN).and_then(|value| value.to_str().ok()),
        },
        &context.token,
    );
    // 數字太大（超過 AgentId）就一定沒有這個 agent
    let agent_id = verdict.and_then(|()| agent_id.parse::<AgentId>().map_err(|_| NO_SESSION));
    upgrade.on_upgrade(move |socket| async move {
        let session = match agent_id {
            Ok(id) => awake_session(&context, id).await.ok_or(NO_SESSION),
            Err(reason) => Err(reason),
        };
        match session {
            Ok(session) => serve(socket, Serve { context, session }).await,
            Err(reason) => close(socket, reason).await,
        }
    })
}

/// agent 的終端機；睡著的先叫醒，等它可以收字才回來（這段時間對方送來的字留在連線裡，接上後照順序收）。
async fn awake_session(context: &Arc<ServerContext>, id: AgentId) -> Option<Arc<TerminalSession>> {
    let was_asleep = context.terminals.is_asleep(id);
    if was_asleep {
        crate::client::nap::wake(context, id).await.ok()?;
    }
    let session = context.terminals.get(id)?;
    // 只有「連上來才把它叫醒」的要等（MCP、手機送字：太早送會打進還在啟動的畫面）；
    // 頁面是先送 wakeAgent 再連，要馬上看到啟動畫面
    if was_asleep {
        session.wait_ready().await;
    }
    Some(session)
}

async fn close(mut socket: WebSocket, reason: CloseReason) {
    let frame = CloseFrame { code: reason.code, reason: reason.reason.into() };
    // 對方已經斷線就送不出去，那也沒關係
    let _ = socket.send(Message::Close(Some(frame))).await;
}

/// output 訊框直接從 `&str` 編碼（終端機輸出是整個程式量最大的資料流，不要先複製成 String 再編）。
/// 格式跟 [`encode_server_frame`] 的 `Output` 一模一樣（有測試）。
#[derive(Serialize)]
struct OutputFrame<'a> {
    #[serde(rename = "type")]
    kind: &'static str,
    data: &'a str,
}

fn encode_output(data: &str) -> String {
    // 只有字串，序列化不會失敗
    serde_json::to_string(&OutputFrame { kind: "output", data }).unwrap_or_default()
}

struct Serve {
    context: Arc<ServerContext>,
    session: Arc<TerminalSession>,
}

/// 接上之後：第一個訊框一定是 replay，之後依序轉送輸出；輸出結束（程序結束且剩下的都送完）才送 exit。
/// 連線關閉只放開 attach，PTY 繼續跑。
async fn serve(mut socket: WebSocket, serve: Serve) {
    let Serve { context, session } = serve;
    let TerminalAttachment { replay, mut output, mut exit } = session.attach().await;
    let replay_frame = TerminalServerFrame::Replay {
        data: replay.data,
        cols: u32::from(replay.size.cols),
        rows: u32::from(replay.size.rows),
    };
    if socket.send(Message::Text(encode_server_frame(&replay_frame).into())).await.is_err() {
        return;
    }
    let mut is_output_open = true;
    let mut is_exit_sent = false;
    loop {
        tokio::select! {
            // 先收對方送來的：對方送完輸入就關連線時，先去送輸出可能因為連線已關而直接結束，那筆輸入就丟了
            biased;
            incoming = socket.recv() => match incoming {
                Some(Ok(Message::Text(text))) if parse_client_frame(text.as_str()) == Some(TerminalClientFrame::Foreground) => {
                    let frame = TerminalServerFrame::Foreground { is_shell: is_shell_in_front_of(&session).await };
                    if socket.send(Message::Text(encode_server_frame(&frame).into())).await.is_err() {
                        return;
                    }
                }
                Some(Ok(Message::Text(text))) => handle_client_frame(ClientInput { context: &context, session: &session, raw: text.as_str() }),
                Some(Ok(Message::Binary(bytes))) => handle_client_frame(ClientInput { context: &context, session: &session, raw: &String::from_utf8_lossy(&bytes) }),
                Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return,
                Some(Ok(_)) => {}
            },
            chunk = output.recv(), if is_output_open => match chunk {
                Some(chunk) => {
                    if socket.send(Message::Text(encode_output(&chunk.chunk).into())).await.is_err() {
                        return;
                    }
                }
                None => is_output_open = false,
            },
            status = async { exit.wait_for(Option::is_some).await.ok().and_then(|value| *value) },
                if !is_output_open && !is_exit_sent => {
                is_exit_sent = true;
                // 睡著不是結束：不送 exit（前端會寫「process exited」而且不再重連），直接關連線
                if session.is_napping() {
                    return;
                }
                let Some(status) = status else { continue };
                let frame = TerminalServerFrame::Exit { exit_code: status.exit_code, signal: status.signal };
                if socket.send(Message::Text(encode_server_frame(&frame).into())).await.is_err() {
                    return;
                }
            },
        }
    }
}

/// 看程序，不看畫面文字：使用者打 `clear`、Claude 當掉都不會看錯。查不到就當作是 Claude（照原樣送）。
async fn is_shell_in_front_of(session: &Arc<TerminalSession>) -> bool {
    let Some(pid) = session.pid() else { return false };
    // 列出全部程序要幾毫秒，不要卡住轉送
    tokio::task::spawn_blocking(move || running_processes().is_some_and(|processes| is_shell_in_front(pid, &processes)))
        .await
        .unwrap_or(false)
}

struct ClientInput<'a> {
    context: &'a Arc<ServerContext>,
    session: &'a Arc<TerminalSession>,
    raw: &'a str,
}

/// 滑鼠按下、移動、滾輪的回報（SGR，`M` 結尾；放開是 `m`）：不會回答選單，量又大。
fn is_mouse_motion(data: &str) -> bool {
    data.starts_with("\x1b[<") && data.ends_with('M')
}

/// 前端送來的訊框；解析不了的忽略，不要斷線。
fn handle_client_frame(input: ClientInput<'_>) {
    let ClientInput { context, session, raw } = input;
    match parse_client_frame(raw) {
        Some(TerminalClientFrame::Input { data }) => {
            session.write(&data);
            if !is_mouse_motion(&data) {
                tokio::spawn(clear_answered_permission(Arc::clone(context), Arc::clone(session)));
            }
        }
        Some(TerminalClientFrame::Resize { cols, rows }) => {
            if let Some(size) = TerminalSize::checked(RequestedSize { cols, rows }) {
                session.resize(size);
            }
        }
        // 要回話，在轉送迴圈裡處理
        Some(TerminalClientFrame::Foreground) => {}
        None => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOKEN: &str = "secret-token-1234";

    fn gate(url: &str, host: Option<&str>, origin: Option<&str>) -> Result<(), CloseReason> {
        terminal_gate(TerminalHandshake { url: Some(url), host, origin }, TOKEN)
    }

    #[test]
    fn privileged_same_origin_connections_pass() {
        let url = format!("/terminal/1?token={TOKEN}");
        assert_eq!(gate(&url, Some("127.0.0.1:3100"), Some("http://127.0.0.1:3100")), Ok(()));
        assert_eq!(gate(&url, Some("127.0.0.1:3100"), None), Ok(()));
    }

    #[test]
    fn bad_token_closes_with_4001_before_anything_else() {
        let closed = gate("/terminal/1", Some("evil.com"), Some("http://evil.com")).expect_err("要拒絕");
        assert_eq!(closed.code, WS_CLOSE_UNAUTHORIZED);
    }

    #[test]
    fn agent_id_param_must_be_digits() {
        assert!(is_agent_id_param("12"));
        assert!(is_agent_id_param("0001"));
        assert!(!is_agent_id_param("abc"));
        assert!(!is_agent_id_param("1a"));
        assert!(!is_agent_id_param("-1"));
        assert!(!is_agent_id_param(""));
    }

    #[test]
    fn output_frames_match_the_shared_encoder() {
        let data = "\x1b[31m紅\"字\\\r\n😀";
        assert_eq!(encode_output(data), encode_server_frame(&TerminalServerFrame::Output { data: data.into() }));
    }

    #[test]
    fn foreign_host_or_origin_closes_with_4003() {
        let url = format!("/terminal/1?token={TOKEN}");
        assert_eq!(gate(&url, Some("evil.com:3100"), None).map_err(|c| c.code), Err(WS_CLOSE_FORBIDDEN_ORIGIN));
        assert_eq!(
            gate(&url, Some("127.0.0.1:3100"), Some("http://evil.com")).map_err(|c| c.code),
            Err(WS_CLOSE_FORBIDDEN_ORIGIN)
        );
    }
}
