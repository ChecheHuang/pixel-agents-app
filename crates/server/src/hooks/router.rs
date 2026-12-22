//! session → agent 的對照、還沒確認的外部 session、比 agent 先到的事件暫存：`sessionRouter.ts`。
//! 純資料結構：需要時間的方法收 `now`（`world.scheduler.now_ms()`）；過期清理（`HOOK_EVENT_BUFFER_MS`）由
//! [`super::handler`] 用 `world.scheduler.every` 驅動，暫存是空的時候不要排計時器（閒置成本）。
//! 照 TS 搬並把 `__tests__/sessionRouter.test.ts` 一起搬。

use std::path::PathBuf;

use crate::core::messages::AgentId;
use crate::core::schemas::HookEvent;

/// 等待確認事件才建立 agent 的外部 session。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingExternalSession {
    pub session_id: String,
    /// 沒有對話紀錄的提供者是 None。
    pub transcript_path: Option<PathBuf>,
    pub cwd: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub struct BufferedEvent {
    pub provider_id: String,
    pub event: HookEvent,
    pub timestamp: u64,
}

#[derive(Debug, Default)]
pub struct SessionRouter {
    _private: (),
}

impl SessionRouter {
    /// 登記並取出這個 session 暫存的事件（呼叫端重新派送）。
    pub fn register(&mut self, session: super::SessionAgent) -> Vec<BufferedEvent> {
        let _ = session;
        todo!("hooks 區塊")
    }

    pub fn unregister(&mut self, session_id: &str) {
        let _ = session_id;
        todo!("hooks 區塊")
    }

    pub fn resolve(&self, session_id: &str) -> Option<AgentId> {
        let _ = session_id;
        todo!("hooks 區塊")
    }

    pub fn store_pending(&mut self, pending: PendingExternalSession) {
        let _ = pending;
        todo!("hooks 區塊")
    }

    pub fn confirm_pending(&mut self, session_id: &str) -> Option<PendingExternalSession> {
        let _ = session_id;
        todo!("hooks 區塊")
    }

    pub fn discard_pending(&mut self, session_id: &str) {
        let _ = session_id;
        todo!("hooks 區塊")
    }

    pub fn buffer_event(&mut self, event: BufferedEvent) {
        let _ = event;
        todo!("hooks 區塊")
    }

    /// 丟掉超過 `HOOK_EVENT_BUFFER_MS` 的暫存事件。回傳是否還有暫存（沒有就可以停掉清理計時器）。
    pub fn prune_expired(&mut self, now: u64) -> bool {
        let _ = now;
        todo!("hooks 區塊")
    }
}
