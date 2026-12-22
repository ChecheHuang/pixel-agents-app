//! 角色重新編號（刪除、排序衣櫃裡的角色）後，跟著換掉所有引用：`characterRemap.ts`。

use crate::core::messages::AgentLook;
use crate::core::paths::AppPaths;
use crate::core::store::AgentStateStore;

/// 舊 palette → 新 palette；None＝那個角色被刪了。
pub type PaletteRemap<'a> = &'a dyn Fn(u32) -> Option<u32>;

/// 換掉 store 裡 agent 的外觀並持久化；回傳有變的外觀（`characterProfilesLoaded.agentLooks`）。
pub fn remap_agent_looks(store: &mut AgentStateStore, remap: PaletteRemap<'_>) -> Vec<AgentLook> {
    let _ = (store, remap);
    todo!("persistence 區塊")
}

/// 換掉 config.json 裡資料夾的預設角色與最近角色、conversations.json 的外觀；回傳 config 是否有變。
pub fn remap_shared_character_refs(paths: &AppPaths, remap: PaletteRemap<'_>) -> bool {
    let _ = (paths, remap);
    todo!("persistence 區塊")
}
