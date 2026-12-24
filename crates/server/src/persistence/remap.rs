//! 角色重新編號（刪除、排序衣櫃裡的角色）後，跟著換掉所有引用：`characterRemap.ts`。
//!
//! 分兩半，因為兩個程序（VS Code 擴充與獨立 server、或兩個工坊）可能共用 `~/.pixel-agents`：
//! 每個程序看到清單變了都重新編號**自己的** agent（[`remap_agent_looks`]），但只有存檔的那個程序重新編號
//! 整台機器共用的檔案（[`remap_shared_character_refs`]），不然第二個程序會再編一次。

use crate::core::agent::AgentState;
use crate::core::messages::AgentLook;
use crate::core::paths::AppPaths;
use crate::core::world::World;

use serde_json::Value;

use super::config::{read_config, user_directory_with_characters, write_config, UserDirectoryInput};
use super::conversations::remap_conversation_looks;
use super::palette::{assign_palette_if_needed, AssignPalette, LaunchLook};

/// 舊 palette → 新 palette；None＝那個角色被刪了。
pub type PaletteRemap<'a> = &'a dyn Fn(u32) -> Option<u32>;

/// 換掉 store 裡 agent 的外觀並持久化；回傳有變的外觀（`characterProfilesLoaded.agentLooks`）。
///
/// 角色被刪掉的 agent 照啟動時的方式重新挑（隊友、spawn 出來的跟著 lead）。
/// 跟骨架的差別：收 `&mut World` 而不是 `&mut AgentStateStore`，因為重新挑外觀要角色數與資料夾預設（TS 讀模組變數）。
pub fn remap_agent_looks(world: &mut World, remap: PaletteRemap<'_>) -> Vec<AgentLook> {
    let ids = world.store.agents().ids();
    let mut changed: Vec<u32> = Vec::new();
    let mut lost: Vec<u32> = Vec::new();
    for id in ids {
        let Some(agent) = world.store.get_mut(id) else { continue };
        let Some(palette) = agent.palette else { continue };
        let next = remap(palette);
        if next == Some(palette) {
            continue;
        }
        match next {
            Some(next) => {
                agent.palette = Some(next);
                changed.push(id);
            }
            None => {
                agent.palette = None;
                agent.repeat = None;
                lost.push(id);
            }
        }
    }
    // lead 先挑，跟隨者才抄得到 lead 的新外觀（穩定排序，保留原本順序）。
    lost.sort_by_key(|id| world.store.get(*id).is_some_and(|agent| agent.lead_agent_id.is_some()));
    for id in lost {
        reassign_lost_look(world, id);
        changed.push(id);
    }
    if changed.is_empty() {
        return Vec::new();
    }
    world.store.persist();
    remap_persisted_seats(world, remap);
    changed
        .iter()
        .filter_map(|id| world.store.get(*id))
        .filter_map(|agent| agent.palette.map(|palette| AgentLook { id: agent.id, palette, repeat: agent.repeat.unwrap_or(0) }))
        .collect()
}

fn reassign_lost_look(world: &mut World, id: u32) {
    let Some(agent) = world.store.get(id) else { return };
    let lead_look = agent
        .lead_agent_id
        .and_then(|lead| world.store.get(lead))
        .and_then(|lead| lead.palette.map(|palette| (palette, lead.repeat)));
    let mut next: AgentState = agent.clone();
    match lead_look {
        Some((palette, repeat)) => {
            next.palette = Some(palette);
            next.repeat = repeat;
        }
        None => assign_palette_if_needed(world, AssignPalette { agent: &mut next, launch: LaunchLook::default() }),
    }
    if let Some(slot) = world.store.get_mut(id) {
        slot.palette = next.palette;
        slot.repeat = next.repeat;
    }
}

/// 座位檔裡的外觀：還在的 agent 照新外觀，不在的照 remap（被刪的角色就拿掉 palette）。
fn remap_persisted_seats(world: &World, remap: PaletteRemap<'_>) {
    let Some(adapter) = world.store.adapter() else { return };
    let seats = adapter
        .load_seats()
        .into_iter()
        .map(|(key, mut seat)| {
            let agent_look = key.parse::<u32>().ok().and_then(|id| world.store.get(id)).and_then(|agent| agent.palette.map(|p| (p, agent.repeat)));
            match agent_look {
                Some((palette, repeat)) => {
                    seat.palette = Some(palette);
                    seat.repeat = repeat;
                }
                None => seat.palette = seat.palette.and_then(remap),
            }
            (key, seat)
        })
        .collect();
    adapter.save_seats(&seats);
}

/// 依序換掉，刪掉的角色拿掉，同一個不出現兩次。
fn remap_list(list: &[u32], remap: PaletteRemap<'_>) -> Vec<u32> {
    list.iter().filter_map(|index| remap(*index)).fold(Vec::new(), |mut out, next| {
        if !out.contains(&next) {
            out.push(next);
        }
        out
    })
}

/// 換掉 config.json 裡資料夾的預設角色與最近角色、conversations.json 的外觀；回傳 config 是否有變
/// （有變就要重送 `directoriesLoaded`、`recentCharactersLoaded`）。寫入失敗記 log、當作沒變。
pub fn remap_shared_character_refs(paths: &AppPaths, remap: PaletteRemap<'_>) -> bool {
    remap_conversation_looks(paths, remap);
    let mut config = read_config(paths);
    let mut changed = false;
    config.user_directories = config
        .user_directories
        .iter()
        .map(|directory| {
            let Some(characters) = &directory.characters else { return directory.clone() };
            let next = remap_list(characters, remap);
            if next == *characters {
                return directory.clone();
            }
            changed = true;
            // 跟 withDirectoryCharacters 一樣：清空了就連順序一起拿掉。
            let order = directory.character_order.map_or(Value::Null, |order| serde_json::to_value(order).unwrap_or(Value::Null));
            user_directory_with_characters(UserDirectoryInput {
                name: &directory.name,
                path: &directory.path,
                characters: &Value::from(next),
                character_order: &order,
                tags: &Value::from(directory.tags.clone()),
            })
        })
        .collect();
    let recent = remap_list(&config.recent_characters, remap);
    if recent != config.recent_characters {
        changed = true;
    }
    config.recent_characters = recent;
    if !changed {
        return false;
    }
    match write_config(paths, &config) {
        Ok(()) => true,
        Err(error) => {
            eprintln!("[Pixel Agents] 重新編號後寫 config.json 失敗：{error}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists_are_renumbered_without_deleted_or_repeated_entries() {
        let remap = |palette: u32| match palette {
            0 => Some(1),
            1 => None,
            2 => Some(1),
            other => Some(other + 1),
        };
        assert_eq!(remap_list(&[2, 1, 0, 3], &remap), vec![1, 4]);
        assert!(remap_list(&[], &remap).is_empty());
    }
}
