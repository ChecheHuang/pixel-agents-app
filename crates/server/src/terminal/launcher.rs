//! 「+ Agent」與「接續對話」：在 PTY 裡開 Claude 並放進辦公室。`terminal/standaloneAgentLauncher.ts` 的
//! `launchStandaloneAgent`、`admitTerminalAgent`、`startJsonlPoll`（`reattachTerminalAgents` 不搬，見 [`super`]）。
//!
//! 在 World 執行緒上執行（要建立 agent、分配 id、廣播）。流程（照 TS 的順序，廣播順序前端看得到）：
//! 1. 終端機不能用 → 記錯誤、回 None。
//! 2. session id：接續就用原本的，否則新的 UUID。`provider.build_launch_command`；`provider.session_dirs(cwd)` 取第一個
//!    當對話紀錄資料夾（接續時用它給的 transcript 路徑）。
//! 3. 取 id（`store.next_agent_id`，失敗時要退回）、找 cwd 對應的資料夾（persistence 區塊的
//!    `directories::directory_at`，主機資料夾是 [`crate::core::context::ServerContext::host_directory`]），
//!    建 AgentState（`is_external: false`、`directory_name` 是資料夾名稱，否則 cwd 的最後一段、`provider_id`、接續時的 `seat_id`）。
//!    接續時 `file_offset` 設成對話紀錄目前大小（不要重播歷史）。
//! 4. persistence 區塊的 `palette::assign_palette_if_needed`（帶 roster 選的角色與資料夾預設角色）。
//! 5. `TerminalSessions::create`（env：`terminal_env(inherited_env(...) + launch.env)`）；失敗就把 id 退回去、回 None。
//! 6. 放進辦公室：transcript 區塊的 `remember_transcript`（免得專案掃描把它當成 /clear 的新檔）、`store.insert`、
//!    hooks 區塊的 `register_session`、廣播 `terminalSessionOpened`。
//! 7. 程序結束時（`session.wait_exit()`，用 `world.scheduler.tokio_handle()` 開非同步工作等待，結束後 `exec` 回 World）：
//!    廣播 `terminalSessionClosed { agentId, exitCode }`；agent 還在的話 hooks `unregister_session`、transcript `close_agent`。
//! 8. transcript 區塊的 `watch_transcript_when_present`（取代 TS 每秒檢查檔案是否出現的 `startJsonlPoll`）。
//! 9. 不是接續的話 transcript 區塊的 `clear_context_usage`（新 session 的 context 從 0 開始）；設定目前 agent、`store.persist()`。
//!
//! 依賴：transcript（b）、hooks（c）、persistence（e）的公開函式；terminal 自己的 [`super::sessions`]、[`super::env`]。
//!
//! 要用真的 Claude 驗證：開新 agent、在指定資料夾開、接續舊對話（畫面從對話結尾開始、角色坐回原位）、
//! `bypassPermissions` 設定有帶到指令列、Claude 結束後角色消失。

use std::path::PathBuf;
use std::sync::Arc;

use crate::core::messages::AgentId;
use crate::core::world::World;

use super::sessions::{TerminalSessions, TerminalSize};

/// 接續一個過去的 session：同一個 id、同一份對話紀錄。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumeTarget {
    pub session_id: String,
    pub transcript: PathBuf,
    /// 那個 agent 原本坐的位子（還空著就坐回去）。
    pub seat_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LaunchOptions {
    /// 開在哪個資料夾；None＝主機資料夾。
    pub directory_path: Option<PathBuf>,
    /// 由呼叫端讀主機設定決定，不是辦公室裡每次選的。
    pub bypass_permissions: bool,
    /// 從角色名冊選的角色（palette 索引）；超出範圍或沒有就用資料夾預設，再不然隨機。
    pub palette: Option<u32>,
    pub resume: Option<ResumeTarget>,
    pub size: Option<TerminalSize>,
}

pub struct LaunchAgent<'a> {
    pub terminals: &'a Arc<TerminalSessions>,
    /// TS 的 `process.cwd()`（見 ServerContext::host_directory）。
    pub host_directory: &'a std::path::Path,
    pub options: LaunchOptions,
}

/// 開一個 agent，回傳它的 id；終端機不能用或開不起來時回 None（原因記在 log）。
pub fn launch_standalone_agent(world: &mut World, request: LaunchAgent<'_>) -> Option<AgentId> {
    let _ = (world, request);
    todo!("terminal 區塊")
}
