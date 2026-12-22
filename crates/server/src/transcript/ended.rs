//! 外部 agent 的 CLI 是否已結束：`endedSessions.ts`（已完整搬完）。
//!
//! 從工坊外認領的 agent，只在那個 session 的程序還在跑時留在辦公室。程序被關掉（關掉終端機或編輯器）時沒有任何
//! hook 會通知，而剛寫完最後一筆的對話紀錄看起來跟活著的一樣，所以要靠提供者回報「哪些 session 還在跑」
//! （`HookProvider::live_sessions`）來判斷。

use std::collections::BTreeSet;
use std::path::Path;

use crate::core::messages::AgentId;
use crate::core::provider::LiveSession;

#[derive(Clone, Copy)]
pub struct SessionQuery<'a> {
    pub session_id: &'a str,
    pub project_dir: &'a Path,
    pub live: &'a [LiveSession],
    /// 辦公室裡所有 agent（含內部的）的 session id。
    pub claimed: &'a BTreeSet<String>,
}

/// agent 背後的 session 是否還在跑。先比 session id；CLI 在同一個程序裡換了新 session（紀錄還沒跟上的 /clear）時，
/// 改比資料夾——但只認沒有任何 agent 認領的 session，不然已結束的 session 會靠同資料夾的另一個 agent 續命。
pub fn is_session_running(query: SessionQuery<'_>) -> bool {
    if query.live.iter().any(|session| session.session_id == query.session_id) {
        return true;
    }
    let folder = query.project_dir.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    query
        .live
        .iter()
        .any(|session| !query.claimed.contains(&session.session_id) && session.project_dir_name == folder)
}

#[derive(Clone, Copy)]
pub struct EndedChecks<'a> {
    pub ended: &'a [AgentId],
    pub ended_before: &'a BTreeSet<AgentId>,
}

/// 這次與上一次檢查都判定結束的 agent：session 的紀錄可能比它的啟動或 /clear 晚一點，一次沒看到不算數。
pub fn confirm_ended(checks: EndedChecks<'_>) -> Vec<AgentId> {
    checks.ended.iter().copied().filter(|id| checks.ended_before.contains(id)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn live(session_id: &str, dir: &str) -> LiveSession {
        LiveSession { session_id: session_id.into(), project_dir_name: dir.into() }
    }

    #[test]
    fn running_when_the_session_id_is_live() {
        let sessions = [live("s1", "C--work-a")];
        let claimed = BTreeSet::new();
        let query = SessionQuery { session_id: "s1", project_dir: Path::new("/p/C--work-b"), live: &sessions, claimed: &claimed };
        assert!(is_session_running(query));
    }

    #[test]
    fn a_moved_on_cli_counts_by_folder_only_when_unclaimed() {
        let sessions = [live("new", "C--work-a")];
        let unclaimed = BTreeSet::new();
        let by_folder = SessionQuery { session_id: "old", project_dir: Path::new("/p/C--work-a"), live: &sessions, claimed: &unclaimed };
        assert!(is_session_running(by_folder));
        let claimed: BTreeSet<String> = ["new".to_owned()].into_iter().collect();
        assert!(!is_session_running(SessionQuery { claimed: &claimed, ..by_folder }));
    }

    #[test]
    fn ended_when_nothing_matches() {
        let sessions = [live("x", "other")];
        let claimed = BTreeSet::new();
        let query = SessionQuery { session_id: "s1", project_dir: Path::new("/p/C--work-a"), live: &sessions, claimed: &claimed };
        assert!(!is_session_running(query));
    }

    #[test]
    fn confirms_only_ids_ended_twice_in_a_row() {
        let before: BTreeSet<AgentId> = [1, 3].into_iter().collect();
        assert_eq!(confirm_ended(EndedChecks { ended: &[1, 2, 3], ended_before: &before }), vec![1, 3]);
        assert!(confirm_ended(EndedChecks { ended: &[], ended_before: &before }).is_empty());
    }
}
