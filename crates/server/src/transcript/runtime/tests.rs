//! runtime 的測試：外部 session 的閘門（`agentRuntime.test.ts`）、還原（`agentRuntime.restore*.test.ts`、
//! `endedSessions.test.ts` 的還原部分）、背景 agent 的影子監看與衍生團隊（`backgroundAgents.test.ts`）、
//! 移除與 SessionEnd。

use std::sync::Arc;

use serde_json::{json, Value};

use super::*;
use crate::core::agent::test_support::agent;
use crate::core::constants::{PAUSED_SPAWN_END_MS, TOOL_DONE_DELAY_MS};
use crate::core::provider::{LiveSession, TeammateTranscript};
use crate::core::schemas::PersistedSpawn;
use crate::core::store::test_support::MemoryAdapter;
use crate::persistence::display_names::{read_display_names, rename_agent, AgentRename};
use crate::transcript::links::LinkCall;
use crate::transcript::parser::{process_transcript_line, TranscriptLine};
use crate::transcript::test_support::{
    finished_notice, interim_notice, launch_line, test_world_with, tool_use, turn_end, Sent, TestProvider,
};

struct Fixture {
    world: World,
    provider: Arc<TestProvider>,
    adapter: Arc<MemoryAdapter>,
    dir: tempfile::TempDir,
}

impl Fixture {
    fn new(provider: TestProvider) -> Self {
        let mut tw = test_world_with(provider);
        tw.world.store.next_agent_id = 10;
        Self { world: tw.world, provider: tw.provider, adapter: tw.adapter, dir: tempfile::tempdir().expect("暫存資料夾") }
    }

    fn file(&self, name: &str, text: &str) -> String {
        let path = self.dir.path().join(name);
        std::fs::write(&path, text).expect("寫檔");
        path.to_string_lossy().into_owned()
    }

    fn feed(&mut self, agent_id: AgentId, line: &str) {
        process_transcript_line(&mut self.world, TranscriptLine { agent_id, line, locate: main_store });
    }
}

// ── 外部 session 的閘門（agentRuntime.test.ts）──

fn external(fx: &Fixture, name: &str) -> ExternalSession {
    let path = fx.file(name, "");
    ExternalSession { session_id: "sess".into(), transcript_path: Some(PathBuf::from(path)), cwd: fx.dir.path().to_path_buf() }
}

#[test]
fn drops_a_foreign_session_when_its_project_is_untracked_and_watch_all_is_off() {
    let mut fx = Fixture::new(TestProvider::new(None));
    fx.world.transcript.settings.watch_all_sessions = false;
    let session = external(&fx, "a.jsonl");
    on_external_session_detected(&mut fx.world, session);
    assert!(fx.world.store.is_empty());
}

#[test]
fn adopts_a_foreign_session_when_watch_all_is_on() {
    let mut fx = Fixture::new(TestProvider::new(None));
    fx.world.transcript.settings.watch_all_sessions = true;
    let session = external(&fx, "a.jsonl");
    on_external_session_detected(&mut fx.world, session);
    assert_eq!(fx.world.store.len(), 1);
}

#[test]
fn adopts_a_session_under_a_scanned_project_dir() {
    let mut fx = Fixture::new(TestProvider::new(None));
    start_project_scan(&mut fx.world, fx.dir.path());
    let session = external(&fx, "a.jsonl");
    on_external_session_detected(&mut fx.world, session);
    assert_eq!(fx.world.store.len(), 1);
    assert!(fx.world.store.agents().values().all(|a| a.hook_delivered));
}

// ── 還原 ──

fn persisted(fx: &Fixture, id: AgentId, name: &str) -> PersistedAgent {
    PersistedAgent {
        id,
        session_id: Some(name.trim_end_matches(".jsonl").into()),
        is_external: Some(true),
        jsonl_file: fx.file(name, "{\"type\":\"user\"}\n"),
        project_dir: fx.dir.path().to_string_lossy().into_owned(),
        ..PersistedAgent::default()
    }
}

fn save(fx: &Fixture, records: Vec<PersistedAgent>) {
    *fx.adapter.agents.lock().unwrap() = records;
}

