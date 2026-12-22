//! 工坊改成在同一個程序裡呼叫 server 之後要用的唯讀查詢（新增的，TS 沒有對應）。
//!
//! 見 `docs/takeover-inventory.md` §1：工坊現在自己讀對話紀錄找 cwd 與最後一則回覆（`src/transcript.rs`），
//! 之後改問這裡。
//!
//! 2026-12-22 評估後**先不接**：工坊讀最後一則回覆是按需（交接、收件匣打開時）而非常駐，server 也沒有把回覆文字留在記憶體，
//! 改問 server 一樣要讀同一個檔尾，只省掉找檔案的一次 `read_dir`；工坊的 Rust 要在程序內呼叫還得從 `backend.rs` 拿 context。
//! MCP 原本要靠「同資料夾最新的紀錄」猜 session，現在改從 `agentNames` 拿每個 agent 確切的 session id（見 `persistence::display_names`）。

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::core::agent::AgentState;
use crate::core::messages::AgentId;
use crate::core::world::World;

/// 找 cwd 只看檔頭這麼多：cwd 在每一筆對話紀錄都有，第一筆通常就在前幾 KB。
const CWD_HEAD_BYTES: u64 = 64 * 1024;
/// 找最後一則回覆只看檔尾這麼多（跟工坊 `transcript.rs::last_reply` 一樣）：回覆再長也很少超過。
const LAST_REPLY_TAIL_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentTranscriptInfo {
    pub session_id: String,
    /// 只靠 hook 的 agent 沒有對話紀錄。
    pub transcript_path: Option<PathBuf>,
    /// 對話紀錄裡記的工作資料夾；只靠 hook 的 agent 用它的 project_dir（認領時就是 hook 的 cwd）。讀不到是 None。
    pub cwd: Option<PathBuf>,
    pub is_external: bool,
}

/// 一個 agent 的 session、對話紀錄、cwd、是否外部。會讀對話紀錄的檔頭找 cwd。
pub fn agent_info(world: &World, agent_id: AgentId) -> Option<AgentTranscriptInfo> {
    let agent = world.store.get(agent_id)?;
    Some(info_of(agent))
}

fn info_of(agent: &AgentState) -> AgentTranscriptInfo {
    let transcript_path = (!agent.hooks_only && !agent.jsonl_file.is_empty()).then(|| PathBuf::from(&agent.jsonl_file));
    let cwd = match &transcript_path {
        None => (!agent.project_dir.is_empty()).then(|| PathBuf::from(&agent.project_dir)),
        Some(path) => read_head(path).ok().and_then(|text| transcript_cwd(&text)),
    };
    AgentTranscriptInfo { session_id: agent.session_id.clone(), transcript_path, cwd, is_external: agent.is_external }
}

