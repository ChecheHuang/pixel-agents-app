//! `__tests__/claude.test.ts` 與 `contextUsage.test.ts`（contextWindowForModel）的移植。

use super::*;
use crate::core::provider::LaunchOptions;
use serde_json::json;

fn provider_at(home: &Path) -> ClaudeProvider {
    ClaudeProvider::new(Arc::new(AppPaths::new(home.to_path_buf())))
}

fn provider() -> ClaudeProvider {
    provider_at(Path::new("/nonexistent-home"))
}

fn normalize(value: Value) -> Option<NormalizedHookEvent> {
    normalize_claude_hook_event(value.as_object().expect("物件"), 1_700_000_000_000)
}

fn event(value: Value) -> AgentEvent {
    normalize(value).expect("有事件").event
}

#[test]
fn identity() {
    let claude = provider();
    assert_eq!(claude.id(), "claude");
    assert_eq!(claude.display_name(), "Claude Code");
    assert_eq!(claude.protocol_version(), 1);
    assert!(claude.subagent_tool_names().contains("Task") && claude.subagent_tool_names().contains("Agent"));
    for tool in ["Read", "Grep", "Glob", "WebFetch", "WebSearch"] {
        assert!(claude.reading_tools().contains(tool));
    }
    assert!(!claude.reading_tools().contains("Edit"));
    assert_eq!(claude.team().map(|t| t.provider_id().to_owned()).as_deref(), Some("claude"));
    assert!(claude.usage_report_parser().is_some());
    assert_eq!(claude.consent_disclosure().headline, "還有一件事：hooks！");
}

#[test]
fn ignores_events_without_name_session_or_kind() {
    assert_eq!(normalize(json!({ "session_id": "x" })), None);
    assert_eq!(normalize(json!({ "hook_event_name": "Stop" })), None);
    assert_eq!(normalize(json!({ "hook_event_name": "SomethingWeird", "session_id": "x" })), None);
    assert_eq!(normalize(json!({ "hook_event_name": "UserPromptSubmit", "session_id": "x" })), None);
    assert_eq!(normalize(json!({ "hook_event_name": "TaskCreated", "session_id": "x", "subject": "Code review" })), None);
    assert_eq!(normalize(json!({ "hook_event_name": "Notification", "session_id": "x", "notification_type": "other" })), None);
}

#[test]
fn pre_tool_use_becomes_a_tool_start() {
    let normalized = normalize(json!({ "hook_event_name": "PreToolUse", "session_id": "sess-1", "tool_name": "Read", "tool_input": { "file_path": "/foo.ts" } }))
        .expect("有事件");
    assert_eq!(normalized.session_id, "sess-1");
    assert_eq!(
        normalized.event,
        AgentEvent::ToolStart {
            tool_id: "hook-1700000000000".into(),
            tool_name: "Read".into(),
            input: Some(json!({ "file_path": "/foo.ts" })),
            run_in_background: Some(false),
        }
    );
    let background = event(json!({ "hook_event_name": "PreToolUse", "session_id": "s", "tool_name": "Agent", "tool_input": { "run_in_background": true } }));
    assert!(matches!(background, AgentEvent::ToolStart { run_in_background: Some(true), .. }));
    let no_input = event(json!({ "hook_event_name": "PreToolUse", "session_id": "s", "tool_input": "x" }));
    assert!(matches!(no_input, AgentEvent::ToolStart { ref tool_name, input: Some(ref i), .. } if tool_name.is_empty() && *i == json!({})));
}

#[test]
fn only_the_main_agents_own_commands_report_success_or_failure() {
    let failed_of = |extra: serde_json::Value| {
        let mut raw = json!({ "hook_event_name": "PostToolUseFailure", "session_id": "s", "tool_name": "Bash" });
        raw.as_object_mut().expect("物件").extend(extra.as_object().expect("物件").clone());
        match event(raw) {
            AgentEvent::ToolEnd { command_failed, .. } => command_failed,
            other => panic!("應該是 ToolEnd：{other:?}"),
        }
    };
    assert_eq!(failed_of(json!({})), Some(true));
    assert_eq!(failed_of(json!({ "tool_name": "PowerShell" })), Some(true));
    assert_eq!(failed_of(json!({ "hook_event_name": "PostToolUse" })), Some(false));
    assert_eq!(failed_of(json!({ "tool_name": "Read" })), None);
    assert_eq!(failed_of(json!({ "agent_id": "sub-1" })), None);
    assert_eq!(failed_of(json!({ "is_interrupt": true })), None);
}

