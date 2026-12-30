//! `__tests__/hookEventHandler.test.ts` 的移植（用 `World::for_test` 與真的 ClaudeProvider）。

use std::sync::Mutex;

use serde_json::json;
use tokio::sync::mpsc::UnboundedReceiver;

use super::*;
use crate::core::agent::test_support::agent as base_agent;
use crate::core::agent::{AgentState, BackgroundSpawn};
use crate::core::paths::AppPaths;
use crate::core::store::test_support::{received, subscribe};
use crate::core::store::Access;
use crate::core::timers::{start_permission_timer, start_waiting_timer, WaitingTimerRequest};
use crate::core::world::WorldDeps;
use crate::hooks::claude::ClaudeProvider;
use crate::hooks::{dispose, handle_hook_event, register_session};

type Log = Arc<Mutex<Vec<LifecycleEvent>>>;
/// 收到生命週期事件時要做的事（例如模擬 transcript 區塊建立 agent）。
type Reaction = fn(&mut World, &LifecycleEvent);

struct Harness {
    world: World,
    log: Log,
    rx: UnboundedReceiver<Arc<str>>,
}

fn no_reaction(_: &mut World, _: &LifecycleEvent) {}

fn harness_with(reaction: Reaction) -> Harness {
    let paths = Arc::new(AppPaths::new(std::env::temp_dir().join("pixel-agents-hooks-handler-test")));
    let provider = Arc::new(ClaudeProvider::new(Arc::clone(&paths)));
    let mut world = World::for_test(WorldDeps { provider, paths, adapter: None });
    let log: Log = Arc::default();
    let sink_log = Arc::clone(&log);
    world.hooks.set_lifecycle_sink(Arc::new(move |world: &mut World, event: LifecycleEvent| {
        reaction(world, &event);
        sink_log.lock().expect("測試鎖").push(event);
    }));
    let rx = subscribe(&world.store, Access::Privileged);
    Harness { world, log, rx }
}

fn harness() -> Harness {
    harness_with(no_reaction)
}

/// TS 測試的 createTestAgent：外部 agent、專案 /test。
fn test_agent(id: AgentId, session_id: &str) -> AgentState {
    let mut agent = base_agent(id);
    agent.session_id = session_id.into();
    agent.is_external = true;
    agent.project_dir = "/test".into();
    agent.jsonl_file = "/test/session.jsonl".into();
    agent
}

impl Harness {
    fn add(&mut self, agent: AgentState) {
        self.world.store.insert(agent);
        // 建立 agent 的廣播不是這裡要看的。
        received(&mut self.rx);
    }

    fn register(&mut self, session_id: &str, agent_id: AgentId) {
        register_session(&mut self.world, SessionAgent { session_id: session_id.into(), agent_id });
    }

    fn send(&mut self, event: Value) {
        let event = event.as_object().cloned().expect("物件");
        handle_hook_event(&mut self.world, IncomingHookEvent { provider_id: "claude".into(), event });
    }

    fn messages(&mut self) -> Vec<Value> {
        received(&mut self.rx)
    }

    fn agent(&self, id: AgentId) -> &AgentState {
        self.world.store.get(id).expect("有這個 agent")
    }

    fn lifecycle(&self) -> Vec<LifecycleEvent> {
        self.log.lock().expect("測試鎖").clone()
    }
}

fn of_type<'a>(messages: &'a [Value], kind: &str) -> Vec<&'a Value> {
    messages.iter().filter(|m| m["type"] == kind).collect()
}

fn waiting_ids(messages: &[Value]) -> Vec<u64> {
    messages.iter().filter(|m| m["type"] == "agentStatus" && m["status"] == "waiting").filter_map(|m| m["id"].as_u64()).collect()
}

/// lead 與兩個 in-process 隊友，各有自己的對話紀錄。
fn lead_with_two_teammates(h: &mut Harness) {
    h.add(test_agent(1, "sess-1"));
    for id in [2, 3] {
        let mut mate = test_agent(id, "sess-1");
        mate.lead_agent_id = Some(1);
        mate.jsonl_file = format!("/test/sess-1/subagents/agent-{id}.jsonl");
        h.add(mate);
    }
    h.register("sess-1", 1);
}

