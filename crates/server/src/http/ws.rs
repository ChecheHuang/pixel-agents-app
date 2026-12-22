//! `/ws`：`httpServer.ts` 的 WebSocket 部分（`handleConnection`）。
//!
//! 1. 握手：`core::auth::standalone_handshake_verdict`（Origin 不對 → 拒絕；token 對 → Privileged；沒 token 但
//!    Host 是 loopback → ReadOnly；其他 → 拒絕），close code 照 TS（4001／4003）。
//! 2. 在 World 上訂閱主 store 的廣播器（`Broadcaster::subscribe`，帶 `Access`），拿到 `ClientChannel`。
//! 3. 兩個方向各一個 task：channel → socket（`Arc<str>` 直接當 text frame 送，不重新序列化）；
//!    socket → client 區塊 `handle_client_message`（解析失敗、不是物件的訊息忽略）。
//! 4. 任一方向結束 → 取消訂閱、關閉 socket。
//!
//! TS 沒有應用層心跳（靠 TCP 與前端的重連），Rust 版也不要加：多一個計時器就多一份閒置成本。

use std::sync::Arc;

use axum::Router;

use crate::core::context::ServerContext;

pub fn routes() -> Router<Arc<ServerContext>> {
    todo!("http 區塊")
}
