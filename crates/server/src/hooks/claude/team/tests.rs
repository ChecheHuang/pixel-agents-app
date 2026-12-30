//! `__tests__/claudeTeamProvider.test.ts` 的移植。家目錄一律是暫存資料夾。

use super::*;
use serde_json::json;

fn provider_at(home: &Path) -> ClaudeTeamProvider {
    ClaudeTeamProvider::new(Arc::new(AppPaths::new(home.to_path_buf())))
}

fn provider() -> ClaudeTeamProvider {
    provider_at(Path::new("/nonexistent-home"))
}

fn object(value: Value) -> Map<String, Value> {
    value.as_object().cloned().expect("物件")
}

#[test]
fn identity() {
    let team = provider();
    assert_eq!(team.provider_id(), "claude");
    assert!(team.teammate_spawn_tools().contains("Agent"));
    assert!(team.within_turn_subagent_tools().contains("Task"));
}

#[test]
fn teammate_spawn_calls_need_agent_with_a_true_background_flag() {
    let cases = [
        ("Agent", json!({ "run_in_background": true }), true),
        ("Agent", json!({ "run_in_background": false }), false),
        ("Agent", json!({}), false),
        ("Agent", json!({ "run_in_background": "true" }), false),
        ("Agent", json!({ "run_in_background": 1 }), false),
        ("Task", json!({ "run_in_background": true }), false),
        ("Read", json!({}), false),
        ("WebSearch", json!({ "run_in_background": true }), false),
    ];
    for (tool, input, expected) in cases {
        let input = object(input);
        assert_eq!(provider().is_teammate_spawn_call(&ToolCallQuery { tool_name: tool, input: &input }), expected, "{tool} {input:?}");
    }
}

#[test]
fn teammate_name_from_event() {
    let team = provider();
    let name = |value: Value| team.extract_teammate_name_from_event(&object(value));
    assert_eq!(name(json!({ "teammate_name": "web-researcher" })).as_deref(), Some("web-researcher"));
    assert_eq!(name(json!({ "agent_type": "web-researcher" })).as_deref(), Some("web-researcher"));
    assert_eq!(name(json!({ "teammate_name": "web-researcher", "agent_type": "legacy" })).as_deref(), Some("web-researcher"));
    assert_eq!(name(json!({ "teammate_name": 42, "agent_type": "web-researcher" })).as_deref(), Some("web-researcher"));
    assert_eq!(name(json!({})), None);
    assert_eq!(name(json!({ "teammate_name": null, "agent_type": 42 })), None);
}

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().expect("有上層")).expect("建得了資料夾");
    std::fs::write(path, text).expect("寫得了");
}

struct Discover<'a> {
    team: &'a ClaudeTeamProvider,
    root: &'a Path,
    lead: &'a str,
    team_name: Option<&'a str>,
}

fn discover(request: Discover<'_>) -> Vec<TeammateTranscript> {
    request.team.discover_teammates(&DiscoverTeammatesRequest {
        project_dir: request.root,
        lead_session_id: request.lead,
        team_name: request.team_name,
    })
}