#[test]
fn subagent_stop_naming_a_teammate_marks_only_that_teammate() {
    let mut h = harness();
    lead_with_two_teammates(&mut h);
    h.send(json!({ "hook_event_name": "SubagentStop", "session_id": "sess-1", "agent_id": "2", "agent_transcript_path": "/test/sess-1/subagents/agent-2.jsonl" }));
    assert_eq!(waiting_ids(&h.messages()), vec![2]);
    assert!(!h.agent(3).is_waiting);
}

#[test]
fn subagent_stop_from_a_non_teammate_marks_nobody() {
    let mut h = harness();
    lead_with_two_teammates(&mut h);
    h.send(json!({ "hook_event_name": "SubagentStop", "session_id": "sess-1", "agent_id": "abc", "agent_transcript_path": "/test/sess-1/subagents/agent-abc.jsonl" }));
    assert!(waiting_ids(&h.messages()).is_empty());
}

#[test]
fn subagent_stop_without_a_path_marks_every_teammate() {
    let mut h = harness();
    lead_with_two_teammates(&mut h);
    h.send(json!({ "hook_event_name": "SubagentStop", "session_id": "sess-1" }));
    let mut ids = waiting_ids(&h.messages());
    ids.sort_unstable();
    assert_eq!(ids, vec![2, 3]);
}

#[test]
fn permission_request_shows_the_bubble_and_cancels_the_timer() {
    let mut h = harness();
    let mut agent = test_agent(1, "");
    agent.active_subagent_tool_names.insert("tool-parent".into(), [("sub-1".to_owned(), "Read".to_owned())].into_iter().collect());
    h.add(agent);
    h.register("sess-1", 1);
    start_permission_timer(&mut h.world, TimerTarget { agent_id: 1, locate: main_store });
    assert!(h.world.timers.has_permission(1));
    h.send(json!({ "hook_event_name": "PermissionRequest", "session_id": "sess-1" }));
    assert!(!h.world.timers.has_permission(1));
    let messages = h.messages();
    assert_eq!(of_type(&messages, "agentToolPermission")[0]["id"], 1);
    assert_eq!(of_type(&messages, "subagentToolPermission")[0]["parentToolId"], "tool-parent");
    assert!(h.agent(1).permission_sent);
}

#[test]
fn permission_prompt_notification_shows_the_bubble() {
    let mut h = harness();
    h.add(test_agent(1, ""));
    h.register("sess-1", 1);
    h.send(json!({ "hook_event_name": "Notification", "session_id": "sess-1", "notification_type": "permission_prompt" }));
    assert_eq!(of_type(&h.messages(), "agentToolPermission").len(), 1);
    assert!(h.agent(1).permission_sent);
}

#[test]
fn idle_prompt_means_waiting_for_input_and_stop_means_done() {
    let mut h = harness();
    h.add(test_agent(1, ""));
    h.register("sess-1", 1);
    h.send(json!({ "hook_event_name": "Notification", "session_id": "sess-1", "notification_type": "idle_prompt" }));
    assert!(h.agent(1).is_waiting);
    let messages = h.messages();
    let waiting = of_type(&messages, "agentStatus");
    assert_eq!(waiting.last().map(|m| m["awaitingInput"].clone()), Some(json!(true)));
    h.send(json!({ "hook_event_name": "Stop", "session_id": "sess-1" }));
    let messages = h.messages();
    let status = of_type(&messages, "agentStatus");
    assert_eq!(status.last().map(|m| (m["status"].clone(), m["awaitingInput"].clone())), Some((json!("waiting"), json!(false))));
    assert!(h.agent(1).hook_delivered);
}