fn read_head(path: &Path) -> std::io::Result<String> {
    let mut bytes = Vec::new();
    File::open(path)?.take(CWD_HEAD_BYTES).read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// 對話紀錄文字裡第一筆有字串 `cwd` 的紀錄的 cwd。
pub fn transcript_cwd(text: &str) -> Option<PathBuf> {
    text.lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find_map(|record| record.get("cwd").and_then(Value::as_str).filter(|cwd| !cwd.is_empty()).map(PathBuf::from))
}

/// 對話紀錄文字裡最後一則主線（非 sidechain）assistant 回覆的文字：text 區塊以換行接起來、去頭尾空白；
/// content 是字串也算。只有工具呼叫（沒有文字）的紀錄跳過；解析失敗的行跳過（檔尾可能寫到一半）。
pub fn last_assistant_reply(text: &str) -> Option<String> {
    text.lines().rev().filter_map(|line| serde_json::from_str::<Value>(line).ok()).find_map(|record| reply_text(&record))
}

fn reply_text(record: &Value) -> Option<String> {
    if record.get("type").and_then(Value::as_str) != Some("assistant") {
        return None;
    }
    if record.get("isSidechain").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let text = match record.get("message").and_then(|m| m.get("content"))? {
        Value::String(text) => text.trim().to_owned(),
        Value::Array(blocks) => blocks
            .iter()
            .filter(|b| b.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect::<Vec<_>>()
            .join("\n")
            .trim()
            .to_owned(),
        _ => return None,
    };
    (!text.is_empty()).then_some(text)
}

/// 讀對話紀錄檔尾，找最後一則回覆。檔案讀不到回 Err（呼叫端決定要不要當成沒有回覆）。
pub fn last_assistant_reply_in(path: &Path) -> std::io::Result<Option<String>> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    let start = size.saturating_sub(LAST_REPLY_TAIL_BYTES);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    // 從檔案中間開始時第一行是殘行，丟掉。
    let text = if start > 0 { text.split_once('\n').map_or("", |(_, rest)| rest) } else { &text };
    Ok(last_assistant_reply(text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::agent::{test_support::agent, AgentInit};
    use crate::core::world::test_support::test_world;
    use serde_json::json;

    fn line(value: Value) -> String {
        format!("{value}\n")
    }

    #[test]
    fn last_reply_skips_sidechain_tool_only_and_broken_lines() {
        let text = [
            line(json!({"type":"assistant","message":{"content":[{"type":"text","text":"  第一則  "}]}})),
            line(json!({"type":"assistant","message":{"content":[{"type":"text","text":"甲"},{"type":"tool_use","id":"t"},{"type":"text","text":"乙"}]}})),
            line(json!({"type":"assistant","message":{"content":[{"type":"tool_use","id":"t2"}]}})),
            line(json!({"type":"assistant","isSidechain":true,"message":{"content":[{"type":"text","text":"子 agent"}]}})),
            line(json!({"type":"user","message":{"content":"hi"}})),
            "{\"type\":\"assistant\",\"mess".to_owned(),
        ]
        .concat();
        assert_eq!(last_assistant_reply(&text).as_deref(), Some("甲\n乙"));
    }

    #[test]
    fn last_reply_accepts_string_content_and_none_when_missing() {
        let text = line(json!({"type":"assistant","message":{"content":" 好 "}}));
        assert_eq!(last_assistant_reply(&text).as_deref(), Some("好"));
        assert_eq!(last_assistant_reply(&line(json!({"type":"user","message":{"content":"x"}}))), None);
        assert_eq!(last_assistant_reply(""), None);
    }

    #[test]
    fn last_reply_in_file_drops_the_partial_first_line_of_the_tail() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.jsonl");
        std::fs::write(&path, line(json!({"type":"assistant","message":{"content":"尾"}}))).unwrap();
        assert_eq!(last_assistant_reply_in(&path).unwrap().as_deref(), Some("尾"));
        assert!(last_assistant_reply_in(&dir.path().join("missing.jsonl")).is_err());
    }

    #[test]
    fn cwd_is_the_first_record_that_has_one() {
        let text = [line(json!({"type":"summary"})), line(json!({"type":"user","cwd":"C:/a"})), line(json!({"cwd":"C:/b"}))].concat();
        assert_eq!(transcript_cwd(&text), Some(PathBuf::from("C:/a")));
        assert_eq!(transcript_cwd("not json\n"), None);
    }

    #[test]
    fn agent_info_reads_cwd_from_the_transcript() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("abc.jsonl");
        std::fs::write(&path, line(json!({"type":"user","cwd":"C:/work/app"}))).unwrap();
        let mut world = test_world();
        world.store.insert(AgentState {
            is_external: true,
            ..AgentState::new(AgentInit {
                id: 1,
                session_id: "abc".into(),
                project_dir: dir.path().to_string_lossy().into_owned(),
                jsonl_file: path.to_string_lossy().into_owned(),
                is_external: true,
            })
        });
        let info = agent_info(&world, 1).unwrap();
        assert_eq!(
            info,
            AgentTranscriptInfo {
                session_id: "abc".into(),
                transcript_path: Some(path.clone()),
                cwd: Some(PathBuf::from("C:/work/app")),
                is_external: true,
            }
        );
        assert_eq!(agent_info(&world, 2), None);
    }

    #[test]
    fn hooks_only_agent_has_no_transcript_and_uses_its_project_dir() {
        let mut world = test_world();
        world.store.insert(AgentState {
            hooks_only: true,
            jsonl_file: String::new(),
            project_dir: "C:/work/cwd".into(),
            ..agent(3)
        });
        let info = agent_info(&world, 3).unwrap();
        assert_eq!(info.transcript_path, None);
        assert_eq!(info.cwd, Some(PathBuf::from("C:/work/cwd")));
        assert!(!info.is_external);
        assert_eq!(info.session_id, "session-3");
    }

    #[test]
    fn missing_transcript_gives_no_cwd() {
        let mut world = test_world();
        world.store.insert(agent(4));
        assert_eq!(agent_info(&world, 4).unwrap().cwd, None);
    }
}
