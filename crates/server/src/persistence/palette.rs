//! 新 agent 的外觀（palette 與重複次數）：`paletteAssigner.ts`＋`core/src/paletteUtils.ts`（純函式：
//! `repeatFor`、`pickRandomPalette`、`rosterPick`、`chooseLook`）。
//! 隨機用 `rand` 以外的來源也可以（例如 uuid v4 的位元），測試時要能注入（`LookRequest` 帶亂數）。

use serde_json::Value;

use crate::core::agent::AgentState;
use crate::core::messages::Directory;
use crate::core::world::World;

/// 前端送來的角色選擇 → 合法的 palette 索引（`rosterPick`）。
#[derive(Debug, Clone, Copy)]
pub struct RosterPick<'a> {
    pub raw: &'a Value,
    pub palette_count: u32,
}

pub fn roster_pick(pick: RosterPick<'_>) -> Option<u32> {
    let _ = pick;
    todo!("persistence 區塊")
}

/// 目前可選的角色數（衣櫃角色數＋外部素材角色數）。
pub fn palette_count(world: &mut World) -> u32 {
    let _ = world;
    todo!("persistence 區塊")
}

/// assets 區塊載入外部素材後呼叫。
pub fn set_external_character_count(world: &mut World, count: u32) {
    let _ = (world, count);
    todo!("persistence 區塊")
}

#[derive(Debug, Clone, Default)]
pub struct LaunchLook {
    pub picked: Option<u32>,
    pub directory: Option<Directory>,
}

/// 還沒有外觀的 agent 給一套（名冊選的 → 資料夾預設且沒人穿的 → 隨機沒人穿的；重複的算 repeat）。
/// 已經有的（還原的、複製 lead 外觀的隊友）不動。agent 還沒放進 store（launcher 是先算再 insert），
/// 所以收 `&mut AgentState` 與 World 分開。
pub struct AssignPalette<'a> {
    pub agent: &'a mut AgentState,
    pub launch: LaunchLook,
}

pub fn assign_palette_if_needed(world: &mut World, request: AssignPalette<'_>) {
    let _ = (world, request);
    todo!("persistence 區塊")
}
