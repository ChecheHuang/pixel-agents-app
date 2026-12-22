//! hook 事件 → agent 狀態：`hookEventHandler.ts`（797 行）。
//!
//! 對外只透過 [`super::handle_hook_event`]、[`super::register_session`]、[`super::unregister_session`]；
//! 這個檔案的函式由 worker 依 TS 的私有方法拆（handleSessionStart、handlePermissionRequest、handleStop……）。
//!
//! 要點（照 TS）：
//! - 提供者的 `protocol_version` 不是 1 就丟掉事件（啟動時警告一次）。
//! - `provider.normalize_hook_event` 轉成 `core::provider::AgentEvent` 再分派。
//! - 外部 session：SessionStart 先記成 pending，等確認事件（Stop、Notification、PermissionRequest 等）才呼叫
//!   transcript 區塊的 `on_external_session_detected`（濾掉一閃即逝的 session）；專案沒追蹤且沒開「看所有 session」就不認領
//!   （路徑比對不分大小寫）。
//! - inline 隊友（`core::team::inline_teammates`）共用 lead 的 session id，事件要轉給它們。
//! - SessionEnd 有寬限期（`SESSION_END_GRACE_MS`）：/clear 會送 SessionEnd(reason=clear) 再送 SessionStart(source=clear)。
//! - 收到 hook 就標記 `hook_delivered`，取消猜測式的等待計時器（`core::timers`）。
//! - Stop 清前景工具時，對每個結束的 spawn 工具呼叫 transcript 區塊的 `parser::notify_background_agent_completed`。
//!
//! 照 TS 搬並把 `__tests__/hookEventHandler*.test.ts` 一起搬（用 `World::for_test`）。