#[test]
fn restores_external_agents_with_their_look_and_folder_name_and_watches_from_the_end() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let record = PersistedAgent {
        palette: Some(3),
        repeat: Some(2),
        folder_name: Some("legacy".into()),
        ..persisted(&fx, 7, "s7.jsonl")
    };
    save(&fx, vec![record.clone()]);
    restore_external_agents(&mut fx.world);
    let a = fx.world.store.get(7).unwrap();
    assert_eq!((a.palette, a.repeat, a.directory_name.as_deref()), (Some(3), Some(2), Some("legacy")));
    assert!(a.is_external);
    assert_eq!(a.file_offset, std::fs::metadata(&record.jsonl_file).unwrap().len());
    assert_eq!(fx.world.store.next_agent_id, 10, "比 10 小的 id 不動計數器");
    assert!(fx.world.transcript.known_jsonl_files.contains(&record.jsonl_file));
    assert_eq!(fx.world.transcript.link_calls, vec![LinkCall::Register { session_id: "s7".into(), agent_id: 7 }]);
    // 下一次存檔只寫 directoryName
    let saved = fx.adapter.agents.lock().unwrap().clone();
    assert_eq!((saved[0].directory_name.as_deref(), saved[0].folder_name.as_deref()), (Some("legacy"), None));
}

#[test]
fn restoring_again_is_a_no_op_and_does_not_bring_back_a_removed_agent() {
    // server 啟動時還原一次（http::start），之後每個分頁連上（webviewReady）再呼叫一次：第二次不能重複建立、
    // 重複登記或重新廣播，啟動後被拿掉的（存檔已經更新）也不能回來。
    let mut fx = Fixture::new(TestProvider::new(None));
    save(&fx, vec![persisted(&fx, 1, "a.jsonl"), persisted(&fx, 2, "b.jsonl")]);
    restore_external_agents(&mut fx.world);
    let link_calls = fx.world.transcript.link_calls.len();
    remove_agent(&mut fx.world, 2);
    let mut sent = Sent::on(&fx.world.store);
    restore_external_agents(&mut fx.world);
    assert_eq!(fx.world.store.agents().ids(), vec![1]);
    assert_eq!(fx.world.transcript.link_calls.len(), link_calls, "沒有重複登記");
    assert!(sent.take().is_empty(), "沒有重新廣播 agentCreated");
    assert_eq!(fx.world.store.next_agent_id, 10);
}

#[test]
fn restore_skips_internal_missing_and_spawn_children_and_bumps_the_next_id() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let internal = PersistedAgent { is_external: None, ..persisted(&fx, 1, "a.jsonl") };
    let missing = PersistedAgent { jsonl_file: fx.dir.path().join("gone.jsonl").to_string_lossy().into_owned(), ..persisted(&fx, 2, "b.jsonl") };
    let child = PersistedAgent { lead_agent_id: Some(20), ..persisted(&fx, 3, "c.jsonl") };
    let kept = persisted(&fx, 20, "d.jsonl");
    save(&fx, vec![internal, missing, child, kept]);
    restore_external_agents(&mut fx.world);
    assert_eq!(fx.world.store.agents().ids(), vec![20]);
    assert_eq!(fx.world.store.next_agent_id, 21);
}

#[test]
fn restore_assigns_a_palette_when_the_record_has_none_and_reads_legacy_degrees() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let plain = persisted(&fx, 1, "a.jsonl");
    let degrees = PersistedAgent { palette: Some(1), hue_shift: Some(45.0), ..persisted(&fx, 2, "b.jsonl") };
    let zero = PersistedAgent { palette: Some(1), clothes_hue: Some(0.0), ..persisted(&fx, 3, "c.jsonl") };
    save(&fx, vec![plain, degrees, zero]);
    restore_external_agents(&mut fx.world);
    let look = |id| fx.world.store.get(id).map(|a| (a.palette, a.repeat)).unwrap();
    assert_eq!(look(1), (Some(0), Some(0)), "沒有外觀就分配");
    assert_eq!(look(2), (Some(1), Some(1)));
    assert_eq!(look(3), (Some(1), Some(0)));
}

#[test]
fn restore_skips_sessions_that_ended_while_the_server_was_away() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let alive = persisted(&fx, 1, "alive.jsonl");
    let dead = persisted(&fx, 2, "dead.jsonl");
    save(&fx, vec![alive, dead]);
    *fx.provider.live.lock().unwrap() =
        Some(vec![LiveSession { session_id: "alive".into(), project_dir_name: "elsewhere".into() }]);
    restore_external_agents(&mut fx.world);
    assert_eq!(fx.world.store.agents().ids(), vec![1]);
}

