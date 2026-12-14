//! 讀 Claude Code 的對話紀錄（~/.claude/projects/<工作資料夾編碼>/<sessionId>.jsonl），取出 agent「最後一則回覆」。
//! 跨 agent 傳成果（交接、回覆）用它：比終端機畫面乾淨，沒有選單、狀態列等 UI 雜訊，也不受畫面寬度與捲動範圍影響。
//! 小程式與 pixel-agents-mcp 共用這一份（#[path] 引入）。

use std::{
    io::{Read, Seek, SeekFrom},
    path::PathBuf,
};

use serde_json::Value;

use crate::office::{Agent, Office};

/// 只讀檔案最後這麼多位元組：紀錄可能很大，最後一則回覆一定在尾端
const TAIL_BYTES: u64 = 2 << 20;
const SESSION_EXTENSION: &str = "jsonl";

fn projects_dir() -> Option<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    Some(PathBuf::from(home).join(".claude").join("projects"))
}

/// sessionId 會拿來組檔名，先確認格式（UUID），避免被塞進路徑
fn is_session_id(id: &str) -> bool {
    id.len() == 36 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

/// 一則 assistant 紀錄裡的文字（text 區塊接起來）；只有工具呼叫、沒有文字的回 None
fn text_of(entry: &Value) -> Option<String> {
    let content = &entry["message"]["content"];
    let text = match content {
        Value::String(text) => text.clone(),
        Value::Array(blocks) => blocks.iter().filter(|block| block["type"] == "text").filter_map(|block| block["text"].as_str()).collect::<Vec<_>>().join("\n"),
        _ => String::new(),
    };
    let trimmed = text.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// 紀錄（每行一個 JSON）裡最後一則有文字的 assistant 回覆。
/// 子代理（isSidechain）的回覆不算；從尾端讀時第一行可能被截斷，解析失敗的行直接略過
pub fn last_reply(jsonl: &str) -> Option<String> {
    jsonl
        .lines()
        .rev()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|entry| entry["type"] == "assistant" && entry["isSidechain"] != true)
        .find_map(|entry| text_of(&entry))
}

pub(crate) fn find_transcript(session_id: &str) -> Option<PathBuf> {
    if !is_session_id(session_id) {
        return None;
    }
    std::fs::read_dir(projects_dir()?)
        .ok()?
        .flatten()
        .map(|folder| folder.path().join(format!("{session_id}.{SESSION_EXTENSION}")))
        .find(|path| path.is_file())
}

pub(crate) fn read_tail(path: &PathBuf) -> Option<String> {
    let mut file = std::fs::File::open(path).ok()?;
    let length = file.metadata().ok()?.len();
    file.seek(SeekFrom::Start(length.saturating_sub(TAIL_BYTES))).ok()?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// Claude Code 的工作資料夾編碼：英文字母與數字以外都換成 -（見 chats.rs）
fn encode(name: &str) -> String {
    name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

/// 紀錄資料夾（編碼後的完整路徑）是不是屬於這個資料夾名稱：以「-資料夾名」結尾。
/// agent 只知道資料夾的最後一段名稱，所以只能這樣比
fn is_folder_of(project_dir_name: &str, directory_name: &str) -> bool {
    !directory_name.is_empty() && project_dir_name.ends_with(&format!("-{}", encode(directory_name)))
}

/// 這個資料夾名稱在 office 裡只有一個 agent 才能用名稱推測紀錄；兩個以上就分不出誰是誰，不猜
fn is_only_agent_in_folder(agent: &Agent, office: &Office) -> bool {
    agent.directory_name.is_some() && office.agents.values().filter(|other| other.directory_name == agent.directory_name).count() == 1
}

/// 該資料夾名稱底下最近寫入的對話紀錄的 sessionId
fn newest_session_in(directory_name: &str) -> Option<String> {
    let modified = |path: &PathBuf| std::fs::metadata(path).and_then(|meta| meta.modified()).ok();
    std::fs::read_dir(projects_dir()?)
        .ok()?
        .flatten()
        .filter(|folder| is_folder_of(&folder.file_name().to_string_lossy(), directory_name))
        .flat_map(|folder| std::fs::read_dir(folder.path()).into_iter().flatten().flatten().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == SESSION_EXTENSION))
        .filter_map(|path| Some((modified(&path)?, path)))
        .max_by_key(|(time, _)| *time)
        .and_then(|(_, path)| Some(path.file_stem()?.to_str()?.to_owned()))
}

/// agent 的 sessionId：pixel-agents 的對話清單有就用；沒有（資料夾不在「+」選單的專案清單裡）時，
/// 同名資料夾只有它一個 agent 就取該資料夾最新的紀錄
pub fn session_of(agent: &Agent, office: &Office) -> Option<String> {
    if let Some(session_id) = &agent.session_id {
        return Some(session_id.clone());
    }
    if !is_only_agent_in_folder(agent, office) {
        return None;
    }
    newest_session_in(agent.directory_name.as_deref()?)
}

/// 某個對話最後一則回覆；找不到紀錄、還沒回覆過都回 None
pub fn read_last_reply(session_id: &str) -> Option<String> {
    last_reply(&read_tail(&find_transcript(session_id)?)?)
}

/// 交出成果時要送的內容：優先用對話紀錄的最後一則回覆，拿不到才退回終端機最後幾行
pub fn latest_result(agent: &Agent, office: &Office, terminal_lines: usize) -> Result<String, String> {
    if let Some(reply) = session_of(agent, office).as_deref().and_then(read_last_reply) {
        return Ok(reply);
    }
    crate::terminal::read_output(agent.id, terminal_lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn line(value: Value) -> String {
        value.to_string()
    }

    #[test]
    fn picks_the_last_assistant_text() {
        let jsonl = [
            line(json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": "第一則" }] } })),
            line(json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": "做完了" }, { "type": "text", "text": "測試都過" }] } })),
            line(json!({ "type": "ai-title", "aiTitle": "標題" })),
        ]
        .join("\n");
        assert_eq!(last_reply(&jsonl).as_deref(), Some("做完了\n測試都過"));
    }

    #[test]
    fn skips_tool_only_entries_sidechains_and_truncated_lines() {
        let jsonl = [
            "not json（尾端讀取時被截斷的第一行）".to_string(),
            line(json!({ "type": "assistant", "message": { "content": [{ "type": "text", "text": "主線的回覆" }] } })),
            line(json!({ "type": "assistant", "isSidechain": true, "message": { "content": [{ "type": "text", "text": "子代理的回覆" }] } })),
            line(json!({ "type": "assistant", "message": { "content": [{ "type": "tool_use", "name": "Bash" }] } })),
            line(json!({ "type": "user", "message": { "content": "使用者的話" } })),
        ]
        .join("\n");
        assert_eq!(last_reply(&jsonl).as_deref(), Some("主線的回覆"));
    }

    #[test]
    fn returns_none_without_any_reply() {
        assert_eq!(last_reply(""), None);
        assert_eq!(last_reply(&line(json!({ "type": "user", "message": { "content": "hi" } }))), None);
    }

    #[test]
    fn matches_project_folders_by_trailing_name() {
        assert!(is_folder_of("C--Users-user-scratchpad-work-a", "work-a"));
        assert!(is_folder_of("C--Users-user-Desktop-my-app", "my app"));
        assert!(!is_folder_of("C--Users-user-scratchpad-network-a", "work-a"));
        assert!(!is_folder_of("C--Users-user-scratchpad-work-b", "work-a"));
        assert!(!is_folder_of("anything", ""));
    }

    #[test]
    fn guesses_a_session_only_when_the_folder_name_is_unique() {
        let agent = |id, folder: &str| {
            let mut agent = Agent::with_id(id);
            agent.directory_name = Some(folder.to_string());
            agent
        };
        let office_of = |agents: Vec<Agent>| Office { agents: agents.into_iter().map(|agent| (agent.id, agent)).collect(), ..Office::default() };
        let alone = office_of(vec![agent(1, "work-a"), agent(2, "work-b")]);
        assert!(is_only_agent_in_folder(&alone.agents[&1], &alone));
        let shared = office_of(vec![agent(1, "work-a"), agent(2, "work-a")]);
        assert!(!is_only_agent_in_folder(&shared.agents[&1], &shared));
        let unnamed = office_of(vec![Agent::with_id(1)]);
        assert!(!is_only_agent_in_folder(&unnamed.agents[&1], &unnamed));
    }

    #[test]
    fn only_accepts_uuid_session_ids() {
        assert!(is_session_id("0f1e2d3c-4b5a-6978-8796-a5b4c3d2e1f0"));
        assert!(!is_session_id("..\\..\\secret"));
        assert!(!is_session_id("short"));
    }
}
