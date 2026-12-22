//! 對話紀錄的監看與掃描：`fileWatcher.ts`（1600 行；本區塊最大的一塊）。
//!
//! 內容（TS 的 export，名字對照）：`startFileWatching`／`readNewLines`（監看一個 agent 的檔案、讀新的行）、
//! `ensureProjectScan`／`scanForNewJsonlFiles`（專案資料夾的新檔與 /clear）、`startExternalSessionScanning`／
//! `scanExternalDir`（外部 session 認領）、`scanForTeammateFiles`／`scanAllTeammateFiles`／`scanTeamConfigsForRemovals`
//! （Agent Teams）、`scanForBackgroundAgentFiles`（背景 agent 的 sidecar）、`adoptExternalSessionFromHook`、
//! `reassignAgentToFile`（/clear 換檔）、`initialReadOffset`、`endedSessionCheck`／`startEndedExternalAgentCheck`、
//! `startStaleExternalAgentCheck`、`isTrackedProjectDir`。TS 的 `setXxx` 依賴注入不需要（直接用 `world` 的欄位）。
//!
//! 這些大多只在 transcript 區塊內部使用，介面由 worker 依 [`super::runtime`] 的需要設計；下面只列出區塊內一定會用到、
//! 而且要跟 [`super::subagents`] 共用的兩個（主 store 與影子 store 都用，所以收 `StoreLocator`）。
//!
//! 事件來源的建議見 [`super`] 的模組說明（notify 監看資料夾、只在事件或週期工作時讀檔）。

use std::path::Path;

use crate::core::messages::AgentId;
use crate::core::timers::StoreLocator;
use crate::core::world::World;

#[derive(Clone, Copy)]
pub struct WatchTranscript<'a> {
    pub agent_id: AgentId,
    pub path: &'a Path,
    pub locate: StoreLocator,
}

/// 開始監看一個 agent 的對話紀錄（從 `file_offset` 讀起），並立刻讀一次。
pub fn start_file_watching(world: &mut World, watch: WatchTranscript<'_>) {
    let _ = (world, watch);
    todo!("transcript 區塊")
}

#[derive(Clone, Copy)]
pub struct ReadNewLines {
    pub agent_id: AgentId,
    pub locate: StoreLocator,
}

/// 從 `file_offset` 讀到檔尾，湊成完整的行交給 `parser::process_transcript_line`，更新 `last_data_at`。
pub fn read_new_lines(world: &mut World, read: ReadNewLines) {
    let _ = (world, read);
    todo!("transcript 區塊")
}

/// 專案資料夾是否有被追蹤（有 agent 在那裡，或是專案掃描的資料夾）。
pub fn is_tracked_project_dir(world: &World, dir: &Path) -> bool {
    let _ = (world, dir);
    todo!("transcript 區塊")
}