#[test]
fn restore_keeps_everyone_when_running_sessions_are_unknown() {
    let mut fx = Fixture::new(TestProvider::new(None));
    save(&fx, vec![persisted(&fx, 1, "a.jsonl"), persisted(&fx, 2, "b.jsonl")]);
    restore_external_agents(&mut fx.world);
    assert_eq!(fx.world.store.len(), 2);
}

#[test]
fn restored_agent_never_makes_a_named_teammate_a_lead_and_drops_finished_spawns() {
    let fx = Fixture::new(TestProvider::with_team());
    let lines = [launch_line("done", "t0"), launch_line("live", "task"), finished_notice(&["done"], &[])];
    let transcript = fx.file("lead.jsonl", &lines.map(|l| format!("{l}\n")).concat());
    let record = PersistedAgent {
        id: 4,
        jsonl_file: transcript,
        project_dir: "/p".into(),
        agent_name: Some("helper".into()),
        is_team_lead: Some(true),
        background_spawns: Some(vec![
            PersistedSpawn { tool_id: "done".into(), task_id: None },
            PersistedSpawn { tool_id: "live".into(), task_id: Some("task".into()) },
        ]),
        ..PersistedAgent::default()
    };
    let a = restored_agent(RestoreAgent { persisted: &record, is_external: true, team: fx.provider.team.as_ref().map(|t| t as &dyn TeamProvider) });
    assert_eq!(a.session_id, "lead");
    assert_eq!(a.is_team_lead, None);
    assert_eq!(a.background_spawns.keys().collect::<Vec<_>>(), vec!["live"]);
    assert_eq!(a.background_spawns["live"].task_id.as_deref(), Some("task"));
}

// ── 移除與 SessionEnd ──

#[test]
fn session_end_removes_an_external_agent_its_teammates_and_dismisses_the_transcript() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let path = fx.file("lead.jsonl", "");
    fx.world.store.insert(AgentState { is_external: true, jsonl_file: path.clone(), ..agent(1) });
    fx.world.store.insert(AgentState { lead_agent_id: Some(1), session_id: "tm".into(), ..agent(2) });
    on_session_end(&mut fx.world, SessionEnd { agent_id: 1, reason: "other".into() });
    assert!(fx.world.store.is_empty());
    let now = fx.world.scheduler.now_ms();
    assert!(fx.world.transcript.dismissal.is_dismissed(crate::transcript::dismissal::At { path: Path::new(&path), now }));
    assert_eq!(
        fx.world.transcript.link_calls,
        vec![LinkCall::Unregister { session_id: "tm".into() }, LinkCall::Unregister { session_id: "session-1".into() }]
    );
}

#[test]
fn session_end_keeps_an_internal_agent() {
    let mut fx = Fixture::new(TestProvider::new(None));
    fx.world.store.insert(agent(1));
    on_session_end(&mut fx.world, SessionEnd { agent_id: 1, reason: "clear".into() });
    assert!(fx.world.store.has(1));
}

#[test]
fn removing_the_last_teammate_drops_the_lead_badge_but_keeps_the_team_name() {
    let mut fx = Fixture::new(TestProvider::new(None));
    fx.world.store.insert(AgentState { is_team_lead: Some(true), team_name: Some("t".into()), ..agent(1) });
    fx.world.store.insert(AgentState { lead_agent_id: Some(1), ..agent(2) });
    fx.world.store.insert(AgentState { lead_agent_id: Some(1), ..agent(3) });
    let mut sent = Sent::on(&fx.world.store);
    remove_teammate(&mut fx.world, RemoveTeammate { teammate_id: 2, source: "hooks" });
    assert_eq!(fx.world.store.get(1).unwrap().is_team_lead, Some(true), "還有隊友時保留");
    remove_teammate(&mut fx.world, RemoveTeammate { teammate_id: 3, source: "hooks" });
    let lead = fx.world.store.get(1).unwrap();
    assert_eq!((lead.is_team_lead, lead.team_name.as_deref()), (None, Some("t")));
    let infos: Vec<Value> = sent.take().into_iter().filter(|m| m["type"] == "agentTeamInfo").collect();
    assert_eq!(infos, vec![json!({"type": "agentTeamInfo", "id": 1, "teamName": "t"})]);
}

