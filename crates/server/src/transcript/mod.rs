//! 區塊 (b) 對話紀錄：監看 Claude 的 JSONL 對話紀錄、解析成工具／狀態訊息、管理 agent 的生命週期
//! （認領外部 session、隊友、背景 agent、/clear、結束、重開後還原）。
//!
//! 取代的 TS 檔（`pixel-agents/server/src/`）：
//! - `agentRuntime.ts` → [`runtime`]（生命週期的總指揮；TS 用 setXxxCallback 把彼此接起來，這裡改成直接呼叫函式）
//! - `agentPersistence.ts` 的 `restoredAgentInit` → [`runtime`]（存檔那一半在 `core::agent`）
//! - `fileWatcher.ts` → [`watcher`]（1600 行，最大的一塊）
//! - `transcriptParser.ts` → [`parser`]
//! - `subagentWatch.ts` → [`subagents`]
//! - `backgroundSpawns.ts` → [`spawns`]（資料型別 `BackgroundSpawn` 在 `core::agent`）
//! - `dismissalTracker.ts` → [`dismissal`]
//! - `endedSessions.ts` → [`ended`]（已完整搬完）
//! - `contextUsage.ts` → [`context_usage`]
//!
//! 不搬：fileWatcher 的 `setTerminalAdapter`／VS Code 終端機認領（`core/src/terminalAdapter.ts`）、
//! `RuntimeLifecycleCallbacks`（只有 VS Code 的 adapter 註冊）。
//!
//! ## 其他區塊會呼叫的介面（本檔與 [`context_usage`]、[`parser`] 的 pub fn）
//!
//! - hooks 區塊（c）：hook 事件導致的生命週期反應 `on_*`、[`parser::notify_background_agent_completed`]、
//!   讀 [`TranscriptState::settings`] 的 `watch_all_sessions`。
//! - terminal 區塊（a）：[`remember_transcript`]、[`watch_transcript_when_present`]、[`close_agent`]、
//!   [`set_active_agent`]、[`context_usage::clear_context_usage`]。
//! - client 區塊（d）：[`close_agent`]、改 [`TranscriptState::settings`]、[`restore_external_agents`]。
//! - http 區塊（g，啟動與關閉）：[`start_project_scan`]、[`start_external_scanning`]、[`start_stale_check`]、
//!   [`restore_external_agents`]、[`dispose`]、[`context_usage::apply_reported_context`]。
//!
//! ## 實作注意
//!
//! - **事件優先，不要輪詢**：TS 用 `fs.watch`＋每 500ms／1s 的輪詢補漏（Windows 的 fs.watch 會漏事件）。這裡用
//!   notify 8 監看對話紀錄所在的資料夾（不是每個檔案各開一個 watcher），事件進來再 `exec` 回 World 讀新的行。
//!   掃描新 session（每 1s／3s）、stale 檢查（30s）、ended 檢查（5s）、暫停的背景 agent（30s）這些週期工作
//!   照 TS 的間隔用 `world.scheduler.every`，但要先確認 notify 能不能取代（例如新檔案出現就是 Create 事件）。
//!   notify 在 Windows 用 ReadDirectoryChangesW，事件可靠，但寫入很頻繁時會合併；讀檔一律從 `file_offset`
//!   讀到檔尾，不要依賴事件次數。
//! - 讀檔是同步的、在 World 執行緒上（跟 Node 一樣），每次只讀新增的部分；整個 `~/.claude/projects` 的掃描要放
//!   `spawn_blocking`，結果再送回 World（見 CLAUDE.md：那個資料夾可能有好幾百 MB）。
//! - 行緩衝是位元組（`AgentState::line_buffer`），湊滿一行才解碼（修掉 Node 把多位元組字元切壞的問題）。
//! - 所有 `Date.now()` 改用 `world.scheduler.now_ms()`，測試才能控制時間。
//! - 路徑比對一律用 `core::path_key`（Windows 大小寫）。
//!
//! ## 要用真的 Claude session 驗證
//!
//! - 工具開始／結束、等待輸入、允許詢問（7 秒）的泡泡跟 Node 版一樣出現與消失（hooks 開與關兩種）。
//! - 在工坊外的終端機開 Claude：被認領成外部 agent；關掉那個終端機後角色在幾秒內消失（ended 檢查）。
//! - `/clear`、`--resume`、壓縮（compact）後角色延續、context 量表歸零或更新。
//! - Agent Teams（隊友）與背景 agent（`run_in_background`）：子角色出現、完成後消失、重開工坊後還原。
//! - 工坊重開：外部 agent 還原、已結束的不還原、背景 agent 的完成通知沒被重播。

pub mod context_usage;
pub mod dismissal;
pub mod ended;
pub mod parser;
pub mod runtime;
pub mod spawns;
pub mod subagents;
pub mod watcher;

use std::path::Path;

use crate::core::messages::AgentId;
use crate::core::world::World;

pub use runtime::{
    close_agent, dispose, on_external_session_detected, on_session_clear, on_session_end, on_session_resume,
    on_teammate_detected, on_teammate_removed, remove_agent, remove_teammate, remove_teammates, restore_external_agents,
    start_external_scanning, start_project_scan, start_stale_check, stop, ExternalSession, RemoveTeammate, SessionClear,
    SessionEnd, TeammateDetected,
};

/// 使用者可以在設定裡切換、掃描器與 hook 處理都會讀的兩個開關（TS 的 `hooksEnabled`、`watchAllSessions` ref）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuntimeSettings {
    /// hook 開著時，對話紀錄只用來補工具內容，不跑猜測式的等待計時器。
    pub hooks_enabled: bool,
    /// 認領所有專案的外部 session，不只是已追蹤的專案。
    pub watch_all_sessions: bool,
}

impl Default for RuntimeSettings {
    /// 跟 TS 的初始值相同；啟動時再從設定檔覆寫。
    fn default() -> Self {
        Self { hooks_enabled: true, watch_all_sessions: false }
    }
}

/// transcript 區塊在 World 裡的狀態（TS 的 AgentRuntime 欄位＋fileWatcher.ts 的模組層級變數）。
/// 欄位由 worker 加；`new()` 必須能在測試的 World 裡直接建立（不碰檔案、不開執行緒）。
pub struct TranscriptState {
    pub settings: RuntimeSettings,
    // worker：known_jsonl_files（core::path_key::PathSet）、watchers、scan 計時器、DismissalTracker、
    // SubagentWatch、active_agent_id……
}

impl TranscriptState {
    pub fn new() -> Self {
        Self { settings: RuntimeSettings::default() }
    }
}

impl Default for TranscriptState {
    fn default() -> Self {
        Self::new()
    }
}

/// 預先登記一份對話紀錄（launcher 開 agent 時），免得專案掃描把它誤認成 /clear 產生的新檔。
pub fn remember_transcript(world: &mut World, transcript: &Path) {
    let _ = (world, transcript);
    todo!("transcript 區塊")
}

/// 等這個 agent 的對話紀錄出現再開始監看（TS 的 `startJsonlPoll`：每秒檢查一次，10 秒還沒有就警告一次）。
/// 建議用 notify 監看所在資料夾取代輪詢。agent 在等待期間被關掉就放棄。
pub fn watch_transcript_when_present(world: &mut World, agent_id: AgentId) {
    let _ = (world, agent_id);
    todo!("transcript 區塊")
}

/// 「目前選中的 agent」（TS 的 `activeAgentId`；專案掃描把 /clear 產生的新檔交給它）。
pub fn set_active_agent(world: &mut World, agent_id: AgentId) {
    let _ = (world, agent_id);
    todo!("transcript 區塊")
}