#[test]
fn an_agent_waiting_for_its_usage_limit_is_not_waiting_for_the_user() {
    let mut h = harness();
    let limited = AgentState { usage_limit: Some(crate::core::agent::UsageLimitHit { resets_at: Some(5) }), ..test_agent(1, "") };
    h.add(limited);
    h.register("sess-1", 1);
    h.send(json!({ "hook_event_name": "Notification", "session_id": "sess-1", "notification_type": "idle_prompt" }));
    assert!(of_type(&h.messages(), "agentStatus").is_empty());
    // 接續後開始用工具：不再是等額度
    h.send(json!({ "hook_event_name": "PreToolUse", "session_id": "sess-1", "tool_name": "Read", "tool_input": {} }));
    assert_eq!(h.agent(1).usage_limit, None);
}

#[test]
fn stop_clears_foreground_tools_but_keeps_background_agents() {
    let mut h = harness();
    let mut agent = test_agent(1, "");
    for (id, status, name) in [("fg-tool", "Running", "Bash"), ("bg-tool", "Background task", "Agent"), ("fg-spawn", "子任務：x", "Task")] {
        agent.active_tool_ids.insert(id.into());
        agent.active_tool_statuses.insert(id.into(), status.into());
        agent.active_tool_names.insert(id.into(), name.into());
    }
    agent.background_spawns.insert("bg-tool".into(), BackgroundSpawn::default());
    agent.teammate_spawn_tool_ids.insert("bg-tool".into());
    h.add(agent);
    h.register("sess-1", 1);
    start_waiting_timer(&mut h.world, WaitingTimerRequest { target: TimerTarget { agent_id: 1, locate: main_store }, delay_ms: 5_000 });
    h.send(json!({ "hook_event_name": "Stop", "session_id": "sess-1" }));
    assert!(!h.world.timers.has_waiting(1));
    let agent = h.agent(1);
    assert!(!agent.active_tool_ids.contains("fg-tool") && !agent.active_tool_ids.contains("fg-spawn"));
    assert!(agent.active_tool_ids.contains("bg-tool"));
    let messages = h.messages();
    let types: Vec<&str> = messages.iter().filter_map(|m| m["type"].as_str()).collect();
    assert_eq!(types, vec!["agentToolsClear", "agentToolStart", "agentStatus"]);
    assert_eq!(
        messages[1],
        json!({ "type": "agentToolStart", "id": 1, "toolId": "bg-tool", "status": "Background task", "toolName": "Agent", "runInBackground": true, "isTeammateSpawn": true })
    );
    // 被丟掉的前景 spawn 要停掉它的影子監看
    assert_eq!(
        h.lifecycle(),
        vec![LifecycleEvent::BackgroundAgentCompleted(BackgroundAgentCompleted { lead_agent_id: 1, tool_use_id: "fg-spawn".into() })]
    );
}

#[test]
fn drops_events_for_sessions_nobody_expects() {
    let mut h = harness();
    h.send(json!({ "hook_event_name": "Stop", "session_id": "unknown-sess" }));
    assert!(h.messages().is_empty());
    assert!(h.world.hooks.router.is_buffer_empty());
    assert!(h.world.hooks.prune_timer.is_none(), "沒有暫存就不排清理計時器");
}

#[test]
fn auto_discovers_an_agent_by_its_session_id() {
    let mut h = harness();
    h.add(test_agent(1, "auto-sess"));
    h.send(json!({ "hook_event_name": "Stop", "session_id": "auto-sess" }));
    assert!(h.agent(1).is_waiting);
    assert_eq!(h.world.hooks.agent_for_session("auto-sess"), Some(1));
}

#[test]
fn buffers_while_an_agent_is_unregistered_and_flushes_on_register() {
    let mut h = harness();
    h.add(test_agent(1, "other-sess"));
    h.send(json!({ "hook_event_name": "Stop", "session_id": "late-sess" }));
    assert!(h.world.hooks.router.has_buffered("late-sess"));
    assert!(h.world.hooks.prune_timer.is_some());
    h.add(test_agent(2, ""));
    h.register("late-sess", 2);
    assert!(h.agent(2).is_waiting, "暫存的 Stop 在登記時送達");
    assert!(h.world.hooks.prune_timer.is_none(), "暫存清空就停掉計時器");
}