#[test]
fn a_background_teammate_leaving_does_not_unregister_the_shared_session() {
    let mut fx = Fixture::new(TestProvider::new(None));
    fx.world.store.insert(agent(1));
    fx.world.store.insert(AgentState { lead_agent_id: Some(1), spawn_tool_use_id: Some("x".into()), ..agent(2) });
    remove_teammate(&mut fx.world, RemoveTeammate { teammate_id: 2, source: "background-complete" });
    assert!(fx.world.transcript.link_calls.is_empty());
}

#[test]
fn close_agent_removes_children_first_and_dismisses() {
    let mut fx = Fixture::new(TestProvider::new(None));
    fx.world.store.insert(agent(1));
    fx.world.store.insert(AgentState { lead_agent_id: Some(1), ..agent(2) });
    close_agent(&mut fx.world, 1);
    assert!(fx.world.store.is_empty());
    let now = fx.world.scheduler.now_ms();
    let file = Path::new("/project/session-1.jsonl");
    assert!(fx.world.transcript.dismissal.is_dismissed(crate::transcript::dismissal::At { path: file, now }));
}

#[test]
fn session_clear_moves_to_the_new_transcript_and_reroutes_the_session() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let old = fx.file("old.jsonl", "");
    let new = fx.file("new.jsonl", "");
    fx.world.store.insert(AgentState { jsonl_file: old, session_id: "old".into(), ..agent(1) });
    on_session_clear(
        &mut fx.world,
        SessionClear { agent_id: 1, new_session_id: "new".into(), new_transcript_path: Some(PathBuf::from(&new)), is_clear: true },
    );
    let a = fx.world.store.get(1).unwrap();
    assert_eq!((a.session_id.as_str(), a.jsonl_file.as_str()), ("new", new.as_str()));
    assert_eq!(
        fx.world.transcript.link_calls,
        vec![LinkCall::Unregister { session_id: "new".into() }, LinkCall::Register { session_id: "new".into(), agent_id: 1 }]
    );
}

const OLD_SESSION: &str = "11111111-1111-4111-8111-111111111111";
const NEW_SESSION: &str = "22222222-2222-4222-8222-222222222222";

struct NamesAfterSwitch {
    old: Option<String>,
    new: Option<String>,
    /// 換 session 時廣播出去的 agent 1 的名字
    broadcast: Vec<Value>,
    /// 換 session 的通知（網頁靠它搬背景與小怪獸）
    changes: Vec<Value>,
}

/// agent 1 取名「web」之後換到新的 session。
fn names_after_switch(is_clear: bool) -> NamesAfterSwitch {
    let mut fx = Fixture::new(TestProvider::new(None));
    let old = fx.file(&format!("{OLD_SESSION}.jsonl"), "");
    let new = fx.file(&format!("{NEW_SESSION}.jsonl"), "");
    fx.world.store.insert(AgentState { jsonl_file: old, session_id: OLD_SESSION.into(), ..agent(1) });
    rename_agent(&mut fx.world, AgentRename { agent_id: 1, name: "web", is_chosen: Some(true) }).expect("取得了名字");
    let mut sent = Sent::on(&fx.world.store);
    on_session_clear(
        &mut fx.world,
        SessionClear { agent_id: 1, new_session_id: NEW_SESSION.into(), new_transcript_path: Some(PathBuf::from(&new)), is_clear },
    );
    let names = read_display_names(&fx.world.paths);
    let name_of = |session: &str| names.session(session).map(|entry| entry.name.clone());
    let messages = sent.take();
    let changes = messages.iter().filter(|m| m["type"] == "agentSessionChanged").cloned().collect();
    let broadcast = messages.into_iter().filter(|m| m["type"] == "agentNames").map(|m| m["agents"]["1"].clone()).collect();
    NamesAfterSwitch { old: name_of(OLD_SESSION), new: name_of(NEW_SESSION), broadcast, changes }
}

fn session_change(is_clear: bool) -> Value {
    json!({ "type": "agentSessionChanged", "agentId": 1, "previousSessionId": OLD_SESSION, "sessionId": NEW_SESSION, "cleared": is_clear })
}

#[test]
fn clear_carries_the_name_to_the_new_session() {
    let names = names_after_switch(true);
    assert_eq!((names.old, names.new.as_deref()), (None, Some("web")));
    assert_eq!(names.changes, vec![session_change(true)]);
    assert_eq!(names.broadcast, vec![json!({ "sessionId": NEW_SESSION, "name": "web", "chosen": true })]);
}

