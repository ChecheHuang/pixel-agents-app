//! 還在跑的 Claude session：`claude/liveSessions.ts`。每個執行中的 CLI 會寫 `~/.claude/sessions/<pid>.json`
//! （session id 與工作資料夾）；檔案可能比程序活得久，所以還要確認 pid 還活著（`core::registry::is_process_alive`）。

use crate::core::paths::AppPaths;
use crate::core::provider::LiveSession;

/// 工作資料夾 → `~/.claude/projects` 底下的資料夾名（去掉結尾分隔符號，英數以外都換成 `-`）。
pub fn project_dir_name_of(cwd: &str) -> String {
    let _ = cwd;
    todo!("hooks 區塊")
}

/// None＝沒有 sessions 資料夾（舊版 CLI）。
pub fn read_live_sessions(paths: &AppPaths) -> Option<Vec<LiveSession>> {
    let _ = paths;
    todo!("hooks 區塊")
}