#[test]
fn discovers_sidecar_teammates() {
    let dir = tempfile::tempdir().expect("暫存資料夾");
    let team = provider();
    assert!(discover(Discover { team: &team, root: dir.path(), lead: "nonexistent", team_name: None }).is_empty());
    let sess = dir.path().join("sess-1").join("subagents");
    write(&sess.join("orphan.jsonl"), "{}");
    assert!(discover(Discover { team: &team, root: dir.path(), lead: "sess-1", team_name: None }).is_empty());
    write(&sess.join("agent-a.jsonl"), "");
    write(
        &sess.join("agent-a.meta.json"),
        r#"{"agentType":"general-purpose","toolUseId":"toolu_1","description":"Write a haiku","name":"ghost-writer"}"#,
    );
    write(&sess.join("agent-b.jsonl"), "");
    write(&sess.join("agent-b.meta.json"), r#"{"agentType":"code-reviewer","toolUseId":"toolu_2","name":42}"#);
    assert_eq!(
        discover(Discover { team: &team, root: dir.path(), lead: "sess-1", team_name: None }),
        vec![
            TeammateTranscript {
                jsonl_path: sess.join("agent-a.jsonl"),
                teammate_name: "general-purpose".into(),
                session_id: None,
                tool_use_id: Some("toolu_1".into()),
                task_id: Some("a".into()),
                description: Some("Write a haiku".into()),
                name: Some("ghost-writer".into()),
            },
            TeammateTranscript {
                jsonl_path: sess.join("agent-b.jsonl"),
                teammate_name: "code-reviewer".into(),
                tool_use_id: Some("toolu_2".into()),
                task_id: Some("b".into()),
                ..TeammateTranscript::default()
            },
        ]
    );
}

const LEAD: &str = "11111111-1111-4111-8111-111111111111";
const MATE: &str = "22222222-2222-4222-8222-222222222222";
const TEAM: &str = "session-abc12345";

fn lines(values: &[Value]) -> String {
    values.iter().map(|v| format!("{v}\n")).collect()
}

/// 新版 harness 寫的隊友對話紀錄：先是沒有標記的設定紀錄，第一筆 user 紀錄才有標記。
fn teammate_file(root: &Path, team_name: &str, agent: &str) {
    let body = lines(&[
        json!({ "type": "agent-setting", "agentSetting": "general-purpose", "sessionId": MATE }),
        json!({ "type": "mode", "mode": "default" }),
        json!({ "type": "user", "teamName": team_name, "agentName": agent, "message": { "role": "user", "content": "go" } }),
    ]);
    write(&root.join(format!("{MATE}.jsonl")), &body);
}

#[test]
fn discovers_tagged_top_level_sessions() {
    let dir = tempfile::tempdir().expect("暫存資料夾");
    let team = provider();
    write(&dir.path().join(format!("{LEAD}.jsonl")), &lines(&[json!({ "type": "user", "message": { "role": "user", "content": "hi" } })]));
    teammate_file(dir.path(), TEAM, "wa-research");
    assert_eq!(
        discover(Discover { team: &team, root: dir.path(), lead: LEAD, team_name: Some(TEAM) }),
        vec![TeammateTranscript {
            jsonl_path: dir.path().join(format!("{MATE}.jsonl")),
            teammate_name: "wa-research".into(),
            session_id: Some(MATE.into()),
            ..TeammateTranscript::default()
        }]
    );
    assert!(discover(Discover { team: &team, root: dir.path(), lead: LEAD, team_name: Some("session-other000") }).is_empty());
    assert!(discover(Discover { team: &team, root: dir.path(), lead: LEAD, team_name: None }).is_empty());
}

#[test]
fn rechecks_settings_only_files_later() {
    let dir = tempfile::tempdir().expect("暫存資料夾");
    let team = provider();
    let file = dir.path().join(format!("{MATE}.jsonl"));
    let setting = json!({ "type": "agent-setting", "agentSetting": "general-purpose" });
    write(&file, &lines(std::slice::from_ref(&setting)));
    assert!(discover(Discover { team: &team, root: dir.path(), lead: LEAD, team_name: Some(TEAM) }).is_empty());
    let tagged = json!({ "type": "user", "teamName": TEAM, "agentName": "late-bloomer", "message": { "role": "user", "content": "go" } });
    write(&file, &lines(&[setting, tagged]));
    let names: Vec<String> =
        discover(Discover { team: &team, root: dir.path(), lead: LEAD, team_name: Some(TEAM) }).into_iter().map(|t| t.teammate_name).collect();
    assert_eq!(names, vec!["late-bloomer"]);
}

#[test]
fn combines_old_and_new_style() {
    let dir = tempfile::tempdir().expect("暫存資料夾");
    let team = provider();
    let sess = dir.path().join(LEAD).join("subagents");
    write(&sess.join("agent-a.jsonl"), "");
    write(&sess.join("agent-a.meta.json"), r#"{"agentType":"web-researcher"}"#);
    teammate_file(dir.path(), TEAM, "wa-research");
    let found = discover(Discover { team: &team, root: dir.path(), lead: LEAD, team_name: Some(TEAM) });
    let mut names: Vec<&str> = found.iter().map(|t| t.teammate_name.as_str()).collect();
    names.sort_unstable();
    assert_eq!(names, vec!["wa-research", "web-researcher"]);
    assert_eq!(found.iter().find(|t| t.teammate_name == "web-researcher").and_then(|t| t.session_id.clone()), None);
}

#[test]
fn spawn_results_name_the_teammate_and_team() {
    let team = provider();
    let text = "Spawned successfully. (This tool result is internal metadata.)\nagent_id: wa-broadcast-safety-research@session-029c4a18\nname: wa-broadcast-safety-research";
    let expected = Some(TeammateSpawn { teammate_name: "wa-broadcast-safety-research".into(), team_name: "session-029c4a18".into() });
    let extract = |tool: &str, content: Value| team.extract_teammate_spawn_from_tool_result(&ToolResultQuery { tool_name: tool, result_content: &content });
    assert_eq!(extract("Agent", json!([{ "type": "text", "text": text }])), expected);
    assert_eq!(extract("Agent", json!(text)), expected);
    assert_eq!(extract("Task", json!(text)), None);
    assert_eq!(extract("Read", json!(text)), None);
    assert_eq!(extract("Agent", json!([{ "type": "text", "text": "Async agent launched successfully." }])), None);
    assert_eq!(extract("Agent", Value::Null), None);
}

/// `fixtures/taskNotifications.ts` 的 finishedNotice。
fn finished_notice(task_id: &str, tool_use_id: Option<&str>) -> String {
    let tool = tool_use_id.map(|id| format!("<tool-use-id>{id}</tool-use-id>\n")).unwrap_or_default();
    format!(
        "<task-notification>\n<task-id>{task_id}</task-id>\n{tool}<output-file>/tmp/claude-501/tasks/{task_id}.output</output-file>\n<status>completed</status>\n<summary>Agent \"Apply review to layer 1\" finished</summary>\n<note>A task-notification fires each time this agent stops with no live background children of its own. The user can send it another message and resume it, so the same task-id may notify more than once.</note>\n<result>This agent's report was delivered to you as a message from \"{task_id}\" (its SubagentHandback call). Read it there; it is not repeated here.\n</result>\n<usage><total_tokens>40211</total_tokens><tool_uses>31</tool_uses><duration_ms>180000</duration_ms></usage>\n</task-notification>"
    )
}

/// `fixtures/taskNotifications.ts` 的 interimNotice。
fn interim_notice(task_id: &str) -> String {
    format!(
        "<task-notification>\n<task-id>{task_id}</task-id>\n<output-file>/tmp/claude-501/tasks/{task_id}.output</output-file>\n<status>completed</status>\n<summary>Agent \"Rebase layers 2-8 on 1\" is waiting on its own background work</summary>\n<note>This agent stopped with background work of its own still running. It may resume on its own when that work completes or reports, and the same task-id notifies again if it does; the result below may be interim.</note>\n<result>This agent has not reported yet: it is waiting on its own background work and will deliver its report through SubagentHandback when that finishes.\n</result>\n<usage><total_tokens>81234</total_tokens><tool_uses>57</tool_uses><duration_ms>242000</duration_ms></usage>\n</task-notification>"
    )
}

fn enqueue(content: Value, extra: Value) -> Map<String, Value> {
    let mut record = object(json!({ "type": "queue-operation", "operation": "enqueue", "content": content }));
    record.extend(object(extra));
    record
}

#[test]
fn reads_spawn_notices() {
    let team = provider();
    let notices = |content: &str| team.read_spawn_notices(&enqueue(json!(content), json!({}))).map(|n| n.notices);
    assert_eq!(
        notices(&finished_notice("a942476d03fdc3ca7", Some("toolu_01JxVt"))),
        Some(vec![SpawnNotice { tool_ids: vec!["toolu_01JxVt".into()], task_ids: vec!["a942476d03fdc3ca7".into()], interim: false }])
    );
    let crash = "<task-notification><task-id>a1</task-id><task-id>a2</task-id><status>stopped</status></task-notification>";
    assert_eq!(notices(crash), Some(vec![SpawnNotice { tool_ids: vec![], task_ids: vec!["a1".into(), "a2".into()], interim: false }]));
    let both = format!("{}\n{}", interim_notice("a38d0d28707132000"), finished_notice("b1", None));
    let flags: Vec<(Vec<String>, bool)> = notices(&both).expect("有通知").into_iter().map(|n| (n.task_ids, n.interim)).collect();
    assert_eq!(flags, vec![(vec!["a38d0d28707132000".to_owned()], true), (vec!["b1".to_owned()], false)]);
    assert_eq!(notices("<task-notification> <task-id>a1</task-id> <output>done</output>").map(|n| n[0].interim), Some(false));
}

#[test]
fn spawn_notices_carry_a_valid_timestamp() {
    let team = provider();
    let at = |extra: Value| team.read_spawn_notices(&enqueue(json!("x"), extra)).and_then(|n| n.at);
    // Date.parse('2026-10-29T20:58:11.963Z')
    assert_eq!(at(json!({ "timestamp": "2026-10-29T20:58:11.963Z" })), Some(1_793_307_491_963));
    assert_eq!(at(json!({})), None);
    assert_eq!(at(json!({ "timestamp": "nope" })), None);
    let read = |value: Value| team.read_spawn_notices(&object(value));
    assert_eq!(read(json!({ "type": "queue-operation", "operation": "dequeue", "content": "x" })), None);
    assert_eq!(read(json!({ "type": "user", "operation": "enqueue", "content": "x" })), None);
    assert_eq!(team.read_spawn_notices(&enqueue(json!([]), json!({}))), None);
    assert_eq!(read(json!({ "type": "queue-operation", "operation": "enqueue" })), None);
}

#[test]
fn tool_result_ids_and_named_spawns() {
    let team = provider();
    let record = object(json!({ "type": "user", "message": { "content": [
        { "type": "tool_result", "tool_use_id": "toolu_a", "content": "ok" },
        { "type": "text", "text": "hi" },
        null,
        { "type": "tool_result", "tool_use_id": "toolu_b", "content": [] }
    ] } }));
    assert_eq!(team.tool_result_ids(&record), vec!["toolu_a", "toolu_b"]);
    assert!(team.tool_result_ids(&object(json!({ "type": "user", "message": { "content": "hi" } }))).is_empty());
    let names = |input: Value| team.names_teammate(&ToolCallQuery { tool_name: "Agent", input: &object(input) });
    assert!(names(json!({ "name": "impl", "run_in_background": true })));
    assert!(names(json!({ "name": "impl" })));
    assert!(!names(json!({ "name": "impl", "run_in_background": false })));
    assert!(!names(json!({ "name": "" })));
    assert!(!names(json!({})));
}

#[test]
fn background_agent_launches() {
    let team = provider();
    let extract =
        |tool: &str, content: Value| team.extract_background_agent_from_tool_result(&ToolResultQuery { tool_name: tool, result_content: &content });
    assert_eq!(
        extract("Agent", json!([{ "type": "text", "text": "Async agent launched successfully.\nagentId: a4cb86c99458dbe55" }])),
        Some(BackgroundAgentLaunch { task_id: Some("a4cb86c99458dbe55".into()) })
    );
    assert_eq!(
        extract("SendMessage", json!(r#"{"success":true,"message":"Resuming agent impl-07","resumedAgentId":"ad19f2"}"#)),
        Some(BackgroundAgentLaunch { task_id: Some("ad19f2".into()) })
    );
    assert_eq!(extract("Agent", json!("Spawned successfully.")), None);
    assert_eq!(extract("SendMessage", json!(r#"{"success":true,"message":"Message sent"}"#)), None);
    assert_eq!(extract("Read", json!("Async agent launched successfully.")), None);
}

#[test]
fn team_metadata_for_session() {
    let dir = tempfile::tempdir().expect("暫存資料夾");
    let team = provider();
    assert_eq!(team.team_metadata_for_session(&dir.path().join("missing.jsonl")), None);
    let cases = [
        (lines(&[json!({ "other": "value" })]), None),
        (
            lines(&[json!({ "teamName": "research", "agentName": "web-researcher" }), json!({ "other": "x" })]),
            Some(TeamMetadata { team_name: "research".into(), agent_name: Some("web-researcher".into()) }),
        ),
        (lines(&[json!({ "teamName": "research" })]), Some(TeamMetadata { team_name: "research".into(), agent_name: None })),
        (
            lines(&[
                json!({ "type": "agent-setting" }),
                json!({ "type": "mode" }),
                json!({ "type": "user", "teamName": "session-abc12345", "agentName": "researcher" }),
            ]),
            Some(TeamMetadata { team_name: "session-abc12345".into(), agent_name: Some("researcher".into()) }),
        ),
        (
            lines(&[json!({ "type": "mode" }), json!({ "type": "user", "message": {} }), json!({ "type": "assistant", "teamName": "too-late" })]),
            None,
        ),
    ];
    for (index, (body, expected)) in cases.into_iter().enumerate() {
        let file = dir.path().join(format!("{index}.jsonl"));
        write(&file, &body);
        assert_eq!(team.team_metadata_for_session(&file), expected, "{body}");
    }
}

#[test]
fn team_members_from_config() {
    let dir = tempfile::tempdir().expect("暫存資料夾");
    let team = provider_at(dir.path());
    assert_eq!(team.team_members("nonexistent"), None);
    let config = dir.path().join(".claude").join("teams").join("t1").join("config.json");
    let members = |value: &str| {
        write(&config, value);
        team.team_members("t1").map(|set| set.into_iter().collect::<Vec<_>>())
    };
    assert_eq!(
        members(r#"{"members":[{"name":"team-lead"},{"name":"web-researcher"}]}"#),
        Some(vec!["team-lead".into(), "web-researcher".into()])
    );
    assert_eq!(members("not json"), None);
    assert_eq!(
        members(r#"{"members":[{"name":"team-lead"},{"name":"still-running","isActive":true},{"name":"finished","isActive":false}]}"#),
        Some(vec!["still-running".into(), "team-lead".into()])
    );
    assert_eq!(
        members(r#"{"members":[{"name":"valid"},{"agentType":"no-name"},{"name":42},{"name":"also-valid"}]}"#),
        Some(vec!["also-valid".into(), "valid".into()])
    );
}

#[test]
fn team_metadata_from_record() {
    let team = provider();
    let read = |value: Value| team.team_metadata_from_record(&object(value));
    assert_eq!(
        read(json!({ "teamName": "research", "agentName": "web-researcher" })),
        Some(RecordTeamMetadata { team_name: Some("research".into()), agent_name: Some("web-researcher".into()) })
    );
    assert_eq!(read(json!({ "teamName": "research" })), Some(RecordTeamMetadata { team_name: Some("research".into()), agent_name: None }));
    assert_eq!(read(json!({})), None);
    assert_eq!(read(json!({ "teamName": 42 })), None);
}