#[test]
fn resuming_another_conversation_does_not_take_the_name_along() {
    let names = names_after_switch(false);
    assert_eq!((names.old.as_deref(), names.new), (Some("web"), None));
    assert_eq!(names.changes, vec![session_change(false)]);
}

#[test]
fn session_resume_makes_the_transcript_adoptable_again() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let path = fx.file("r.jsonl", "");
    let now = fx.world.scheduler.now_ms();
    fx.world.transcript.dismissal.dismiss(crate::transcript::dismissal::At { path: Path::new(&path), now });
    fx.world.transcript.known_jsonl_files.insert(&path);
    on_session_resume(&mut fx.world, Path::new(&path));
    assert!(!fx.world.transcript.dismissal.is_dismissed(crate::transcript::dismissal::At { path: Path::new(&path), now }));
    assert!(!fx.world.transcript.known_jsonl_files.contains(&path));
}

#[test]
fn stop_cancels_every_periodic_scan_and_dispose_removes_the_agents() {
    let mut fx = Fixture::new(TestProvider::new(None));
    let dir = fx.dir.path().to_path_buf();
    start_project_scan(&mut fx.world, &dir);
    start_external_scanning(&mut fx.world, &dir);
    start_external_scanning(&mut fx.world, &dir);
    start_stale_check(&mut fx.world);
    let scans = &fx.world.transcript.scans;
    let timers: Vec<_> = [scans.project, scans.external, scans.stale, scans.ended, scans.paused_spawns].into_iter().flatten().collect();
    assert_eq!(timers.len(), 5);
    fx.world.store.insert(agent(1));
    stop(&mut fx.world);
    assert!(timers.iter().all(|t| !fx.world.scheduler.is_live(*t)));
    assert!(fx.world.store.has(1));
    assert!(fx.world.transcript.link_calls.contains(&LinkCall::DisposeHooks));
    dispose(&mut fx.world);
    assert!(fx.world.store.is_empty());
}

// ── 背景 agent（backgroundAgents.test.ts）──

const SPAWN: &str = "toolu_spawn";

fn sub_tool_use() -> String {
    json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "id": "toolu_sub", "name": "Edit", "input": {}}]}})
        .to_string()
}

fn sub_tool_result() -> String {
    json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": "toolu_sub"}]}}).to_string()
}

struct Background {
    fx: Fixture,
    sidecar: String,
    sent: Sent,
}

/// lead（agent 1）＋一份 sidecar（`name` 有值＝隊友）。
fn background(name: Option<&str>, sidecar_lines: &[String]) -> Background {
    let mut fx = Fixture::new(TestProvider::with_team());
    let text: String = sidecar_lines.iter().map(|l| format!("{l}\n")).collect();
    let sidecar = fx.file("agent-a4cb.jsonl", &text);
    fx.provider.team.as_ref().unwrap().teammates.lock().unwrap().push(TeammateTranscript {
        jsonl_path: PathBuf::from(&sidecar),
        teammate_name: name.unwrap_or("").into(),
        tool_use_id: Some(SPAWN.into()),
        name: name.map(str::to_owned),
        ..TeammateTranscript::default()
    });
    fx.world.store.insert(AgentState { is_external: true, ..agent(1) });
    let sent = Sent::on(&fx.world.store);
    Background { fx, sidecar, sent }
}

fn spawn_and_launch(bg: &mut Background) {
    bg.fx.feed(1, &tool_use(SPAWN, "Agent", json!({})));
    bg.fx.feed(1, &launch_line(SPAWN, "task-1"));
}

#[test]
fn an_unnamed_spawn_is_watched_in_the_shadow_store_not_given_a_character() {
    let mut bg = background(None, &[]);
    spawn_and_launch(&mut bg);
    assert!(bg.fx.world.store.get(1).unwrap().background_spawns.contains_key(SPAWN));
    assert_eq!(bg.fx.world.store.len(), 1);
    assert!(subagents::is_watching(&bg.fx.world, Path::new(&bg.sidecar)));
    let messages = bg.sent.take();
    assert!(!messages.iter().any(|m| m["type"] == "subagentClear"));
    assert!(messages.iter().any(|m| m["type"] == "agentToolStart" && m["toolId"] == SPAWN && m["runInBackground"] == true));
    // 存檔裡沒有影子 agent
    assert_eq!(bg.fx.adapter.agents.lock().unwrap().len(), 1);
}

