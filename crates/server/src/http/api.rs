//! HTTP 路由：`httpServer.ts` 的非 WebSocket 部分。
//!
//! - `GET /api/health`：`{ status: "ok", uptime: <秒>, pid }`（照 TS）。
//! - `POST /api/hooks/:providerId`：`Authorization: Bearer <token>`（`core::auth::bearer_token_valid`），body 上限
//!   `MAX_HOOK_BODY_SIZE`；驗證 `core::schemas::hook_event_identity` 後 `runtime.exec` 交給 hooks 區塊
//!   `handle_hook_event`。立刻回 200（hook 程式不等處理結果）。錯誤碼照 TS（401／404／413／400）。
//! - `POST /api/usage/:providerId`：同樣的驗證，交給 persistence `usage_limits::record_usage_report`，有變才廣播；
//!   context 用量（`session_id`＋`context_window`）交給 transcript `context_usage::apply_reported_context`。
//! - 其他 GET：`dist_root` 的靜態檔（tower-http `ServeDir`），找不到就回 `index.html`（SPA）。路徑穿越由 ServeDir 擋。
//!   `Cache-Control`、`Content-Type` 照 TS。
//!
//! 不搬：`--allowed-host`、非 loopback 綁定相關的檢查（工坊只綁 127.0.0.1）。Host 標頭的 DNS rebinding 防護保留
//! （`core::auth::standalone_handshake_verdict`）。

use std::sync::Arc;

use axum::Router;

use crate::core::context::ServerContext;

/// 不含 `/ws` 與 `/terminal/*` 的路由（[`super::start`] 合併 [`super::ws::routes`] 與 terminal 區塊的 `routes`）。
pub fn routes() -> Router<Arc<ServerContext>> {
    todo!("http 區塊")
}
