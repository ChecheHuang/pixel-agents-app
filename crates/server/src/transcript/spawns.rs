//! 背景 agent（`run_in_background` 的 Agent／Task）的純計算：`backgroundSpawns.ts`。
//! 資料型別（[`BackgroundSpawn`]、[`BackgroundSpawns`]）與存檔形式（`persist_background_spawns`）在 `core::agent`。
//! 全部是純函式（`still_running_spawns` 例外：它讀對話紀錄），照 TS 搬並把 `__tests__/backgroundSpawns*.test.ts` 一起搬。

use std::collections::BTreeSet;
use std::path::Path;

use crate::core::agent::{AgentState, BackgroundSpawns};
use crate::core::provider::{SpawnNotice, TeamProvider};
use crate::core::schemas::PersistedAgent;

/// CLI 叫 `task_id` 的那個還活著的背景 agent，跑在哪個 tool id 底下。
pub fn spawn_tool_id_of_task<'a>(spawns: &'a BackgroundSpawns, task_id: &str) -> Option<&'a str> {
    let _ = (spawns, task_id);
    todo!("transcript 區塊")
}

#[derive(Debug, Clone, Copy)]
pub struct LaunchSpawn<'a> {
    pub tool_id: &'a str,
    pub task_id: Option<&'a str>,
}

/// 記下一個啟動的背景 agent。結果指名的 task 已經活著時什麼都不做、回 false。
pub fn launch_spawn(spawns: &mut BackgroundSpawns, launch: LaunchSpawn<'_>) -> bool {
    let _ = (spawns, launch);
    todo!("transcript 區塊")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpawnClass {
    /// 還沒確定（未來的隊友，spawn 結果還沒回來）。
    Wait,
    /// 沒名字：影子 store 監看的子 agent。
    Subagent,
    /// 有名字：自己的角色。
    Teammate,
}

#[derive(Clone, Copy)]
pub struct ClassifySpawn<'a> {
    pub lead: &'a AgentState,
    pub spawn_tool_id: &'a str,
    pub named: bool,
}

/// sidecar 出現時怎麼處理這個 spawn（名字是子 agent 與隊友唯一的分別）。
pub fn classify_spawn(request: ClassifySpawn<'_>) -> SpawnClass {
    let _ = request;
    todo!("transcript 區塊")
}

/// 從存檔重建（含 v1.5.x 以前只存 tool id 清單的 `backgroundAgentToolIds`）。
pub fn restore_background_spawns(persisted: &PersistedAgent) -> BackgroundSpawns {
    let _ = persisted;
    todo!("transcript 區塊")
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CompletionNotices {
    pub ended: BTreeSet<String>,
    /// 只是暫停（interim 通知）；同時被宣告結束的不算暫停。
    pub paused: BTreeSet<String>,
}

/// 完成通知指名了哪些還活著的 spawn（以 tool id 或 task id），分成結束與暫停。
pub fn read_completion_notices(spawns: &BackgroundSpawns, notices: &[SpawnNotice]) -> CompletionNotices {
    let _ = (spawns, notices);
    todo!("transcript 區塊")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PausedSpawnFate {
    Resumed,
    Paused,
    Ended,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PausedSpawn {
    pub paused_at: u64,
    /// 它自己的對話紀錄最後寫入時間；沒有對話紀錄就是 None（當作安靜）。
    pub transcript_written_at: Option<u64>,
    pub now: u64,
}

/// 暫停的 spawn：之後有寫入（超過 `PAUSED_SPAWN_WRITE_SLACK_MS`）＝恢復；安靜超過 `PAUSED_SPAWN_END_MS`＝結束。
pub fn paused_spawn_fate(spawn: PausedSpawn) -> PausedSpawnFate {
    let _ = spawn;
    todo!("transcript 區塊")
}

#[derive(Clone, Copy)]
pub struct StillRunning<'a> {
    pub spawns: &'a BackgroundSpawns,
    pub transcript: &'a Path,
    pub team: Option<&'a dyn TeamProvider>,
    /// 通知沒有寫入時間時用的「現在」（`world.scheduler.now_ms()`）。
    pub now: u64,
}

/// 存檔裡的 spawn 哪些還活著：對話紀錄裡（在它啟動之後）沒有完成通知的。讀不到對話紀錄就全部保留。
pub fn still_running_spawns(request: StillRunning<'_>) -> BackgroundSpawns {
    let _ = request;
    todo!("transcript 區塊")
}
