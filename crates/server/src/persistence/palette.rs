//! 新 agent 的外觀（palette 與重複次數）：`paletteAssigner.ts`＋`core/src/paletteUtils.ts`（純函式：
//! `repeatFor`、`pickRandomPalette`、`rosterPick`、`chooseLook`）＋`core/src/directoryCharacters.ts` 的 `pickDirectoryCharacter`。
//! 隨機用 `rand` 以外的來源也可以（例如 uuid v4 的位元），測試時要能注入（`LookRequest` 帶亂數）。

use std::collections::{BTreeSet, HashSet};

use serde_json::Value;

use crate::core::agent::AgentState;
use crate::core::messages::{Directory, DirectoryCharacterOrder};
use crate::core::world::World;

use super::config::read_config;

/// 前端送來的角色選擇 → 合法的 palette 索引（`rosterPick`）。
#[derive(Debug, Clone, Copy)]
pub struct RosterPick<'a> {
    pub raw: &'a Value,
    pub palette_count: u32,
}

/// 整數（`3.0` 也算，跟 JS 一樣）且在 `[0, palette_count)` 才算數，其他（字串、小數、NaN）一律 None。
pub fn roster_pick(pick: RosterPick<'_>) -> Option<u32> {
    let n = pick.raw.as_f64()?;
    let is_index = n.is_finite() && n.fract() == 0.0 && n >= 0.0 && n < f64::from(pick.palette_count);
    // 上面確認過在 [0, palette_count) 內的整數。
    is_index.then_some(n as u32)
}

/// 目前可選的角色數（衣櫃角色數＋外部素材角色數）。
pub fn palette_count(world: &mut World) -> u32 {
    let profiles = u32::try_from(super::characters::profile_count(world)).unwrap_or(u32::MAX);
    profiles.saturating_add(world.persistence.external_character_count)
}

/// assets 區塊載入外部素材後呼叫。
pub fn set_external_character_count(world: &mut World, count: u32) {
    world.persistence.external_character_count = count;
}

/// 一個 agent 穿的外觀（挑角色時兩者都可能還沒設）。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WornLook {
    pub palette: Option<u32>,
    pub repeat: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Look {
    pub palette: u32,
    pub repeat: u32,
}

/// 穿 `palette` 的新 agent 拿到的 repeat：穿同一個角色的人沒用掉的最小值（沒人穿是 0）。
#[derive(Debug, Clone, Copy)]
pub struct RepeatFor<'a> {
    pub palette: u32,
    pub worn: &'a [WornLook],
}

pub fn repeat_for(request: RepeatFor<'_>) -> u32 {
    let taken: HashSet<u32> = request
        .worn
        .iter()
        .filter(|look| look.palette == Some(request.palette))
        .map(|look| look.repeat.unwrap_or(0))
        .collect();
    (0..).find(|repeat| !taken.contains(repeat)).unwrap_or(0)
}

/// `pickRandomPalette`：在「辦公室裡份數最少」的角色中隨機挑；其中優先挑沒有資料夾預設要用的（`reserved`）。
#[derive(Debug, Clone, Copy)]
pub struct PickRandomPalette<'a> {
    pub palette_count: u32,
    pub worn: &'a [WornLook],
    /// `[0, 1)` 的亂數。
    pub random: f64,
    pub reserved: &'a BTreeSet<u32>,
}

pub fn pick_random_palette(request: PickRandomPalette<'_>) -> u32 {
    let copies = |palette: u32| request.worn.iter().filter(|look| look.palette == Some(palette)).count();
    let fewest = (0..request.palette_count).map(copies).min().unwrap_or(0);
    let candidates: Vec<u32> = (0..request.palette_count).filter(|palette| copies(*palette) == fewest).collect();
    let unclaimed: Vec<u32> = candidates.iter().copied().filter(|palette| !request.reserved.contains(palette)).collect();
    let pool = if unclaimed.is_empty() { candidates } else { unclaimed };
    pick_at(&pool, request.random).unwrap_or(0)
}

/// `pool[Math.floor(random * pool.length)]`。
fn pick_at(pool: &[u32], random: f64) -> Option<u32> {
    let index = (random.clamp(0.0, 1.0) * pool.len() as f64).floor() as usize;
    pool.get(index.min(pool.len().saturating_sub(1))).copied()
}

