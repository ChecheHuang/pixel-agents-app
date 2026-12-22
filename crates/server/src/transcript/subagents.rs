//! 沒名字的背景 agent（子 agent）的對話紀錄監看：`subagentWatch.ts`。
//!
//! 用一個影子 store（`AgentStateStore::new_shadow(SHADOW_ID_BASE)`）：裡面的 agent 照常被解析器驅動，但不存檔、
//! 不顯示成角色。影子 store 的廣播在每次處理完一行後用 `bus().drain_outbox()` 取出，翻譯成主 store 的
//! `subagentToolStart`／`subagentToolDone`／`subagentToolsClear`／`subagentToolPermission`（以「lead id＋spawn 的
//! tool_use id」為 key，跟前端子角色用的 key 相同）。協定不用改。
//!
//! 影子 store 有自己的等待／允許計時器：[`ShadowWatch`] 裡放一組 `AgentTimers`，再提供一個 `StoreLocator`
//! （`fn(&mut World) -> (&mut AgentStateStore, &mut AgentTimers)`，回傳 `world.transcript` 裡的影子 store）。

use std::path::Path;

use crate::core::messages::AgentId;
use crate::core::world::World;

/// 影子 agent 的 id 從這裡開始，遠大於任何真的 agent id（見 parser 的說明）。
pub const SHADOW_ID_BASE: AgentId = 1_000_000;

/// 放在 `TranscriptState` 裡：影子 store、它的計時器、影子 id → (lead, spawn tool) 的對照、每個影子 agent 進行中的工具。
pub struct ShadowWatch {
    _private: (),
}

#[derive(Clone, Copy)]
pub struct WatchSubagent<'a> {
    pub lead_id: AgentId,
    pub jsonl_path: &'a Path,
    pub tool_use_id: &'a str,
}

/// 開始監看一個子 agent 的對話紀錄（已在監看就不重複）。
pub fn watch_subagent(world: &mut World, request: WatchSubagent<'_>) {
    let _ = (world, request);
    todo!("transcript 區塊")
}

/// 掃描器去重用：這份對話紀錄是否已經在監看。
pub fn is_watching(world: &World, jsonl_path: &Path) -> bool {
    let _ = (world, jsonl_path);
    todo!("transcript 區塊")
}

#[derive(Debug, Clone, Copy)]
pub struct SpawnKey<'a> {
    pub lead_id: AgentId,
    pub tool_use_id: &'a str,
}

pub fn remove_by_spawn(world: &mut World, key: SpawnKey<'_>) {
    let _ = (world, key);
    todo!("transcript 區塊")
}

pub fn remove_by_lead(world: &mut World, lead_id: AgentId) {
    let _ = (world, lead_id);
    todo!("transcript 區塊")
}