#[test]
fn ends_stops_and_notifications() {
    for name in ["PostToolUse", "PostToolUseFailure"] {
        assert_eq!(event(json!({ "hook_event_name": name, "session_id": "s" })), AgentEvent::ToolEnd { tool_id: "current".into(), command_failed: None });
    }
    assert_eq!(event(json!({ "hook_event_name": "Stop", "session_id": "s" })), AgentEvent::TurnEnd { awaiting_input: None });
    assert_eq!(event(json!({ "hook_event_name": "PermissionRequest", "session_id": "s" })), AgentEvent::PermissionRequest);
    assert_eq!(
        event(json!({ "hook_event_name": "Notification", "session_id": "s", "notification_type": "permission_prompt" })),
        AgentEvent::PermissionRequest
    );
    assert_eq!(
        event(json!({ "hook_event_name": "Notification", "session_id": "s", "notification_type": "idle_prompt" })),
        AgentEvent::TurnEnd { awaiting_input: Some(true) }
    );
}

#[test]
fn subagent_events() {
    let raw = json!({ "hook_event_name": "SubagentStart", "session_id": "s", "agent_type": "web-researcher" });
    assert_eq!(
        event(raw.clone()),
        AgentEvent::SubagentStart {
            parent_tool_id: "current".into(),
            tool_id: "hook-sub-web-researcher-1700000000000".into(),
            tool_name: "web-researcher".into(),
            input: Some(raw),
            run_in_background: Some(false),
        }
    );
    assert!(matches!(event(json!({ "hook_event_name": "SubagentStart", "session_id": "s" })), AgentEvent::SubagentStart { ref tool_name, .. } if tool_name == "unknown"));
    assert_eq!(
        event(json!({ "hook_event_name": "SubagentStop", "session_id": "s" })),
        AgentEvent::SubagentEnd { parent_tool_id: "current".into(), tool_id: "current".into(), agent_transcript_path: None }
    );
    assert_eq!(
        event(json!({ "hook_event_name": "SubagentStop", "session_id": "s", "agent_id": "a123", "agent_transcript_path": "/p/s/subagents/agent-a123.jsonl" })),
        AgentEvent::SubagentEnd { parent_tool_id: "current".into(), tool_id: "current".into(), agent_transcript_path: Some("/p/s/subagents/agent-a123.jsonl".into()) }
    );
    assert_eq!(
        event(json!({ "hook_event_name": "TeammateIdle", "session_id": "s", "agent_type": "x" })),
        AgentEvent::SubagentTurnEnd { parent_tool_id: "current".into(), reason: SubagentTurnEndReason::Idle }
    );
    assert_eq!(
        event(json!({ "hook_event_name": "TaskCompleted", "session_id": "s", "subject": "Code review" })),
        AgentEvent::SubagentTurnEnd { parent_tool_id: "current".into(), reason: SubagentTurnEndReason::Completed }
    );
}

#[test]
fn session_start_and_end() {
    assert_eq!(
        event(json!({ "hook_event_name": "SessionStart", "session_id": "s", "source": "startup", "transcript_path": "/Users/x/.claude/projects/foo/s.jsonl", "cwd": "/Users/x/work" })),
        AgentEvent::SessionStart {
            source: Some("startup".into()),
            transcript_path: Some("/Users/x/.claude/projects/foo/s.jsonl".into()),
            cwd: Some("/Users/x/work".into()),
        }
    );
    assert_eq!(event(json!({ "hook_event_name": "SessionEnd", "session_id": "s", "reason": "clear" })), AgentEvent::SessionEnd { reason: Some("clear".into()) });
}

#[test]
fn formats_tool_status() {
    assert_eq!(format_tool_status("Read", Some(&json!({ "file_path": "/a/b.ts" }))), "讀取 b.ts");
    assert_eq!(format_tool_status("Task", Some(&json!({ "description": "Code review" }))), "子任務：Code review");
    assert_eq!(format_tool_status("Agent", Some(&json!({ "description": "Research" }))), "子任務：Research");
    assert_eq!(format_tool_status("Agent", Some(&json!({}))), "Running subtask");
    assert_eq!(format_tool_status("FancyTool", Some(&json!({}))), "使用 FancyTool");
    assert_eq!(format_tool_status("Read", None), "讀取 ");
    assert_eq!(format_tool_status("Bash", Some(&json!({ "command": "x".repeat(31) }))), format!("執行：{}…", "x".repeat(30)));
    assert_eq!(format_tool_status("Bash", Some(&json!({ "command": "ls" }))), "執行：ls");
    assert_eq!(format_tool_status("TeamCreate", Some(&json!({ "team_name": "t" }))), "Creating team: t");
    assert_eq!(format_tool_status("SendMessage", Some(&json!({}))), "Sending message");
    assert_eq!(format_tool_status("SendMessage", Some(&json!({ "recipient": "bob" }))), "-> bob");
    assert_eq!(format_tool_status("Edit", Some(&json!({ "file_path": "/a/dir/" }))), "編輯 dir");
}