#[test]
fn prunes_expired_buffered_events() {
    let mut h = harness();
    h.add(test_agent(1, "other-sess"));
    h.send(json!({ "hook_event_name": "Stop", "session_id": "expired-sess" }));
    h.world.advance_time(11_000);
    assert!(!h.world.hooks.router.has_buffered("expired-sess"));
    assert!(h.world.hooks.prune_timer.is_none());
    h.add(test_agent(2, ""));
    h.register("expired-sess", 2);
    assert!(h.messages().is_empty());
}

#[test]
fn dispose_cancels_everything_and_can_run_twice() {
    let mut h = harness();
    h.add(test_agent(1, "other-sess"));
    h.send(json!({ "hook_event_name": "Stop", "session_id": "x" }));
    h.register("sess-1", 1);
    dispose(&mut h.world);
    dispose(&mut h.world);
    assert!(h.world.hooks.prune_timer.is_none());
    assert_eq!(h.world.hooks.agent_for_session("sess-1"), None);
}

#[test]
fn session_start_confirms_known_and_discovered_agents() {
    let mut h = harness();
    h.add(test_agent(1, ""));
    h.register("sess-1", 1);
    h.send(json!({ "hook_event_name": "SessionStart", "session_id": "sess-1", "source": "startup" }));
    assert!(h.agent(1).hook_delivered);
    h.add(test_agent(2, "auto-sess"));
    h.send(json!({ "hook_event_name": "SessionStart", "session_id": "auto-sess", "source": "startup" }));
    assert!(h.agent(2).hook_delivered);
    assert_eq!(h.world.hooks.agent_for_session("auto-sess"), Some(2));
}

#[test]
fn session_start_after_clear_reassigns_the_pending_agent() {
    let mut h = harness();
    let mut agent = test_agent(1, "old-sess");
    agent.project_dir = "/projects/test".into();
    agent.pending_clear = true;
    h.add(agent);
    h.register("old-sess", 1);
    h.send(json!({ "hook_event_name": "SessionStart", "session_id": "new-sess", "source": "clear", "transcript_path": "/projects/test/new-sess.jsonl" }));
    assert!(!h.agent(1).pending_clear);
    assert_eq!(h.world.hooks.agent_for_session("new-sess"), Some(1));
    assert_eq!(h.world.hooks.agent_for_session("old-sess"), None);
    assert_eq!(
        h.lifecycle(),
        vec![LifecycleEvent::SessionClear(SessionClear {
            agent_id: 1,
            new_session_id: "new-sess".into(),
            new_transcript_path: Some("/projects/test/new-sess.jsonl".into()),
            is_clear: true,
        })]
    );
}

#[test]
fn unknown_session_start_waits_for_confirmation_and_session_end_discards_it() {
    let mut h = harness();
    h.send(json!({ "hook_event_name": "SessionStart", "session_id": "transient", "source": "startup", "transcript_path": "/projects/test/t.jsonl", "cwd": "/projects/test" }));
    assert!(h.world.hooks.router.has_pending("transient"));
    h.send(json!({ "hook_event_name": "SessionEnd", "session_id": "transient", "reason": "other" }));
    assert!(!h.world.hooks.router.has_pending("transient"));
    assert!(h.messages().is_empty());
    assert!(h.lifecycle().is_empty());
}

#[test]
fn session_end_for_clear_waits_and_exit_ends_at_once() {
    let mut h = harness();
    h.add(test_agent(1, ""));
    h.register("sess-1", 1);
    h.send(json!({ "hook_event_name": "SessionEnd", "session_id": "sess-1", "reason": "clear" }));
    assert!(h.agent(1).pending_clear && h.agent(1).is_waiting);
    assert!(h.lifecycle().is_empty());

    let mut h = harness();
    h.add(test_agent(1, ""));
    h.register("sess-1", 1);
    h.send(json!({ "hook_event_name": "SessionEnd", "session_id": "sess-1", "reason": "exit" }));
    assert!(h.agent(1).is_waiting);
    assert_eq!(h.lifecycle(), vec![LifecycleEvent::SessionEnd(SessionEnd { agent_id: 1, reason: "exit".into() })]);
}