#[test]
fn the_shadow_transcript_becomes_subagent_messages_keyed_to_the_spawn_tool() {
    let mut bg = background(None, &[sub_tool_use(), sub_tool_result()]);
    spawn_and_launch(&mut bg);
    let messages = bg.sent.take();
    let start = messages.iter().find(|m| m["type"] == "subagentToolStart").expect("subagentToolStart");
    assert_eq!(*start, json!({"type": "subagentToolStart", "id": 1, "parentToolId": SPAWN, "toolId": "toolu_sub", "status": "Using Edit"}));
    // 子工具的 done 留到子 agent 的回合結束才送（不然子角色每個工具邊界都閃一下）
    bg.fx.world.advance_time(TOOL_DONE_DELAY_MS + 100);
    let later = bg.sent.take();
    assert!(!later.iter().any(|m| m["type"] == "subagentToolDone"));
    assert!(messages.iter().chain(&later).all(|m| m["id"].as_u64().is_none_or(|id| id < u64::from(subagents::SHADOW_ID_BASE))));
}

#[test]
fn sub_tools_are_done_when_the_shadow_turn_ends_with_or_without_results() {
    for lines in [vec![sub_tool_use(), sub_tool_result(), turn_end()], vec![sub_tool_use(), turn_end()]] {
        let mut bg = background(None, &lines);
        spawn_and_launch(&mut bg);
        let done = bg.sent.take().into_iter().find(|m| m["type"] == "subagentToolDone").expect("subagentToolDone");
        assert_eq!(done, json!({"type": "subagentToolDone", "id": 1, "parentToolId": SPAWN, "toolId": "toolu_sub"}));
    }
}

#[test]
fn shadow_timers_are_translated_too() {
    // 子 agent 純文字回覆後的閒置計時器在影子 store 廣播 waiting；翻譯要跟著把還活著的子工具送 done。
    // （影子 agent 有 lead，跟 TS 一樣不跑猜測式的允許計時器。）
    let text = json!({"type": "assistant", "message": {"content": [{"type": "text", "text": "好了"}]}}).to_string();
    let mut bg = background(None, &[sub_tool_use(), sub_tool_result(), text]);
    spawn_and_launch(&mut bg);
    bg.sent.take();
    bg.fx.world.advance_time(crate::core::constants::TEXT_IDLE_DELAY_MS);
    assert_eq!(
        bg.sent.take(),
        vec![json!({"type": "subagentToolDone", "id": 1, "parentToolId": SPAWN, "toolId": "toolu_sub"})]
    );
}

#[test]
fn the_completion_notice_stops_the_shadow_watch() {
    let mut bg = background(None, &[]);
    spawn_and_launch(&mut bg);
    bg.fx.feed(1, &finished_notice(&[SPAWN], &[]));
    assert!(!subagents::is_watching(&bg.fx.world, Path::new(&bg.sidecar)));
    assert!(bg.fx.world.store.get(1).unwrap().background_spawns.is_empty());
}

#[test]
fn a_rescan_does_not_watch_twice() {
    let mut bg = background(None, &[]);
    spawn_and_launch(&mut bg);
    watcher::scan_for_background_agent_files(&mut bg.fx.world, 1);
    watcher::scan_for_background_agent_files(&mut bg.fx.world, 1);
    assert_eq!(bg.fx.world.transcript.shadow.store.len(), 1);
}

#[test]
fn a_named_spawn_becomes_a_teammate_and_badges_the_lead() {
    let mut bg = background(Some("researcher"), &[]);
    spawn_and_launch(&mut bg);
    let teammate = bg.fx.world.store.agents().values().find(|a| a.lead_agent_id == Some(1)).cloned().expect("隊友");
    assert_eq!(teammate.agent_name.as_deref(), Some("researcher"));
    assert_eq!(teammate.spawn_tool_use_id.as_deref(), Some(SPAWN));
    assert_eq!(teammate.session_id, "session-1", "跟 lead 共用 session");
    assert_eq!(bg.fx.world.store.get(1).unwrap().is_team_lead, Some(true));
    assert_eq!(bg.fx.world.store.get(1).unwrap().team_name, None);
    assert!(bg.sent.take().iter().any(|m| m["type"] == "subagentClear" && m["parentToolId"] == SPAWN));
    assert!(bg.fx.world.transcript.link_calls.is_empty(), "不登記路由");

    // 回合結束不再重送（不然會多一個子角色）
    bg.fx.feed(1, &tool_use("fg", "Bash", json!({})));
    bg.sent.take();
    bg.fx.feed(1, &turn_end());
    assert!(!bg.sent.take().iter().any(|m| m["type"] == "agentToolStart" && m["toolId"] == SPAWN));

    // 完成通知移除隊友，lead 的 LEAD 標記拿掉
    bg.fx.feed(1, &finished_notice(&[], &["task-1"]));
    assert_eq!(bg.fx.world.store.len(), 1);
    assert_eq!(bg.fx.world.store.get(1).unwrap().is_team_lead, None);
}

