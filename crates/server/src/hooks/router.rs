//! session → agent 的對照、還沒確認的外部 session、比 agent 先到的事件暫存：`sessionRouter.ts`。
//! 純資料結構：需要時間的方法收 `now`（`world.scheduler.now_ms()`）；過期清理（`HOOK_EVENT_BUFFER_MS`）由
//! [`super::handler`] 用 `world.scheduler.every` 驅動，暫存是空的時候不要排計時器（閒置成本）。

use std::collections::HashMap;
use std::path::PathBuf;

use crate::core::constants::HOOK_EVENT_BUFFER_MS;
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

impl BufferedEvent {
    fn session_id(&self) -> Option<&str> {
        self.event.get("session_id").and_then(serde_json::Value::as_str)
    }
}

#[derive(Debug, Default)]
pub struct SessionRouter {
    session_to_agent: HashMap<String, AgentId>,
    pending: HashMap<String, PendingExternalSession>,
    buffer: Vec<BufferedEvent>,
}

impl SessionRouter {
    /// 登記並取出這個 session 暫存的事件（呼叫端重新派送）。
    pub fn register(&mut self, session: super::SessionAgent) -> Vec<BufferedEvent> {
        let flushed = self.take_buffered(&session.session_id);
        self.session_to_agent.insert(session.session_id, session.agent_id);
        flushed
    }

    pub fn unregister(&mut self, session_id: &str) {
        self.session_to_agent.remove(session_id);
    }

    pub fn resolve(&self, session_id: &str) -> Option<AgentId> {
        self.session_to_agent.get(session_id).copied()
    }

    pub fn has_session(&self, session_id: &str) -> bool {
        self.session_to_agent.contains_key(session_id)
    }

    pub fn store_pending(&mut self, pending: PendingExternalSession) {
        self.pending.insert(pending.session_id.clone(), pending);
    }

    pub fn confirm_pending(&mut self, session_id: &str) -> Option<PendingExternalSession> {
        self.pending.remove(session_id)
    }

    pub fn has_pending(&self, session_id: &str) -> bool {
        self.pending.contains_key(session_id)
    }

    pub fn discard_pending(&mut self, session_id: &str) {
        self.pending.remove(session_id);
    }

    pub fn buffer_event(&mut self, event: BufferedEvent) {
        self.buffer.push(event);
    }

    pub fn has_buffered(&self, session_id: &str) -> bool {
        self.buffer.iter().any(|b| b.session_id() == Some(session_id))
    }

    pub fn is_buffer_empty(&self) -> bool {
        self.buffer.is_empty()
    }

    /// 丟掉超過 `HOOK_EVENT_BUFFER_MS` 的暫存事件。回傳是否還有暫存（沒有就可以停掉清理計時器）。
    pub fn prune_expired(&mut self, now: u64) -> bool {
        let cutoff = now.saturating_sub(HOOK_EVENT_BUFFER_MS);
        self.buffer.retain(|b| b.timestamp > cutoff);
        !self.buffer.is_empty()
    }

    /// 全部清空（server 關閉）。
    pub fn clear(&mut self) {
        self.session_to_agent.clear();
        self.pending.clear();
        self.buffer.clear();
    }

    fn take_buffered(&mut self, session_id: &str) -> Vec<BufferedEvent> {
        let (flushed, kept): (Vec<_>, Vec<_>) =
            std::mem::take(&mut self.buffer).into_iter().partition(|b| b.session_id() == Some(session_id));
        self.buffer = kept;
        flushed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hooks::SessionAgent;
    use serde_json::json;

    fn event(session_id: &str, name: &str) -> BufferedEvent {
        let event = json!({ "session_id": session_id, "hook_event_name": name }).as_object().cloned().expect("物件");
        BufferedEvent { provider_id: "claude".into(), event, timestamp: 10_000 }
    }

    fn session(session_id: &str, agent_id: AgentId) -> SessionAgent {
        SessionAgent { session_id: session_id.into(), agent_id }
    }

    #[test]
    fn maps_sessions_to_agents() {
        let mut router = SessionRouter::default();
        router.register(session("sess-1", 1));
        assert_eq!(router.resolve("sess-1"), Some(1));
        assert!(router.has_session("sess-1"));
        router.unregister("sess-1");
        assert_eq!(router.resolve("sess-1"), None);
        assert_eq!(router.resolve("unknown"), None);
        assert!(!router.has_session("unknown"));
    }

    #[test]
    fn pending_external_sessions() {
        let mut router = SessionRouter::default();
        let pending = PendingExternalSession { session_id: "sess-ext".into(), transcript_path: Some("/p/t.jsonl".into()), cwd: "/p".into() };
        router.store_pending(pending.clone());
        assert!(router.has_pending("sess-ext"));
        assert_eq!(router.confirm_pending("sess-ext"), Some(pending.clone()));
        assert!(!router.has_pending("sess-ext"));
        assert_eq!(router.confirm_pending("unknown"), None);
        router.store_pending(pending);
        router.discard_pending("sess-ext");
        assert!(!router.has_pending("sess-ext"));
    }

    #[test]
    fn buffers_and_flushes_per_session_in_order() {
        let mut router = SessionRouter::default();
        router.buffer_event(event("sess-1", "Stop"));
        router.buffer_event(event("sess-2", "Stop"));
        router.buffer_event(event("sess-1", "PermissionRequest"));
        assert!(router.has_buffered("sess-1") && !router.has_buffered("sess-3"));
        let flushed = router.register(session("sess-1", 1));
        let names: Vec<&str> = flushed.iter().filter_map(|b| b.event.get("hook_event_name").and_then(|v| v.as_str())).collect();
        assert_eq!(names, vec!["Stop", "PermissionRequest"]);
        assert!(!router.has_buffered("sess-1"));
        assert!(router.has_buffered("sess-2"));
    }

    #[test]
    fn prunes_only_expired_events() {
        let mut router = SessionRouter::default();
        router.buffer_event(event("sess-old", "Stop"));
        assert!(router.prune_expired(11_000), "1 秒後還在");
        assert!(router.has_buffered("sess-old"));
        assert!(!router.prune_expired(16_000), "6 秒後過期");
        assert!(!router.has_buffered("sess-old"));
    }

    #[test]
    fn clear_drops_everything() {
        let mut router = SessionRouter::default();
        router.register(session("sess-1", 1));
        router.store_pending(PendingExternalSession { session_id: "sess-ext".into(), transcript_path: None, cwd: "/".into() });
        router.buffer_event(event("sess-2", "Stop"));
        router.clear();
        assert_eq!(router.resolve("sess-1"), None);
        assert!(!router.has_pending("sess-ext"));
        assert!(!router.has_buffered("sess-2"));
    }
}