#[cfg(windows)]
#[test]
fn basename_understands_backslashes_on_windows() {
    assert_eq!(format_tool_status("Write", Some(&json!({ "file_path": "C:\\work\\a.rs" }))), "寫入 a.rs");
}

#[test]
fn truncation_counts_utf16_units() {
    assert_eq!(truncate_utf16("abc", 2), "ab");
    assert_eq!(truncate_utf16("字字字", 2), "字字");
    // emoji 是兩個單位：放不下就整個不要（JS 會切出半個代理字元，這裡不會）
    assert_eq!(truncate_utf16("a😀", 2), "a");
    assert_eq!(truncate_utf16("", 5), "");
}

#[test]
fn context_windows() {
    let claude = provider();
    for model in ["claude-opus-5", "claude-sonnet-5", "claude-fable-5", "claude-opus-4-8"] {
        assert_eq!(claude.context_window_for_model(Some(model)), Some(1_000_000), "{model}");
    }
    for model in ["claude-haiku-4-5-20251001", "claude-3-5-sonnet-20241022", "claude-opus-4-1-20250805"] {
        assert_eq!(claude.context_window_for_model(Some(model)), Some(200_000), "{model}");
    }
    assert_eq!(claude.context_window_for_model(None), None);
    assert_eq!(claude.context_window_for_model(Some("<synthetic>")), None);
}

#[test]
fn launch_commands() {
    let claude = provider();
    let launch = |options| claude.build_launch_command(&LaunchRequest { session_id: "id-1", cwd: Path::new("/w"), options });
    assert_eq!(
        launch(LaunchOptions::default()),
        LaunchCommand { command: "claude".into(), args: vec!["--session-id".into(), "id-1".into()], env: vec![("PWD".into(), "/w".into())] }
    );
    assert_eq!(
        launch(LaunchOptions { bypass_permissions: true, resume: true }).args,
        vec!["--resume".to_owned(), "id-1".to_owned(), "--dangerously-skip-permissions".to_owned()]
    );
}

#[test]
fn session_dirs_keep_a_missing_path_as_given() {
    let home = tempfile::tempdir().expect("暫存資料夾");
    let claude = provider_at(home.path());
    let missing = home.path().join("no-such-dir").join("x");
    let expected = home.path().join(".claude").join("projects").join(normalize_project_path(&missing.to_string_lossy()));
    assert_eq!(claude.session_dirs(&missing), vec![expected]);
    assert_eq!(claude.all_session_roots(), vec![home.path().join(".claude").join("projects")]);
}

#[test]
fn session_dirs_find_a_folder_whose_case_differs() {
    let home = tempfile::tempdir().expect("暫存資料夾");
    let claude = provider_at(home.path());
    let projects = home.path().join(".claude").join("projects");
    std::fs::create_dir_all(projects.join("C--Work-App")).expect("建得了");
    let dirs = claude.session_dirs(Path::new("c:\\work\\app"));
    // Windows 與 Mac 的檔案系統不分大小寫，完全相同的檢查就會成立（回傳的是要求的大小寫，跟 TS 一樣）；比對時不分大小寫。
    let lower = |p: &Path| p.to_string_lossy().to_lowercase();
    assert_eq!(dirs.iter().map(|d| lower(d)).collect::<Vec<_>>(), vec![lower(&projects.join("C--Work-App"))]);
    #[cfg(target_os = "linux")]
    assert_eq!(dirs, vec![projects.join("C--Work-App")]);
}

#[cfg(unix)]
#[test]
fn session_dirs_put_the_symlink_resolved_path_first() {
    let root = tempfile::tempdir().expect("暫存資料夾");
    let root_path = std::fs::canonicalize(root.path()).expect("解析得了");
    let real = root_path.join("real");
    let link = root_path.join("link");
    std::fs::create_dir(&real).expect("建得了");
    std::os::unix::fs::symlink(&real, &link).expect("連結得了");
    let claude = provider_at(&root_path);
    let dir_of = |p: &Path| root_path.join(".claude").join("projects").join(normalize_project_path(&p.to_string_lossy()));
    assert_eq!(claude.session_dirs(&link), vec![dir_of(&real), dir_of(&link)]);
    assert_eq!(claude.session_dirs(&real), vec![dir_of(&real)]);
}