#[test]
fn an_interim_notice_leaves_the_teammate_in_the_office() {
    let mut bg = background(Some("researcher"), &[]);
    spawn_and_launch(&mut bg);
    bg.fx.feed(1, &interim_notice(&[SPAWN], &[], None));
    assert_eq!(bg.fx.world.store.len(), 2);
}

#[test]
fn a_sidecar_matching_no_live_spawn_is_ignored() {
    let mut bg = background(Some("x"), &[]);
    bg.fx.feed(1, &tool_use("other", "Agent", json!({})));
    bg.fx.feed(1, &launch_line("other", "task-9"));
    assert_eq!(bg.fx.world.store.len(), 1);
    assert_eq!(bg.fx.world.transcript.shadow.store.len(), 0);
}

#[test]
fn a_foreground_spawn_is_watched_while_open_and_released_when_it_completes() {
    let mut bg = background(Some("named"), &[]);
    bg.fx.feed(1, &tool_use(SPAWN, "Agent", json!({"run_in_background": false})));
    watcher::scan_for_background_agent_files(&mut bg.fx.world, 1);
    assert!(subagents::is_watching(&bg.fx.world, Path::new(&bg.sidecar)), "前景 spawn 是這一輪的工作：監看，不變成隊友");
    assert_eq!(bg.fx.world.store.len(), 1);
    bg.fx.feed(1, &crate::transcript::test_support::tool_result(SPAWN));
    assert!(!subagents::is_watching(&bg.fx.world, Path::new(&bg.sidecar)));
}

#[test]
fn the_lead_session_ending_stops_its_shadow_watches() {
    let mut bg = background(None, &[]);
    spawn_and_launch(&mut bg);
    on_session_end(&mut bg.fx.world, SessionEnd { agent_id: 1, reason: "other".into() });
    assert_eq!(bg.fx.world.transcript.shadow.store.len(), 0);
}

// ── 暫停太久的背景 agent ──

#[test]
fn a_paused_spawn_that_stays_quiet_is_ended() {
    let mut bg = background(None, &[]);
    spawn_and_launch(&mut bg);
    let now = bg.fx.world.scheduler.now_ms();
    bg.fx.feed(1, &interim_notice(&[SPAWN], &[], Some(now)));
    // sidecar 的修改時間（真實時間）比手動時鐘晚，會被當成「之後寫過」：改成暫停之前
    let before = std::time::UNIX_EPOCH + std::time::Duration::from_millis(now - 1000);
    std::fs::File::options().write(true).open(&bg.sidecar).and_then(|f| f.set_modified(before)).unwrap();
    start_stale_check(&mut bg.fx.world);
    bg.sent.take();
    bg.fx.world.advance_time(PAUSED_SPAWN_END_MS);
    bg.fx.world.advance_time(crate::core::constants::PAUSED_SPAWN_CHECK_INTERVAL_MS);
    assert!(bg.fx.world.store.get(1).unwrap().background_spawns.is_empty());
    assert!(bg.sent.take().iter().any(|m| m["type"] == "subagentClear" && m["parentToolId"] == SPAWN));
}

#[test]
fn a_paused_spawn_that_wrote_again_is_resumed() {
    let mut bg = background(None, &[]);
    spawn_and_launch(&mut bg);
    let now = bg.fx.world.scheduler.now_ms();
    bg.fx.feed(1, &interim_notice(&[SPAWN], &[], Some(now)));
    // sidecar 的修改時間是真實時間，遠晚於暫停時間＝之後寫過
    end_quiet_paused_spawns(&mut bg.fx.world);
    let spawns = &bg.fx.world.store.get(1).unwrap().background_spawns;
    assert_eq!(spawns.get(SPAWN).map(|s| s.paused_at), Some(None));
}