#[test]
fn session_end_for_resume_ends_the_agent_after_the_grace_period() {
    let mut h = harness();
    h.add(test_agent(1, ""));
    h.register("sess-1", 1);
    h.send(json!({ "hook_event_name": "SessionEnd", "session_id": "sess-1", "reason": "resume" }));
    assert!(h.agent(1).pending_clear);
    h.world.advance_time(SESSION_END_GRACE_MS - 1);
    assert!(h.lifecycle().is_empty());
    h.world.advance_time(1);
    assert_eq!(h.lifecycle(), vec![LifecycleEvent::SessionEnd(SessionEnd { agent_id: 1, reason: "resume".into() })]);
    assert!(!h.agent(1).pending_clear);
}

#[test]
fn resume_within_the_grace_period_reassigns_instead_of_ending() {
    let mut h = harness();
    let mut agent = test_agent(1, "old-sess");
    agent.project_dir = "/projects/test".into();
    h.add(agent);
    h.register("old-sess", 1);
    h.send(json!({ "hook_event_name": "SessionEnd", "session_id": "old-sess", "reason": "resume" }));
    h.send(json!({ "hook_event_name": "SessionStart", "session_id": "new-resume-sess", "source": "resume", "transcript_path": "/projects/test/new-resume-sess.jsonl", "cwd": "/projects/test" }));
    assert!(!h.agent(1).pending_clear);
    h.world.advance_time(SESSION_END_GRACE_MS + 500);
    assert_eq!(
        h.lifecycle(),
        vec![LifecycleEvent::SessionClear(SessionClear {
            agent_id: 1,
            new_session_id: "new-resume-sess".into(),
            new_transcript_path: Some("/projects/test/new-resume-sess.jsonl".into()),
            is_clear: false,
        })]
    );
}

#[test]
fn resume_reassigns_only_the_agent_with_pending_clear() {
    let mut h = harness();
    let mut resuming = test_agent(1, "old-sess-1");
    resuming.project_dir = "/projects/test".into();
    resuming.pending_clear = true;
    h.add(resuming);
    h.register("old-sess-1", 1);
    let mut other = test_agent(2, "ext-sess-2");
    other.project_dir = "/projects/test".into();
    h.add(other);
    h.register("ext-sess-2", 2);
    h.send(json!({ "hook_event_name": "SessionStart", "session_id": "new-resume-sess", "source": "resume", "transcript_path": "/projects/test/new-resume-sess.jsonl", "cwd": "/projects/test" }));
    assert!(matches!(h.lifecycle().as_slice(), [LifecycleEvent::SessionClear(SessionClear { agent_id: 1, .. })]));
    assert_eq!(h.agent(2).session_id, "ext-sess-2");
    assert_eq!(h.world.hooks.agent_for_session("ext-sess-2"), Some(2));
}

#[test]
fn resume_matches_by_cwd_when_there_is_no_transcript_path() {
    let mut h = harness();
    let mut agent = test_agent(1, "old-sess");
    agent.project_dir = "/projects/test".into();
    agent.pending_clear = true;
    h.add(agent);
    h.register("old-sess", 1);
    h.send(json!({ "hook_event_name": "SessionStart", "session_id": "resumed-sess", "source": "resume", "cwd": "/projects/test" }));
    assert_eq!(
        h.lifecycle(),
        vec![LifecycleEvent::SessionClear(SessionClear { agent_id: 1, new_session_id: "resumed-sess".into(), new_transcript_path: None, is_clear: false })]
    );
}

#[test]
fn resume_of_an_unknown_session_clears_dismissals_only_with_a_transcript() {
    let mut h = harness();
    h.send(json!({ "hook_event_name": "SessionStart", "session_id": "resume-sess", "source": "resume", "transcript_path": "/projects/test/resume-sess.jsonl", "cwd": "/projects/test" }));
    assert_eq!(h.lifecycle(), vec![LifecycleEvent::SessionResume("/projects/test/resume-sess.jsonl".into())]);
    let mut h = harness();
    h.send(json!({ "hook_event_name": "SessionStart", "session_id": "resume-no-path", "source": "resume", "cwd": "/projects/test" }));
    assert!(h.lifecycle().is_empty());
    assert!(h.world.hooks.router.has_pending("resume-no-path"));
}

