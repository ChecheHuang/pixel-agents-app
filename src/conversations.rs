//! 「最近」清單右鍵刪除對話：把 Claude Code 的對話紀錄（~/.claude/projects/<專案>/<sessionId>.jsonl，
//! 以及同名的子代理資料夾）移到資源回收筒，刪錯了還能還原。pixel-agents 定期重讀清單，檔案不見就會從清單消失。

use std::path::{Path, PathBuf};

fn projects_dir() -> Option<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    Some(PathBuf::from(home).join(".claude").join("projects"))
}

/// sessionId 是 UUID；只收 16 進位與「-」，擋掉路徑字元
fn is_session_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

/// 回傳移到回收筒的項目數；紀錄檔本來就不在回 0，不算失敗（不然畫面上那一列永遠拿不掉）
#[tauri::command]
pub async fn delete_conversation(session_id: String) -> Result<usize, String> {
    tauri::async_runtime::spawn_blocking(move || delete_conversation_now(session_id)).await.map_err(|e| e.to_string())?
}

/// delete_conversation 的本體：會讀檔或查系統，所以在背景執行緒跑，不佔住其他指令共用的執行緒
fn delete_conversation_now(session_id: String) -> Result<usize, String> {
    if !is_session_id(&session_id) {
        return Err(format!("對話 id 格式不對：{session_id}"));
    }
    let projects = projects_dir().ok_or("找不到 Claude Code 的資料夾")?;
    let targets = record_paths(&projects, &session_id)?;
    if targets.is_empty() {
        return Ok(0);
    }
    trash::delete_all(&targets).map_err(|e| format!("移到資源回收筒失敗：{e}"))?;
    Ok(targets.len())
}

/// 這個對話留在硬碟上的紀錄檔與子代理資料夾；都不在就是空的
fn record_paths(projects: &Path, session_id: &str) -> Result<Vec<PathBuf>, String> {
    let paths = std::fs::read_dir(projects)
        .map_err(|e| format!("讀不到 {}：{e}", projects.display()))?
        .flatten()
        .map(|project| project.path())
        .flat_map(|project| [project.join(format!("{session_id}.jsonl")), project.join(session_id)])
        .filter(|path| path.exists())
        .collect();
    Ok(paths)
}

#[cfg(test)]
mod tests {
    use super::{is_session_id, record_paths};

    #[test]
    fn accepts_only_uuid_like_ids() {
        assert!(is_session_id("3a5bf79a-a5c8-4d97-b8b9-059b501c15d8"));
        assert!(!is_session_id(""));
        assert!(!is_session_id("../secret"));
        assert!(!is_session_id("a/b"));
    }

    #[test]
    fn a_conversation_without_records_has_nothing_to_delete() {
        const KEPT: &str = "3a5bf79a-a5c8-4d97-b8b9-059b501c15d8";
        const GONE: &str = "11111111-1111-4111-8111-111111111111";
        let projects = std::env::temp_dir().join(format!("pa-conversation-records-{}", std::process::id()));
        let project = projects.join("C--work");
        std::fs::create_dir_all(&project).unwrap();
        let record = project.join(format!("{KEPT}.jsonl"));
        std::fs::write(&record, "{}").unwrap();
        assert_eq!(record_paths(&projects, KEPT), Ok(vec![record]));
        assert_eq!(record_paths(&projects, GONE), Ok(vec![]));
        std::fs::remove_dir_all(&projects).ok();
    }
}
