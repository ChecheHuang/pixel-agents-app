//! 還在跑的 Claude session：`claude/liveSessions.ts`。每個執行中的 CLI 會寫 `~/.claude/sessions/<pid>.json`
//! （session id 與工作資料夾）；檔案可能比程序活得久，所以還要確認 pid 還活著（`core::registry::is_process_alive`）。

use std::path::Path;

use serde_json::Value;

use crate::core::paths::AppPaths;
use crate::core::provider::LiveSession;
use crate::core::registry::is_process_alive;

/// 工作資料夾 → `~/.claude/projects` 底下的資料夾名（去掉結尾分隔符號，英數以外都換成 `-`）。
/// 以 UTF-16 單位替換（JS 的 regex 沒有 u 旗標）：一個 BMP 以外的字元會變成兩個 `-`，跟 Claude 一樣。
pub fn project_dir_name_of(cwd: &str) -> String {
    cwd.trim_end_matches(['/', '\\'])
        .chars()
        .flat_map(|c| {
            let replacement = if c.is_ascii_alphanumeric() { c } else { '-' };
            std::iter::repeat_n(replacement, if c.is_ascii_alphanumeric() { 1 } else { c.len_utf16() })
        })
        .collect()
}

/// 一筆 `<pid>.json` 記錄；不是有效的 session 回 None。
pub fn live_session_of(record: &Value) -> Option<LiveSession> {
    let session_id = record.get("sessionId")?.as_str().filter(|s| !s.is_empty())?;
    let cwd = record.get("cwd").and_then(Value::as_str).unwrap_or("");
    Some(LiveSession { session_id: session_id.to_owned(), project_dir_name: project_dir_name_of(cwd) })
}

/// `<數字>.json` 的 pid。
fn record_pid(name: &str) -> Option<u32> {
    let digits = name.strip_suffix(".json")?;
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())).then(|| digits.parse().ok()).flatten()
}

pub struct ReadLiveSessions<'a> {
    pub sessions_dir: &'a Path,
    pub is_alive: &'a dyn Fn(u32) -> bool,
}

/// 指定資料夾與「pid 活著嗎」的版本（測試用假的判斷）。
pub fn read_live_sessions_in(request: ReadLiveSessions<'_>) -> Option<Vec<LiveSession>> {
    let entries = std::fs::read_dir(request.sessions_dir).ok()?;
    let mut names: Vec<String> = entries.filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    // readdir 的順序不保證；排序讓結果穩定。
    names.sort();
    Some(
        names
            .iter()
            .filter(|name| record_pid(name).is_some_and(|pid| (request.is_alive)(pid)))
            .filter_map(|name| {
                // 寫到一半、或列出後就被刪掉：略過。
                let text = std::fs::read_to_string(request.sessions_dir.join(name)).ok()?;
                live_session_of(&serde_json::from_str(&text).ok()?)
            })
            .collect(),
    )
}

/// None＝沒有 sessions 資料夾（舊版 CLI，不知道哪些結束了）。
pub fn read_live_sessions(paths: &AppPaths) -> Option<Vec<LiveSession>> {
    read_live_sessions_in(ReadLiveSessions { sessions_dir: &paths.claude_dir().join("sessions"), is_alive: &is_process_alive })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn names_the_transcript_folder_like_claude() {
        assert_eq!(project_dir_name_of("C:\\work\\pixel-agents-app\\"), "C--work-pixel-agents-app");
        assert_eq!(project_dir_name_of("/home/me/a.b"), "-home-me-a-b");
        assert_eq!(project_dir_name_of("/x/工作"), "-x---");
    }

    #[test]
    fn lists_running_sessions_skipping_dead_and_unreadable_records() {
        let dir = tempfile::tempdir().expect("暫存資料夾");
        std::fs::write(dir.path().join("10.json"), json!({ "sessionId": "a", "cwd": "C:\\work\\app" }).to_string()).expect("寫得了");
        std::fs::write(dir.path().join("20.json"), json!({ "sessionId": "b", "cwd": "C:\\work\\web" }).to_string()).expect("寫得了");
        std::fs::write(dir.path().join("30.json"), "{ half").expect("寫得了");
        std::fs::write(dir.path().join("notes.txt"), "x").expect("寫得了");
        let running = |pid: u32| pid == 10 || pid == 30;
        assert_eq!(
            read_live_sessions_in(ReadLiveSessions { sessions_dir: dir.path(), is_alive: &running }),
            Some(vec![LiveSession { session_id: "a".into(), project_dir_name: "C--work-app".into() }])
        );
        assert_eq!(live_session_of(&json!({ "cwd": "C:\\work\\app" })), None);
    }

    #[test]
    fn knows_nothing_without_a_record_folder() {
        let dir = tempfile::tempdir().expect("暫存資料夾");
        assert_eq!(read_live_sessions_in(ReadLiveSessions { sessions_dir: &dir.path().join("missing"), is_alive: &|_| true }), None);
    }
}