/// 模擬 transcript 區塊：外部 session 被確認時建立 agent 2 並登記。
fn adopt_external(world: &mut World, event: &LifecycleEvent) {
    let LifecycleEvent::ExternalSessionDetected(session) = event else { return };
    let mut agent = test_agent(2, &session.session_id);
    agent.project_dir = "/projects/test".into();
    world.store.insert(agent);
    register_session(world, SessionAgent { session_id: session.session_id.clone(), agent_id: 2 });
}

#[test]
fn a_confirmation_event_adopts_the_pending_session_and_is_delivered() {
    let mut h = harness_with(adopt_external);
    h.send(json!({ "hook_event_name": "SessionStart", "session_id": "ext-sess", "source": "startup", "transcript_path": "/projects/test/ext-sess.jsonl", "cwd": "/projects/test" }));
    assert!(h.lifecycle().is_empty());
    h.send(json!({ "hook_event_name": "Stop", "session_id": "ext-sess" }));
    assert_eq!(
        h.lifecycle(),
        vec![LifecycleEvent::ExternalSessionDetected(ExternalSession {
            session_id: "ext-sess".into(),
            transcript_path: Some("/projects/test/ext-sess.jsonl".into()),
            cwd: "/projects/test".into(),
        })]
    );
    assert!(h.agent(2).is_waiting, "Stop 在 agent 建立後重新處理");
}

#[test]
fn a_cwd_only_session_start_is_adopted_without_a_transcript() {
    let mut h = harness_with(adopt_external);
    h.send(json!({ "hook_event_name": "SessionStart", "session_id": "no-transcript-sess", "source": "startup", "cwd": "/projects/test" }));
    h.send(json!({ "hook_event_name": "Stop", "session_id": "no-transcript-sess" }));
    assert_eq!(
        h.lifecycle(),
        vec![LifecycleEvent::ExternalSessionDetected(ExternalSession {
            session_id: "no-transcript-sess".into(),
            transcript_path: None,
            cwd: "/projects/test".into(),
        })]
    );
}

#[test]
fn pre_tool_use_starts_the_tool_and_marks_the_agent_active() {
    let mut h = harness();
    let mut agent = test_agent(1, "");
    agent.is_waiting = true;
    h.add(agent);
    h.register("sess-1", 1);
    start_waiting_timer(&mut h.world, WaitingTimerRequest { target: TimerTarget { agent_id: 1, locate: main_store }, delay_ms: 5_000 });
    h.send(json!({ "hook_event_name": "PreToolUse", "session_id": "sess-1", "tool_name": "Read", "tool_input": { "file_path": "/src/server.ts" } }));
    let messages = h.messages();
    let start = of_type(&messages, "agentToolStart");
    assert_eq!(start[0]["toolName"], "Read");
    assert_eq!(start[0]["status"], "讀取 server.ts");
    assert_eq!(of_type(&messages, "agentStatus")[0]["status"], "active");
    let agent = h.agent(1);
    assert!(!agent.is_waiting && agent.had_tools_in_turn && agent.turn_active);
    assert!(agent.current_hook_tool_id.as_deref().is_some_and(|id| id.starts_with("hook-")));
    assert!(!h.world.timers.has_waiting(1));
}

#[test]
fn pre_tool_use_for_spawn_tools_sends_only_the_status() {
    let mut h = harness();
    h.add(test_agent(1, ""));
    h.register("sess-1", 1);
    h.send(json!({ "hook_event_name": "PreToolUse", "session_id": "sess-1", "tool_name": "Agent", "tool_input": { "description": "Code review" } }));
    let messages = h.messages();
    assert!(of_type(&messages, "agentToolStart").is_empty());
    assert_eq!(of_type(&messages, "agentStatus").len(), 1);
}

#[test]
fn pre_tool_use_records_the_teammate_spawn_flag() {
    for (input, expected) in [(json!({ "description": "x", "run_in_background": true }), true), (json!({ "description": "x", "run_in_background": false }), false)] {
        let mut h = harness();
        h.add(test_agent(1, ""));
        h.register("sess-1", 1);
        h.send(json!({ "hook_event_name": "PreToolUse", "session_id": "sess-1", "tool_name": "Agent", "tool_input": input }));
        assert_eq!(h.agent(1).current_hook_is_teammate_spawn, expected);
    }
}

