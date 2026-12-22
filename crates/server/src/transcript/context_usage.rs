//! context 量表（每個角色頭上的 context 用量）：`contextUsage.ts`。
//!
//! 數字是「最新一輪」的快照（input＋cache_creation＋cache_read，不含 output，跟 Claude Code 狀態列一致），
//! 不是累加。CLI 自己回報的（用量橋接，[`apply_reported_context`]）優先，連視窗大小一起採用。
//! 照 TS 搬並把 `__tests__/contextUsage*.test.ts` 一起搬。

use serde_json::Value;

use crate::core::agent::AgentState;
use crate::core::messages::AgentId;
use crate::core::provider::{HookProvider, ReportedContext};
use crate::core::world::World;

/// 一筆紀錄代表的 context 大小；0＝沒有消息（沒有 usage、合成的錯誤訊息全是 0、格式不對）。
pub fn extract_context_tokens(record: &Value) -> u64 {
    let _ = record;
    todo!("transcript 區塊")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WindowFit {
    pub observed: u64,
    pub current: u64,
}

/// 沒人說得出視窗大小時，觀察到的用量要放進哪一級（`CONTEXT_WINDOW_TIERS`）。只會變大。
pub fn widen_context_window(fit: WindowFit) -> u64 {
    let _ = fit;
    todo!("transcript 區塊")
}

/// http 區塊的 `/api/usage/:provider` 收到狀態列回報時呼叫：找到那個 session 的 agent 就套用並廣播
/// （數值沒變時不廣播），回傳是否有 agent 採用。
pub fn apply_reported_context(world: &mut World, report: &ReportedContext) -> bool {
    let _ = (world, report);
    todo!("transcript 區塊")
}

/// 新 session（/clear 或剛開）：context 歸零（真的 0，前端顯示滿的量表），視窗大小不變。
pub fn clear_context_usage(world: &mut World, agent_id: AgentId) {
    let _ = (world, agent_id);
    todo!("transcript 區塊")
}

pub struct UpdateContext<'a> {
    pub agent: &'a mut AgentState,
    pub record: &'a Value,
    pub provider: &'a dyn HookProvider,
}

/// 把一筆剛讀到的紀錄併進量表。sidechain 紀錄屬於誰看位置：這份檔案出現過主線的一輪後，之後的 sidechain
/// 是別人的（不動量表）；隊友自己的對話紀錄從頭到尾都是 sidechain。回傳要廣播的新值（沒變回 None）。
pub fn update_context_usage(update: UpdateContext<'_>) -> Option<(u64, u64)> {
    let _ = update;
    todo!("transcript 區塊")
}

/// 還原或認領時從對話紀錄尾端（`CONTEXT_SEED_TAIL_BYTES`）讀出目前的 context。會讀檔。
pub fn seed_context_usage(world: &mut World, agent_id: AgentId) {
    let _ = (world, agent_id);
    todo!("transcript 區塊")
}
