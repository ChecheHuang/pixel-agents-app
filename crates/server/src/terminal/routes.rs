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
//! 連上之後（介面實作細節由 worker 決定）：
//! 1. `session.attach()`，第一個 frame 一定是 replay（`{type:'replay', data, cols, rows}`），之後依序轉送 output，
//!    程序結束送 exit（`exitCode`、`signal`）。frame 編碼用 [`crate::core::frames::encode_server_frame`]。
//! 2. 收到的文字訊息用 [`crate::core::frames::parse_client_frame`] 解析：input → `write`，resize → `resize`
//!    （先經 [`super::sessions::TerminalSize::checked`]）；解析不了的忽略，不要斷線。
//! 3. 連線關閉只是放開 attach（drop），PTY 繼續跑，重新整理後還接得回來。
//! 4. 終端機輸出是整個程式量最大的資料流：轉送迴圈裡不要做每個 chunk 都配置的多餘工作，也不要經過 World。

use std::sync::Arc;

use axum::Router;

use crate::core::auth::{is_allowed_websocket_origin, standalone_handshake_verdict, Handshake, HandshakeVerdict};
use crate::core::constants::{WS_CLOSE_FORBIDDEN_ORIGIN, WS_CLOSE_UNAUTHORIZED};
use crate::core::context::ServerContext;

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

/// `/terminal/{agent_id}` 的路由，由 http 區塊 `merge` 進主路由。
pub fn routes() -> Router<Arc<ServerContext>> {
    todo!("terminal 區塊")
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
    fn foreign_host_or_origin_closes_with_4003() {
        let url = format!("/terminal/1?token={TOKEN}");
        assert_eq!(gate(&url, Some("evil.com:3100"), None).map_err(|c| c.code), Err(WS_CLOSE_FORBIDDEN_ORIGIN));
        assert_eq!(
            gate(&url, Some("127.0.0.1:3100"), Some("http://evil.com")).map_err(|c| c.code),
            Err(WS_CLOSE_FORBIDDEN_ORIGIN)
        );
    }
}