#[test]
fn post_tool_use_reports_the_image_files_the_tool_named() {
    let mut h = harness();
    h.add(test_agent(1, ""));
    h.register("sess-1", 1);
    h.send(json!({
        "hook_event_name": "PostToolUse", "session_id": "sess-1", "cwd": "/w",
        "tool_name": "Bash", "tool_input": { "command": "shot -o out.png" }, "tool_response": { "stdout": "saved /tmp/extra.jpg" },
    }));
    let messages = h.messages();
    let sent = of_type(&messages, "agentImages");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["id"], 1);
    // 指令裡的相對路徑接在工作目錄後面
    assert_eq!(sent[0]["paths"][0], "/w/out.png");
}

#[test]
fn post_tool_use_without_image_files_reports_none() {
    let mut h = harness();
    h.add(test_agent(1, ""));
    h.register("sess-1", 1);
    h.send(json!({ "hook_event_name": "PostToolUse", "session_id": "sess-1", "cwd": "/w", "tool_name": "Bash", "tool_input": { "command": "cargo test" } }));
    assert!(of_type(&h.messages(), "agentImages").is_empty());
}

#[test]
fn post_tool_use_and_failure_end_the_hook_tool() {
    for name in ["PostToolUse", "PostToolUseFailure"] {
        let mut h = harness();
        let mut agent = test_agent(1, "");
        agent.current_hook_tool_id = Some("hook-123".into());
        h.add(agent);
        h.register("sess-1", 1);
        h.send(json!({ "hook_event_name": name, "session_id": "sess-1" }));
        assert_eq!(of_type(&h.messages(), "agentToolDone")[0]["toolId"], "hook-123");
        assert_eq!(h.agent(1).current_hook_tool_id, None);
    }
}

#[test]
fn a_turn_is_reported_failed_only_when_its_last_command_failed() {
    // (這一輪跑過的指令成不成功, 結束時該不該送)
    let cases: [(&[bool], bool); 4] = [(&[], false), (&[true], false), (&[true, false], true), (&[false, true], false)];
    for (commands, expected) in cases {
        let mut h = harness();
        h.add(test_agent(1, ""));
        h.register("sess-1", 1);
        for succeeded in commands {
            let name = if *succeeded { "PostToolUse" } else { "PostToolUseFailure" };
            h.send(json!({ "hook_event_name": name, "session_id": "sess-1", "tool_name": "Bash", "tool_input": { "command": "x" } }));
        }
        h.send(json!({ "hook_event_name": "Stop", "session_id": "sess-1" }));
        assert_eq!(!of_type(&h.messages(), "agentTurnFailed").is_empty(), expected, "{commands:?}");
        assert!(!h.agent(1).last_command_failed);
    }
}

struct SubagentCase {
    spawn: bool,
    team_name: Option<&'static str>,
    seed_active_tool: bool,
    expect_teammate: bool,
}

