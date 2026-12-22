//! 名冊的「最近穿過」：`recentCharacters.ts`。存在 config.json 的 `recentCharacters`（整台機器共用，
//! 桌面與手機的名冊排序一樣）。

use std::sync::Arc;

use serde_json::Value;

use crate::core::messages::ServerMessage;
use crate::core::world::World;

use super::characters::MAX_CHARACTER_PROFILES;
use super::config::{read_config, write_config};
use super::palette::{palette_count, roster_pick, RosterPick};

#[derive(Debug, Clone, Copy)]
pub struct MarkUsed<'a> {
    pub recent: &'a [u32],
    pub index: u32,
}

/// 移到最前面（純函式）。
pub fn mark_used(request: MarkUsed<'_>) -> Vec<u32> {
    std::iter::once(request.index)
        .chain(request.recent.iter().copied().filter(|index| *index != request.index))
        .collect()
}

pub fn recent_characters_message(world: &mut World) -> ServerMessage {
    ServerMessage::RecentCharactersLoaded { recent: read_config(&world.paths).recent_characters }
}

/// 啟動成功後記錄；沒有合法選擇就是 None（沒變）。寫檔失敗記 log，照樣回訊息（跟 TS 不同：TS 會丟錯到呼叫端）。
pub fn record_character_use(world: &mut World, palette: &Value) -> Option<ServerMessage> {
    let count = palette_count(world);
    let picked = roster_pick(RosterPick { raw: palette, palette_count: count })?;
    let paths = Arc::clone(&world.paths);
    let mut config = read_config(&paths);
    config.recent_characters = mark_used(MarkUsed { recent: &config.recent_characters, index: picked })
        .into_iter()
        .take(MAX_CHARACTER_PROFILES)
        .collect();
    if let Err(error) = write_config(&paths, &config) {
        eprintln!("[Pixel Agents] 寫 config.json 失敗：{error}");
    }
    Some(recent_characters_message(world))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::paths::AppPaths;
    use crate::core::provider::test_support::FakeProvider;
    use crate::core::world::WorldDeps;
    use crate::persistence::config::test_support::{raw_config, write_raw_config};
    use serde_json::json;

    fn world_in(home: &std::path::Path) -> World {
        World::for_test(WorldDeps {
            provider: Arc::new(FakeProvider::default()),
            paths: Arc::new(AppPaths::new(home.to_path_buf())),
            adapter: None,
        })
    }

    #[test]
    fn mark_used_moves_to_the_front_without_repeats() {
        assert_eq!(mark_used(MarkUsed { recent: &[], index: 2 }), vec![2]);
        assert_eq!(mark_used(MarkUsed { recent: &[1, 2, 3], index: 3 }), vec![3, 1, 2]);
        assert_eq!(mark_used(MarkUsed { recent: &[1, 2], index: 1 }), vec![1, 2]);
    }

    #[test]
    fn a_launch_wearing_a_pick_is_recorded_and_keeps_other_config_keys() {
        let home = tempfile::tempdir().expect("暫存資料夾");
        let mut world = world_in(home.path());
        write_raw_config(&world.paths, &json!({ "recentCharacters": [1, 4], "someoneElse": { "k": 1 } }));
        let message = record_character_use(&mut world, &json!(4));
        assert_eq!(message, Some(ServerMessage::RecentCharactersLoaded { recent: vec![4, 1] }));
        assert_eq!(raw_config(&world.paths)["someoneElse"], json!({ "k": 1 }));
        assert_eq!(raw_config(&world.paths)["recentCharacters"], json!([4, 1]));
    }

    #[test]
    fn no_valid_pick_changes_nothing() {
        let home = tempfile::tempdir().expect("暫存資料夾");
        let mut world = world_in(home.path());
        for raw in [Value::Null, json!(6), json!(1.5), json!("1")] {
            assert_eq!(record_character_use(&mut world, &raw), None, "{raw}");
        }
        assert!(!world.paths.config_file().exists());
        assert_eq!(recent_characters_message(&mut world), ServerMessage::RecentCharactersLoaded { recent: vec![] });
    }
}