/// `pickDirectoryCharacter`：priority 取第一個沒人穿的預設、random 在沒人穿的預設中隨機；超出角色數的（被刪掉的角色）跳過。
/// 全都有人穿就是 None（交給隨機挑），資料夾預設角色永遠不會重複出現。
#[derive(Debug, Clone, Copy)]
pub struct PickDirectoryCharacter<'a> {
    pub characters: &'a [u32],
    pub order: DirectoryCharacterOrder,
    pub palette_count: u32,
    pub worn: &'a HashSet<u32>,
    pub random: f64,
}

pub fn pick_directory_character(request: PickDirectoryCharacter<'_>) -> Option<u32> {
    let free: Vec<u32> = request
        .characters
        .iter()
        .copied()
        .filter(|c| *c < request.palette_count && !request.worn.contains(c))
        .collect();
    match request.order {
        DirectoryCharacterOrder::Priority => free.first().copied(),
        DirectoryCharacterOrder::Random => pick_at(&free, request.random),
    }
}

/// `chooseLook` 的輸入。
#[derive(Debug, Clone, Copy)]
pub struct LookRequest<'a> {
    pub palette_count: u32,
    pub worn: &'a [WornLook],
    /// 名冊選的角色：就算有人穿也照穿。
    pub picked: Option<u32>,
    pub directory: Option<&'a Directory>,
    pub reserved: &'a BTreeSet<u32>,
    pub random: f64,
}

/// 名冊選的 → 資料夾預設且沒人穿的 → 隨機；穿到辦公室裡已經有的角色就是它的下一個 repeat。
pub fn choose_look(request: LookRequest<'_>) -> Look {
    let worn_palettes: HashSet<u32> = request.worn.iter().filter_map(|look| look.palette).collect();
    let picked = request.picked.filter(|palette| *palette < request.palette_count);
    let from_directory = || {
        let directory = request.directory?;
        pick_directory_character(PickDirectoryCharacter {
            characters: directory.characters.as_deref().unwrap_or(&[]),
            order: directory.character_order.unwrap_or_default(),
            palette_count: request.palette_count,
            worn: &worn_palettes,
            random: request.random,
        })
    };
    let palette = picked.or_else(from_directory).unwrap_or_else(|| {
        pick_random_palette(PickRandomPalette {
            palette_count: request.palette_count,
            worn: request.worn,
            random: request.random,
            reserved: request.reserved,
        })
    });
    Look { palette, repeat: repeat_for(RepeatFor { palette, worn: request.worn }) }
}

/// `[0, 1)` 的亂數（uuid v4 的隨機位元；不必為了這一點加 rand）。
pub fn random_unit() -> f64 {
    const MANTISSA_BITS: u32 = 53;
    let bits = u64::from_le_bytes(uuid::Uuid::new_v4().as_bytes()[..8].try_into().unwrap_or([0; 8]));
    (bits >> (u64::BITS - MANTISSA_BITS)) as f64 / (1u64 << MANTISSA_BITS) as f64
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
    let AssignPalette { agent, launch } = request;
    if agent.palette.is_some() {
        return;
    }
    let palette_count = palette_count(world);
    let worn: Vec<WornLook> = world
        .store
        .agents()
        .values()
        .filter(|existing| existing.id != agent.id)
        .map(|existing| WornLook { palette: existing.palette, repeat: existing.repeat })
        .collect();
    let reserved = directory_defaults(world);
    let look = choose_look(LookRequest {
        palette_count,
        worn: &worn,
        picked: launch.picked,
        directory: launch.directory.as_ref(),
        reserved: &reserved,
        random: random_unit(),
    });
    agent.palette = Some(look.palette);
    agent.repeat = Some(look.repeat);
}