#[test]
fn subagent_start_routes_teammates_and_basic_subagents() {
    let cases = [
        SubagentCase { spawn: true, team_name: Some("research"), seed_active_tool: false, expect_teammate: true },
        SubagentCase { spawn: true, team_name: None, seed_active_tool: true, expect_teammate: false },
        SubagentCase { spawn: false, team_name: None, seed_active_tool: false, expect_teammate: false },
    ];
    for case in cases {
        let mut h = harness();
        let mut agent = test_agent(1, "");
        agent.current_hook_is_teammate_spawn = case.spawn;
        agent.team_name = case.team_name.map(str::to_owned);
        if case.seed_active_tool {
            agent.active_tool_names.insert("toolu_real".into(), "Agent".into());
        } else if !case.spawn {
            agent.current_hook_tool_id = Some("hook-XXX".into());
            agent.current_hook_tool_name = Some("Agent".into());
        }
        h.add(agent);
        h.register("sess-1", 1);
        let agent_type = if case.expect_teammate { "web-researcher" } else { "general-purpose" };
        h.send(json!({ "hook_event_name": "SubagentStart", "session_id": "sess-1", "agent_type": agent_type }));
        let messages = h.messages();
        let sub_start = of_type(&messages, "subagentToolStart");
        if case.expect_teammate {
            assert_eq!(
                h.lifecycle(),
                vec![LifecycleEvent::TeammateDetected(TeammateDetected { parent_agent_id: 1, session_id: "sess-1".into(), agent_type: "web-researcher".into() })]
            );
            assert!(sub_start.is_empty());
            continue;
        }
        assert!(h.lifecycle().is_empty());
        if case.seed_active_tool {
            assert_eq!(sub_start[0]["parentToolId"], "toolu_real");
            assert_eq!(sub_start[0]["status"], "子任務：general-purpose");
            assert_eq!(h.agent(1).active_subagent_tool_names["toolu_real"].values().next().map(String::as_str), Some("general-purpose"));
        } else {
            assert!(sub_start.is_empty());
        }
    }
}

#[test]
fn subagent_stop_clears_basic_subagents() {
    let mut h = harness();
    let mut agent = test_agent(1, "");
    agent.active_tool_names.insert("toolu_real".into(), "Task".into());
    agent.active_subagent_tool_ids.insert("toolu_real".into(), ["sub".to_owned()].into_iter().collect());
    agent.active_subagent_tool_names.insert("toolu_real".into(), [("sub".to_owned(), "x".to_owned())].into_iter().collect());
    h.add(agent);
    h.register("sess-1", 1);
    h.send(json!({ "hook_event_name": "SubagentStop", "session_id": "sess-1" }));
    assert_eq!(of_type(&h.messages(), "subagentClear")[0]["parentToolId"], "toolu_real");
    assert!(h.agent(1).active_subagent_tool_ids.is_empty());
}

#[test]
fn teammate_idle_and_task_completed_route_by_name() {
    let mut h = harness();
    lead_with_two_teammates(&mut h);
    let named = |h: &mut Harness, id: AgentId, name: &str| {
        if let Some(agent) = h.world.store.get_mut(id) {
            agent.agent_name = Some(name.into());
        }
    };
    named(&mut h, 2, "alice");
    named(&mut h, 3, "bob");
    h.send(json!({ "hook_event_name": "TeammateIdle", "session_id": "sess-1", "teammate_name": "bob" }));
    assert_eq!(waiting_ids(&h.messages()), vec![3]);
    h.send(json!({ "hook_event_name": "TaskCompleted", "session_id": "sess-1", "teammate_name": "nobody" }));
    let mut ids = waiting_ids(&h.messages());
    ids.sort_unstable();
    assert_eq!(ids, vec![2, 3]);

    // 沒有隊友：TeammateIdle 當回合結束，TaskCompleted 什麼都不做
    let mut h = harness();
    h.add(test_agent(1, ""));
    h.register("sess-1", 1);
    h.send(json!({ "hook_event_name": "TaskCompleted", "session_id": "sess-1" }));
    assert!(waiting_ids(&h.messages()).is_empty());
    h.send(json!({ "hook_event_name": "TeammateIdle", "session_id": "sess-1" }));
    assert_eq!(waiting_ids(&h.messages()), vec![1]);
}

#[test]
fn inline_teammates_get_the_permission_bubble_and_hide_hook_tools() {
    let mut h = harness();
    lead_with_two_teammates(&mut h);
    h.send(json!({ "hook_event_name": "PermissionRequest", "session_id": "sess-1" }));
    let ids: Vec<u64> = of_type(&h.messages(), "agentToolPermission").iter().filter_map(|m| m["id"].as_u64()).collect();
    assert_eq!(ids, vec![2, 3]);
    h.send(json!({ "hook_event_name": "PreToolUse", "session_id": "sess-1", "tool_name": "Read", "tool_input": {} }));
    assert!(h.messages().is_empty(), "lead 有 inline 隊友時不顯示 hook 的工具");
    assert!(h.agent(1).current_hook_tool_id.is_some());
}
