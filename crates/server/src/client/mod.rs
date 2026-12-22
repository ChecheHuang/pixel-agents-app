//! 區塊 (d) 前端訊息：`/ws` 上收到的每一則 client 訊息的處理，以及 `webviewReady` 時送出的完整初始狀態。
//!
//! 取代的 TS 檔（`pixel-agents/server/src/`）：
//! - `clientMessageHandler.ts`（863 行）→ 本檔＋worker 自行拆的子模組
//! - `agentDiagnostics.ts` → [`diagnostics`]
//!
//! 介面（http 區塊的 `/ws` 處理呼叫）：[`ClientConnection`]、[`handle_client_message`]。
//! 依賴：transcript（b：close_agent、設定、restore）、hooks（c：consent、install、provider）、terminal（a：launcher、
//! 終端機可用性）、persistence（e：設定、版面、角色、資料夾、對話、用量、卡片順序、最近角色）、assets（f：初始素材、重載）。
//!
//! ## 要點（照 TS）
//!
//! - **唯讀連線**（沒帶 token）：除了 `webviewReady` 以外的訊息一律在入口拒絕（`refuseReadOnly`：會回覆的訊息類型
//!   要回一個「被拒絕」的答覆，例如 `refusedSaveAnswer`、`directoryRejected`，其他忽略）。新加的訊息類型預設就是要權限的。
//! - **webviewReady 的送出順序**前端依賴，照 TS `handleWebviewReady` 一個一個對（terminalAvailability → 角色設定 →
//!   最近角色 → 各種素材 → settingsLoaded → hooksStatus／hooksConsentRequest → 用量（只送有權限的）→ areaMappingsLoaded →
//!   directoriesLoaded → cardOrderLoaded → existingAgents → layoutLoaded → 之後是 `core::resend::agent_activity_messages`）。
//!   要讀 World 的部分用一次 `runtime.call` 拿齊（同一個時間點的快照），再依序送出；素材從 `ctx.assets` 讀。
//! - 送出用連線自己的 `ClientChannel`（跟廣播同一條，順序一致）。
//! - 會碰檔案的（存版面、存角色、存設定、資料夾建議、對話搜尋）不要在 tokio worker 上直接做：在 World 上做（小檔），
//!   或放 `spawn_blocking`（資料夾建議、對話清單／搜尋要掃 `~/.claude/projects`）。
//! - 設定類訊息（setSoundEnabled、setWatchAllSessions……）寫進 `StateAdapter`（persistence 區塊的 FileStateAdapter），
//!   `setWatchAllSessions`、`setHooksEnabled` 還要更新 transcript 區塊的 `settings`。
//! - VS Code 專用的訊息（openClaude、focusAgent、openSessionsFolder、exportLayout、importLayout 等，TS 在
//!   standalone 走不到或直接忽略的）不搬；`Unknown` 一律忽略。
//!
//! ## 要用真的 Claude session 驗證
//!
//! - 開新分頁（有 token／沒 token）各一次：畫面、設定、角色、版面、agent 都跟 Node 版一致；沒 token 的分頁改不了任何東西。
//! - 第一次安裝 hook 的同意對話框：同意、拒絕、「之後再說」再改答案。
//! - 存版面、換角色外觀、拖卡片順序、加資料夾、搜尋與接續對話、加外部素材資料夾後重載。

pub mod diagnostics;

use std::sync::Arc;

use serde_json::Value;

use crate::core::context::ServerContext;
use crate::core::store::{Access, ClientChannel, SubscriberId};

/// 一條 `/ws` 連線。http 區塊在連線建立時（訂閱廣播之後）建立，斷線時 `unsubscribe`。
#[derive(Debug, Clone)]
pub struct ClientConnection {
    pub channel: ClientChannel,
    pub access: Access,
    /// 在主 store 廣播器上的訂閱（斷線時取消）。
    pub subscriber: SubscriberId,
}

/// 處理一則訊息（已經是 JSON；不是物件或沒有 `type` 的由呼叫端丟掉）。錯誤只記 log，不斷線。
pub async fn handle_client_message(ctx: &Arc<ServerContext>, connection: &ClientConnection, message: Value) {
    let _ = (ctx, connection, message);
    todo!("client 區塊")
}