/// 所有資料夾的預設角色：別的 agent 要隨機挑時先讓給它們自己的資料夾。
fn directory_defaults(world: &World) -> BTreeSet<u32> {
    read_config(&world.paths)
        .user_directories
        .iter()
        .flat_map(|directory| directory.characters.clone().unwrap_or_default())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::agent::test_support::agent;
    use crate::core::messages::DirectorySource;
    use crate::core::paths::AppPaths;
    use crate::core::provider::test_support::FakeProvider;
    use crate::core::world::WorldDeps;
    use serde_json::json;
    use std::sync::Arc;

    const DEFAULT_COUNT: u32 = 6;

    fn wearing(palettes: &[u32]) -> Vec<WornLook> {
        let mut worn: Vec<WornLook> = Vec::new();
        for palette in palettes {
            let repeat = repeat_for(RepeatFor { palette: *palette, worn: &worn });
            worn.push(WornLook { palette: Some(*palette), repeat: Some(repeat) });
        }
        worn
    }

    fn random_pick(count: u32, worn: &[WornLook], random: f64, reserved: &[u32]) -> u32 {
        let reserved: BTreeSet<u32> = reserved.iter().copied().collect();
        pick_random_palette(PickRandomPalette { palette_count: count, worn, random, reserved: &reserved })
    }

    fn directory(characters: &[u32], order: DirectoryCharacterOrder) -> Directory {
        Directory {
            tags: Vec::new(),
            last_used: None,
            name: "D".into(),
            path: "/d".into(),
            source: DirectorySource::User,
            characters: Some(characters.to_vec()),
            character_order: Some(order),
        }
    }

    fn look(request: (u32, &[WornLook], Option<u32>, Option<&Directory>, f64)) -> Look {
        let (palette_count, worn, picked, directory, random) = request;
        choose_look(LookRequest { palette_count, worn, picked, directory, reserved: &BTreeSet::new(), random })
    }

    fn world_in(home: &std::path::Path) -> World {
        World::for_test(WorldDeps {
            provider: Arc::new(FakeProvider::default()),
            paths: Arc::new(AppPaths::new(home.to_path_buf())),
            adapter: None,
        })
    }

    // ── 純函式 ──

    #[test]
    fn random_pick_never_repeats_while_a_character_is_free() {
        assert_eq!(random_pick(4, &wearing(&[0, 2]), 0.0, &[]), 1);
        assert_eq!(random_pick(4, &wearing(&[0, 2]), 0.99, &[]), 3);
    }

    #[test]
    fn random_pick_prefers_characters_no_directory_reserves() {
        assert_eq!(random_pick(4, &wearing(&[3]), 0.0, &[1, 2]), 0);
        assert_eq!(random_pick(4, &wearing(&[3]), 0.99, &[1, 2]), 0);
        assert_eq!(random_pick(4, &wearing(&[0, 3]), 0.99, &[1, 2]), 2);
    }

    #[test]
    fn random_pick_repeats_only_when_the_whole_cast_is_in() {
        assert_eq!(random_pick(3, &wearing(&[0, 1, 2]), 0.5, &[]), 1);
        assert_eq!(random_pick(3, &wearing(&[0, 1, 2, 0]), 0.0, &[]), 1);
    }

    #[test]
    fn repeat_takes_the_lowest_free_copy_and_ignores_other_characters() {
        assert_eq!(repeat_for(RepeatFor { palette: 1, worn: &[] }), 0);
        let worn = [
            WornLook { palette: Some(1), repeat: Some(0) },
            WornLook { palette: Some(1), repeat: Some(2) },
            WornLook { palette: Some(2), repeat: Some(1) },
        ];
        assert_eq!(repeat_for(RepeatFor { palette: 1, worn: &worn }), 1);
        assert_eq!(repeat_for(RepeatFor { palette: 1, worn: &wearing(&[1, 1, 1]) }), 3);
    }

    #[test]
    fn roster_pick_takes_only_integers_in_the_cast() {
        assert_eq!(roster_pick(RosterPick { raw: &json!(0), palette_count: 3 }), Some(0));
        assert_eq!(roster_pick(RosterPick { raw: &json!(2.0), palette_count: 3 }), Some(2));
        for raw in [Value::Null, json!("1"), json!(1.5), json!(-1), json!(3)] {
            assert_eq!(roster_pick(RosterPick { raw: &raw, palette_count: 3 }), None, "{raw}");
        }
    }

    #[test]
    fn directory_character_by_priority_or_random_never_repeats() {
        let none = HashSet::new();
        let pick = |characters: &[u32], order, worn: &HashSet<u32>, random| {
            pick_directory_character(PickDirectoryCharacter { characters, order, palette_count: 6, worn, random })
        };
        assert_eq!(pick(&[3, 1, 2], DirectoryCharacterOrder::Priority, &none, 0.0), Some(3));
        assert_eq!(pick(&[3, 1, 2], DirectoryCharacterOrder::Priority, &HashSet::from([3]), 0.0), Some(1));
        assert_eq!(pick(&[3, 1], DirectoryCharacterOrder::Priority, &HashSet::from([1, 3]), 0.0), None);
        assert_eq!(pick(&[3, 1, 2], DirectoryCharacterOrder::Random, &HashSet::from([3]), 0.0), Some(1));
        assert_eq!(pick(&[3, 1, 2], DirectoryCharacterOrder::Random, &HashSet::from([3]), 0.99), Some(2));
        assert_eq!(pick(&[3, 1], DirectoryCharacterOrder::Random, &HashSet::from([1, 3]), 0.99), None);
        assert_eq!(pick(&[9, 2], DirectoryCharacterOrder::Priority, &none, 0.0), Some(2));
        assert_eq!(pick(&[], DirectoryCharacterOrder::Random, &none, 0.0), None);
    }

    #[test]
    fn choose_look_follows_pick_then_directory_then_random() {
        let dir = directory(&[3, 1], DirectoryCharacterOrder::Priority);
        assert_eq!(look((6, &wearing(&[4]), Some(4), Some(&dir), 0.0)), Look { palette: 4, repeat: 1 });
        assert_eq!(look((6, &wearing(&[3]), Some(9), Some(&dir), 0.0)), Look { palette: 1, repeat: 0 });
        assert_eq!(look((6, &wearing(&[1, 3]), None, Some(&dir), 0.0)), Look { palette: 0, repeat: 0 });
        assert_eq!(look((2, &wearing(&[0, 1]), None, None, 0.99)), Look { palette: 1, repeat: 1 });
    }

    #[test]
    fn random_unit_is_in_range() {
        assert!((0..100).map(|_| random_unit()).all(|r| (0.0..1.0).contains(&r)));
    }

    // ── 跟 World 一起 ──

    #[test]
    fn assignment_is_a_no_op_when_the_agent_already_has_a_look() {
        let home = tempfile::tempdir().expect("暫存資料夾");
        let mut world = world_in(home.path());
        let mut a = AgentState { palette: Some(3), repeat: Some(10), ..agent(1) };
        assign_palette_if_needed(&mut world, AssignPalette { agent: &mut a, launch: LaunchLook::default() });
        assert_eq!((a.palette, a.repeat), (Some(3), Some(10)));
    }

    #[test]
    fn assignment_avoids_worn_and_reserved_characters_and_counts_external_ones() {
        let home = tempfile::tempdir().expect("暫存資料夾");
        let mut world = world_in(home.path());
        assert_eq!(palette_count(&mut world), DEFAULT_COUNT);
        set_external_character_count(&mut world, 7);
        assert_eq!(palette_count(&mut world), DEFAULT_COUNT + 7);
        set_external_character_count(&mut world, 0);
        for id in 0..(DEFAULT_COUNT - 1) {
            world.store.insert(AgentState { palette: Some(id), repeat: Some(0), ..agent(id + 1) });
        }
        let mut fresh = agent(100);
        assign_palette_if_needed(&mut world, AssignPalette { agent: &mut fresh, launch: LaunchLook::default() });
        assert_eq!((fresh.palette, fresh.repeat), (Some(DEFAULT_COUNT - 1), Some(0)));
    }

    #[test]
    fn a_roster_pick_wins_and_a_directory_default_comes_next() {
        let home = tempfile::tempdir().expect("暫存資料夾");
        let mut world = world_in(home.path());
        world.store.insert(AgentState { palette: Some(3), repeat: Some(0), ..agent(1) });
        world.store.insert(AgentState { palette: Some(3), repeat: Some(1), ..agent(2) });
        let mut picked = agent(10);
        let launch = LaunchLook { picked: Some(3), directory: Some(directory(&[2], DirectoryCharacterOrder::Priority)) };
        assign_palette_if_needed(&mut world, AssignPalette { agent: &mut picked, launch });
        assert_eq!((picked.palette, picked.repeat), (Some(3), Some(2)));
        let mut from_dir = agent(11);
        let launch = LaunchLook { picked: None, directory: Some(directory(&[9, 2], DirectoryCharacterOrder::Priority)) };
        assign_palette_if_needed(&mut world, AssignPalette { agent: &mut from_dir, launch });
        assert_eq!((from_dir.palette, from_dir.repeat), (Some(2), Some(0)));
    }
}
