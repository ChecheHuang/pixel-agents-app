//! 角色（衣櫃）設定：`characterProfilesStore.ts`、`characterProfilesPersistence.ts`，以及共用的
//! `core/src/characterProfiles.ts`（驗證、正規化、重新編號）、`core/src/defaultCharacterProfiles.ts`（預設角色）、
//! `core/src/wardrobeItems.ts`、`core/src/localId.ts`。
//! 檔案：`AppPaths::character_profiles_file`、`AppPaths::wardrobe_items_file`。
//!
//! 實作要點：
//! - 驗證、遷移、寫檔都在 `serde_json::Map` 上做，**不**經過 `CharacterProfile` 型別：TS 允許不認得的欄位、目前格式的
//!   角色「原樣」寫回（同一個物件），轉成型別再寫會掉欄位、改 key 順序、把 `29` 寫成 `29.0`。送給前端時才轉成型別。
//! - 快取在 `PersistenceState`（TS 的 cachedJsonFile）：第一次用到才讀檔，存檔與外部修改時更新。
//! - `localId.ts`（產生新角色 id）只有前端用，server 不產生 id，所以沒搬。

use std::collections::HashSet;

use serde_json::{json, Map, Value};

use crate::core::messages::{AgentLook, CharacterProfile, ServerMessage, WardrobeItem};
use crate::core::paths::AppPaths;
use crate::core::world::{RuntimeHandle, World};

use super::json_file::{js_key_order, read_json_file, watch_json_file, write_json_atomic, JsonFileWatcher, WatchJsonFile};
use super::remap::{remap_agent_looks, remap_shared_character_refs};

// ── 常數（characterProfiles.ts、wardrobeItems.ts、assets/constants.ts）──

/// 目前的角色格式版本（35：坐姿那一格，一列 8 格）。
pub const CHARACTER_PROFILE_VERSION: u32 = 35;
/// 一份角色清單最多幾個（手改或惡意的內容不能讓檔案無限長大）。
pub const MAX_CHARACTER_PROFILES: usize = 500;
pub const MAX_WARDROBE_ITEMS: usize = 200;
pub const MAX_WARDROBE_ITEM_PNG_CHARS: usize = 128 * 1024;
const MAX_ITEM_LABEL_CHARS: usize = 64;
const MAX_CHARACTER_ID_CHARS: usize = 64;
const ITEM_ID_PREFIX: &str = "custom_";
const MAX_ITEM_ID_SUFFIX_CHARS: usize = 40;
const MAX_ITEM_BASE_CHARS: usize = 64;
/// 重複的 id 加後綴時，原本的 id 先截到這麼長（`${id.slice(0, 50)}-${n}`）。
const DUPLICATE_ID_KEEP_CHARS: usize = 50;

/// 每個部位一個 wardrobe 零件 id（`CHARACTER_SLOTS`）。
pub const CHARACTER_SLOTS: [&str; 17] = [
    "body", "utop", "under", "hair", "beard", "top", "jacket", "pants", "shoes", "full", "hat", "necklace", "lanyard",
    "earrings", "shades", "hairshades", "watch",
];
const EYE_ROWS: [&str; 3] = ["top", "bottom", "both"];

const CHAR_FRAME_W: u32 = 16;
const CHAR_FRAME_H: u32 = 32;
const CHAR_FRAMES_PER_ROW: u32 = 8;
/// down、up、right 三列（`CHARACTER_DIRECTIONS`）；right 是第 2 列。
const CHARACTER_DIRECTION_COUNT: u32 = 3;
const RIGHT_ROW: u32 = 2;
const CHAR_SHEET_FRAMES: u64 = (CHAR_FRAMES_PER_ROW * CHARACTER_DIRECTION_COUNT) as u64;
const CHAR_FRAME_PIXELS: u64 = (CHAR_FRAME_W * CHAR_FRAME_H) as u64;
/// 坐姿那一格與打字的兩格（`SEATED_FRAME`、`SHEET_FRAMES.type`）。
const SEATED_FRAME: u32 = 7;
const TYPE1: u32 = 3;
const TYPE2: u32 = 4;
/// 加坐姿之前的格式一列 7 格。
const LEGACY_FRAMES_PER_ROW: u32 = 7;

// ── 預設角色（defaultCharacterProfiles.ts）──

/// 新辦公室的六個角色。id 是「沒有 id 的清單」讀進來時會拿到的那組（`char-<index>`）。
pub fn default_character_profiles() -> Vec<Map<String, Value>> {
    let cast = json!([
        {
            "name": "Suit", "body": "flat", "eyeShape": "plain", "under": "basic", "hair": "mop", "pants": "shorts",
            "shoes": "boots", "full": "business_suit",
            "colors": {
                "hair": { "h": 29, "s": 42, "b": -18, "c": 6, "colorize": true },
                "shoes": { "h": 0, "s": 0, "b": 0, "c": 0, "palette": "Black" },
                "pants": { "h": 207, "s": 75, "b": -19, "c": -4, "colorize": true }
            }
        },
        {
            "name": "Dress", "body": "bust", "eyeShape": "lashes", "utop": "basic", "under": "basic", "hair": "long",
            "full": "dress",
            "colors": {
                "full": { "h": 0, "s": 0, "b": 0, "c": 0, "palette": "Black" },
                "hair": { "h": 28, "s": 55, "b": 8, "c": 15, "colorize": true }
            }
        },
        {
            "name": "Spike", "body": "flat", "eyeShape": "plain", "under": "basic", "hair": "spiky",
            "top": "long_sleeved_shirt", "pants": "shorts", "shoes": "boots",
            "colors": {
                "hair": { "h": 24, "s": 54, "b": -57, "c": -57, "colorize": true },
                "shoes": { "h": 0, "s": 0, "b": 0, "c": 0, "palette": "Black" },
                "top": { "h": 347, "s": 0, "b": 93, "c": 93, "colorize": true },
                "pants": { "h": 207, "s": 75, "b": -19, "c": -4, "colorize": true }
            }
        },
        {
            "name": "Aura", "body": "bust", "eyeShape": "plain", "utop": "basic", "under": "basic", "hair": "parted",
            "top": "long_sleeved_shirt", "pants": "shorts",
            "colors": {
                "pants": { "h": 16, "s": 17, "b": 36, "c": 40, "colorize": true },
                "hair": { "h": 12, "s": 12, "b": 72, "c": -25, "colorize": true },
                "top": { "h": 347, "s": 0, "b": 93, "c": 93, "colorize": true },
                "skin": { "h": 0, "s": 0, "b": 0, "c": 0, "palette": "Tan" }
            }
        },
        {
            "name": "Tidy", "body": "bust", "eyeShape": "lashes", "utop": "basic", "under": "basic", "hair": "bob",
            "top": "long_sleeved_shirt", "pants": "shorts",
            "colors": {
                "top": { "h": 4, "s": 55, "b": 6, "c": 1, "colorize": true },
                "hair": { "h": 9, "s": 5, "b": -72, "c": -79, "colorize": true },
                "pants": { "h": 7, "s": 2, "b": -70, "c": -69, "colorize": true },
                "skin": { "h": 0, "s": 0, "b": 0, "c": 0, "palette": "Pale" }
            }
        },
        {
            "name": "Bob", "body": "flat", "eyeShape": "plain", "under": "basic", "hair": "parted", "top": "tshirt",
            "jacket": "vest", "pants": "low_cut_jeans", "shoes": "sneakers",
            "colors": {
                "top": { "h": 2, "s": 75, "b": -28, "c": -10, "colorize": true },
                "jacket": { "h": 0, "s": 0, "b": 0, "c": 0, "palette": "Original" },
                "hair": { "h": 9, "s": 5, "b": -72, "c": -79, "colorize": true },
                "shoes": { "h": 0, "s": 0, "b": 0, "c": 0, "palette": "White" },
                "pants": { "h": 227, "s": 29, "b": -34, "c": -24, "colorize": true },
                "skin": { "h": 0, "s": 0, "b": 0, "c": 0, "palette": "Dark" }
            }
        }
    ]);
    let Value::Array(profiles) = cast else { return Vec::new() };
    profiles
        .into_iter()
        .enumerate()
        .filter_map(|(index, profile)| {
            let Value::Object(fields) = profile else { return None };
            let id = (String::from("id"), Value::from(format!("char-{index}")));
            let version = (String::from("v"), Value::from(CHARACTER_PROFILE_VERSION));
            Some(std::iter::once(id).chain(fields).chain(std::iter::once(version)).collect())
        })
        .collect()
}

// ── 驗證（isCharacterProfile、parseCharacterProfiles）──

fn is_finite_number(value: &Value) -> bool {
    value.as_f64().is_some_and(f64::is_finite)
}

/// `/^\d+$/` 而且數字 < max。
fn is_index_key(key: &str, max: u64) -> bool {
    !key.is_empty() && key.bytes().all(|b| b.is_ascii_digit()) && key.parse::<u64>().map_or(false, |n| n < max)
}

fn is_character_id(id: &str) -> bool {
    (1..=MAX_CHARACTER_ID_CHARS).contains(&id.len())
        && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// `#rrggbb`（不分大小寫）。
fn is_edit_color(text: &str) -> bool {
    text.len() == 7 && text.starts_with('#') && text[1..].bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_character_color(value: &Value) -> bool {
    let Some(color) = value.as_object() else { return false };
    ["h", "s", "b", "c"].iter().all(|k| color.get(*k).is_some_and(is_finite_number))
        && color.get("colorize").map_or(true, Value::is_boolean)
        && color.get("palette").map_or(true, Value::is_string)
}

fn is_character_pixel_edits(value: &Value) -> bool {
    let Some(edits) = value.as_object() else { return false };
    let Some(cells) = edits.get("cells").and_then(Value::as_object) else { return false };
    if !edits.get("rev").map_or(true, is_finite_number) {
        return false;
    }
    cells.iter().all(|(frame, pixels)| {
        is_index_key(frame, CHAR_SHEET_FRAMES)
            && pixels.as_object().is_some_and(|pixels| {
                pixels.iter().all(|(pixel, color)| {
                    is_index_key(pixel, CHAR_FRAME_PIXELS) && (color.is_null() || color.as_str().is_some_and(is_edit_color))
                })
            })
    })
}

fn is_map_of(value: &Value, is_entry: fn(&Value) -> bool) -> bool {
    value.as_object().is_some_and(|map| map.values().all(is_entry))
}

/// 畫得出來、不會當掉或畫出 NaN 的角色。零件 id 存不存在由前端判斷；不認得的 key 照收（舊格式要能走到遷移）。
pub fn is_character_profile(value: &Value) -> bool {
    let Some(profile) = value.as_object() else { return false };
    if !profile.get("body").is_some_and(Value::is_string) {
        return false;
    }
    let id_ok = profile.get("id").map_or(true, |id| id.as_str().is_some_and(is_character_id));
    let strings_ok = ["name", "eyeShape"]
        .into_iter()
        .chain(CHARACTER_SLOTS.into_iter().filter(|slot| *slot != "body"))
        .all(|key| profile.get(key).map_or(true, Value::is_string));
    let eye_rows_ok = profile.get("eyeRows").map_or(true, |rows| rows.as_str().is_some_and(|r| EYE_ROWS.contains(&r)));
    let version_ok = profile.get("v").map_or(true, is_finite_number);
    let colors_ok = profile.get("colors").map_or(true, |colors| is_map_of(colors, is_character_color));
    let edits_ok = profile.get("edits").map_or(true, |edits| is_map_of(edits, is_character_pixel_edits));
    id_ok && strings_ok && eye_rows_ok && version_ok && colors_ok && edits_ok
}

/// 非空、有上限、每個都合法的清單（遷移過、補好 id）；否則 None。server 存檔前與前端畫之前都跑這一個。
/// 目前格式又有自己 id 的角色原樣回傳；沒有 id 的拿 `char-<index>`，重複的拿 `<id>-<index>`（每次讀都一樣）。
pub fn parse_character_profiles(value: &Value) -> Option<Vec<Map<String, Value>>> {
    let list = value.as_array()?;
    if list.is_empty() || list.len() > MAX_CHARACTER_PROFILES || !list.iter().all(is_character_profile) {
        return None;
    }
    let mut taken: HashSet<String> = HashSet::new();
    let profiles = list
        .iter()
        .enumerate()
        .filter_map(|(index, profile)| profile.as_object().map(|p| (index, migrate_character_profile(p))))
        .map(|(index, mut next)| {
            let own_id = next.get("id").and_then(Value::as_str).map(str::to_owned);
            let mut id = own_id.clone().unwrap_or_else(|| format!("char-{index}"));
            let mut n = index;
            while taken.contains(&id) {
                let kept: String = id.chars().take(DUPLICATE_ID_KEEP_CHARS).collect();
                id = format!("{kept}-{n}");
                n += list.len();
            }
            taken.insert(id.clone());
            if own_id.as_deref() != Some(id.as_str()) {
                next.insert("id".to_owned(), Value::from(id));
            }
            next
        })
        .collect();
    Some(profiles)
}

// ── 遷移（migrateCharacterProfile）──

fn body_rename(id: &str) -> Option<&'static str> {
    match id {
        "light_male" => Some("flat"),
        "light_female" => Some("bust"),
        _ => None,
    }
}

fn eye_shape_rename(id: &str) -> Option<&'static str> {
    match id {
        "light_male" => Some("plain"),
        "light_female" => Some("lashes"),
        _ => None,
    }
}

fn piece_rename(piece: &str) -> &str {
    if piece == "eyefix" {
        "whites"
    } else {
        piece
    }
}

/// PSD 圖層名（layer_9…）與用人名命名的零件改名（`PART_IDS`）。
fn part_rename(slot: &str, id: &str) -> Option<&'static str> {
    let renamed = match (slot, id) {
        ("pants", "layer_1") => "low_cut_jeans",
        ("pants", "layer_4") => "shorts",
        ("pants", "helly_skirt") => "skirt",
        ("top", "layer_6") => "long_sleeved_shirt",
        ("top", "layer_12") => "bowling_shirt",
        ("top", "helly_top") => "turtleneck",
        ("jacket", "layer_3") => "open_shirt",
        ("shoes", "layer_1") => "boots",
        ("full", "layer_5") => "dress",
        ("full", "layer_9") => "business_suit",
        ("full", "layer_10") => "red_uniform",
        ("full", "layer_13") => "navy_uniform",
        ("full", "mark_suit") => "suit_and_tie",
        ("hair", "layer_17") => "spiky",
        ("hair", "layer_19") => "long_waves",
        ("hair", "layer_20") => "short",
        ("hair", "layer_21") => "mop",
        ("hair", "layer_22") => "bob",
        ("hair", "layer_23_copy") => "long",
        ("hair", "layer_24") => "bowl_cut",
        ("hair", "mark_hair") => "side_swept",
        ("hair", "helly_hair") => "shoulder_length",
        ("hat", "layer_14") => "badge_cap",
        ("hat", "layer_15") => "flap_cap",
        ("hat", "layer_16") => "plain_cap",
        ("lanyard", "helly_lanyard") => "lanyard",
        _ => return None,
    };
    Some(renamed)
}

/// 已下架的零件（`RETIRED_PARTS`）：換成替代品，它們的像素修改一起丟掉。
fn retired_rename(slot: &str, id: &str) -> Option<&'static str> {
    match (slot, id) {
        ("top", "bowling_shirt") => Some("tshirt"),
        ("full", "navy_uniform") | ("full", "red_uniform") => Some("business_suit"),
        _ => None,
    }
}

type PartRename = fn(&str, &str) -> Option<&'static str>;

/// `pixId` 拆回 [piece, 零件 id]（在第一個冒號）。
fn parse_pix_id(key: &str) -> (&str, &str) {
    key.split_once(':').unwrap_or((key, ""))
}

/// 改名每個部位與像素修改的 key（`renameParts`）。
fn rename_parts(next: &mut Map<String, Value>, rename: PartRename) {
    for slot in CHARACTER_SLOTS {
        let renamed = next.get(slot).and_then(Value::as_str).filter(|id| !id.is_empty()).and_then(|id| rename(slot, id));
        if let Some(renamed) = renamed {
            next.insert(slot.to_owned(), Value::from(renamed));
        }
    }
    let renamed_edits = next.get("edits").and_then(Value::as_object).map(|edits| {
        map_edit_keys(edits, |set, id| format!("{set}:{}", rename(set, id).unwrap_or(id)))
    });
    if let Some(edits) = renamed_edits {
        next.insert("edits".to_owned(), Value::Object(edits));
    }
}

/// 換掉像素修改的 key（同 key 後面的蓋前面的、位置留在第一次出現的地方，跟 Object.fromEntries 一樣）。
fn map_edit_keys(edits: &Map<String, Value>, key: impl Fn(&str, &str) -> String) -> Map<String, Value> {
    edits
        .iter()
        .map(|(k, entry)| {
            let (set, id) = parse_pix_id(k);
            (key(set, id), entry.clone())
        })
        .collect()
}

fn replace_retired_parts(next: &mut Map<String, Value>) {
    if let Some(edits) = next.get("edits").and_then(Value::as_object) {
        let kept: Map<String, Value> = edits
            .iter()
            .filter(|(k, _)| {
                let (set, id) = parse_pix_id(k);
                retired_rename(set, id).is_none()
            })
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        next.insert("edits".to_owned(), Value::Object(kept));
    }
    if next.get("top").and_then(Value::as_str) == Some("bowling_shirt") {
        // 保齡球衫原本是紅 T 恤外面套一件原色背心。
        let mut colors = next.get("colors").and_then(Value::as_object).cloned().unwrap_or_default();
        colors.insert("top".into(), json!({ "h": 2, "s": 75, "b": -28, "c": -10, "colorize": true }));
        let has_jacket = next.get("jacket").and_then(Value::as_str).is_some_and(|j| !j.is_empty());
        if !has_jacket {
            next.insert("jacket".into(), Value::from("vest"));
            colors.insert("jacket".into(), json!({ "h": 0, "s": 0, "b": 0, "c": 0, "palette": "Original" }));
        }
        next.insert("colors".into(), Value::Object(colors));
    }
    let full_is_retired = next.get("full").and_then(Value::as_str).is_some_and(|full| retired_rename("full", full).is_some());
    let colors_have_full = next.get("colors").and_then(Value::as_object).is_some_and(|c| c.get("full").is_some_and(|f| !f.is_null()));
    if full_is_retired && colors_have_full {
        // 零件的顏色是相對於它自己的圖：換了零件，舊顏色就不適用。
        if let Some(Value::Object(colors)) = next.get_mut("colors") {
            colors.shift_remove("full");
        }
    }
    rename_parts(next, retired_rename);
}

/// 舊格式的角色 → 目前格式；已經是目前格式的原樣回傳。一次做完所有改名（每種改名都不會碰到別種的 id）。
pub fn migrate_character_profile(profile: &Map<String, Value>) -> Map<String, Value> {
    let version = profile.get("v").and_then(Value::as_f64).unwrap_or(0.0);
    if version >= f64::from(CHARACTER_PROFILE_VERSION) {
        return profile.clone();
    }
    let mut next = profile.clone();
    next.insert("v".into(), Value::from(CHARACTER_PROFILE_VERSION));
    let body = next.get("body").and_then(Value::as_str).and_then(body_rename);
    if let Some(body) = body {
        next.insert("body".into(), Value::from(body));
    }
    let eye = next.get("eyeShape").and_then(Value::as_str).filter(|e| !e.is_empty()).and_then(eye_shape_rename);
    if let Some(eye) = eye {
        next.insert("eyeShape".into(), Value::from(eye));
    }
    let migrated_edits = next.get("edits").and_then(Value::as_object).map(|edits| {
        edits
            .iter()
            .map(|(k, entry)| {
                let (set, id) = parse_pix_id(k);
                // 睫毛的修改記在眼型底下，其他記在身體底下。
                let renamed_id = if set == "lashes" { eye_shape_rename(id) } else { body_rename(id) }.unwrap_or(id);
                let cells = entry.get("cells").cloned().unwrap_or_else(|| Value::Object(Map::new()));
                (format!("{}:{renamed_id}", piece_rename(set)), json!({ "cells": widen_legacy_cells(&cells) }))
            })
            .collect::<Map<String, Value>>()
    });
    if let Some(edits) = migrated_edits {
        next.insert("edits".into(), Value::Object(edits));
    }
    rename_parts(&mut next, part_rename);
    replace_retired_parts(&mut next);
    next
}

/// 打字的兩格中，坐姿那一格第 `x` 欄要從哪一格複製（`seatedSource`）。
fn seated_source(row: u32, x: u32) -> u32 {
    if row == RIGHT_ROW || x >= CHAR_FRAME_W / 2 {
        TYPE1
    } else {
        TYPE2
    }
}

/// 舊格式（一列 7 格）的像素修改換成一列 8 格，坐姿那格照它的圖從打字的兩格取（`widenLegacyCells`）。
fn widen_legacy_cells(cells: &Value) -> Value {
    let ordered = js_key_order(cells);
    let Some(cells) = ordered.as_object() else { return Value::Object(Map::new()) };
    let mut out: std::collections::BTreeMap<u32, Value> = std::collections::BTreeMap::new();
    for (key, pixels) in cells {
        let Ok(frame) = key.parse::<u32>() else { continue };
        let row = frame / LEGACY_FRAMES_PER_ROW;
        if row >= CHARACTER_DIRECTION_COUNT {
            continue; // 舊圖範圍以外：本來就畫不到
        }
        out.insert(row * CHAR_FRAMES_PER_ROW + frame % LEGACY_FRAMES_PER_ROW, pixels.clone());
    }
    for row in 0..CHARACTER_DIRECTION_COUNT {
        let mut seated: std::collections::BTreeMap<u32, Value> = std::collections::BTreeMap::new();
        for source in [TYPE1, TYPE2] {
            let Some(pixels) = cells.get(&(row * LEGACY_FRAMES_PER_ROW + source).to_string()).and_then(Value::as_object) else {
                continue;
            };
            for (index, value) in pixels {
                let Ok(pixel) = index.parse::<u32>() else { continue };
                if seated_source(row, pixel % CHAR_FRAME_W) == source {
                    seated.insert(pixel, value.clone());
                }
            }
        }
        if !seated.is_empty() {
            let seated: Map<String, Value> = seated.into_iter().map(|(k, v)| (k.to_string(), v)).collect();
            out.insert(row * CHAR_FRAMES_PER_ROW + SEATED_FRAME, Value::Object(seated));
        }
    }
    Value::Object(out.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
}

// ── 重新編號（characterRemap）──

/// 舊清單的每個角色在新清單的位置（依 id 對應）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharacterRemap {
    moved: Vec<Option<u32>>,
    before_len: u32,
    after_len: u32,
}

impl CharacterRemap {
    /// 舊 palette → 新 palette；None＝那個角色被刪了。角色以後的 palette（外部素材 char_N.png）跟著角色數平移。
    pub fn apply(&self, palette: u32) -> Option<u32> {
        if palette < self.before_len {
            return self.moved.get(palette as usize).copied().flatten();
        }
        Some(palette - self.before_len + self.after_len)
    }
}

/// 什麼都沒動（同長度、每個都在原位）就是 None。沒有共同角色的清單照樣算（全部刪掉）；要不要「採用而不跟隨」由呼叫端決定。
pub fn character_remap(before: &[Map<String, Value>], after: &[Map<String, Value>]) -> Option<CharacterRemap> {
    let id_of = |profile: &Map<String, Value>| profile.get("id").and_then(Value::as_str).map(str::to_owned);
    let at: std::collections::HashMap<String, u32> =
        after.iter().enumerate().filter_map(|(index, p)| id_of(p).map(|id| (id, index as u32))).collect();
    let moved: Vec<Option<u32>> = before.iter().map(|p| id_of(p).and_then(|id| at.get(&id).copied())).collect();
    let unchanged = before.len() == after.len() && moved.iter().enumerate().all(|(i, to)| *to == Some(i as u32));
    if unchanged {
        return None;
    }
    Some(CharacterRemap { moved, before_len: before.len() as u32, after_len: after.len() as u32 })
}

// ── 衣櫃零件（wardrobeItems.ts）──

fn is_item_piece(piece: &str) -> bool {
    CHARACTER_SLOTS.contains(&piece) && !["body", "utop", "under"].contains(&piece)
}

fn is_item_id(id: &str) -> bool {
    id.strip_prefix(ITEM_ID_PREFIX).is_some_and(|rest| {
        (1..=MAX_ITEM_ID_SUFFIX_CHARS).contains(&rest.len()) && rest.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    })
}

fn is_item_base(base: &str) -> bool {
    (1..=MAX_ITEM_BASE_CHARS).contains(&base.len())
        && base.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

/// `/^[A-Za-z0-9+/]+={0,2}$/`。
fn is_base64(text: &str) -> bool {
    let body = text.trim_end_matches('=');
    let padding = text.len() - body.len();
    !body.is_empty() && padding <= 2 && body.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
}

fn is_wardrobe_item(value: &Value) -> bool {
    const ALLOWED: [&str; 5] = ["id", "piece", "label", "base", "png"];
    let Some(item) = value.as_object() else { return false };
    if item.keys().any(|k| !ALLOWED.contains(&k.as_str())) {
        return false;
    }
    let text = |key: &str| item.get(key).and_then(Value::as_str);
    let label_ok = text("label").is_some_and(|label| {
        !label.trim().is_empty() && label.encode_utf16().count() <= MAX_ITEM_LABEL_CHARS
    });
    text("id").is_some_and(is_item_id)
        && text("piece").is_some_and(is_item_piece)
        && label_ok
        && text("base").is_some_and(is_item_base)
        && text("png").is_some_and(|png| png.encode_utf16().count() <= MAX_WARDROBE_ITEM_PNG_CHARS && is_base64(png))
}

/// 有上限、每個都合法、id 不重複的清單；否則 None。
pub fn parse_wardrobe_items(value: &Value) -> Option<Vec<Value>> {
    let list = value.as_array()?;
    if list.len() > MAX_WARDROBE_ITEMS || !list.iter().all(is_wardrobe_item) {
        return None;
    }
    let ids: HashSet<&str> = list.iter().filter_map(|item| item.get("id").and_then(Value::as_str)).collect();
    (ids.len() == list.len()).then(|| list.clone())
}

// ── 快取（characterProfilesStore.ts）──

/// 讀檔＋驗證；不存在、壞掉、讀不到都用 `fallback`（壞掉與讀不到要記 log）。
fn read_validated<T>(path: &std::path::Path, parse: impl Fn(&Value) -> Option<T>, fallback: impl Fn() -> T) -> T {
    let file_name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    match read_json_file(path) {
        Ok(Some(value)) => parse(&value).unwrap_or_else(|| {
            eprintln!("[Pixel Agents] 略過格式不對的 {file_name}");
            fallback()
        }),
        Ok(None) => fallback(),
        Err(error) => {
            eprintln!("[Pixel Agents] 讀 {file_name} 失敗：{error}");
            fallback()
        }
    }
}

fn cached_profiles(world: &mut World) -> &Vec<Map<String, Value>> {
    let paths = std::sync::Arc::clone(&world.paths);
    world.persistence.profiles.get_or_insert_with(|| {
        read_validated(&paths.character_profiles_file(), parse_character_profiles, default_character_profiles)
    })
}

fn cached_items(world: &mut World) -> &Vec<Value> {
    let paths = std::sync::Arc::clone(&world.paths);
    world.persistence.items.get_or_insert_with(|| read_validated(&paths.wardrobe_items_file(), parse_wardrobe_items, Vec::new))
}

/// 角色數（palette 數的一部分）。
pub(crate) fn profile_count(world: &mut World) -> usize {
    cached_profiles(world).len()
}

/// 驗證過的物件 → 訊息用的型別。驗證已經保證每個欄位型別都對；只有 `v` 可能是小數或超出範圍（TS 允許任何有限數字），
/// 那時拿掉 `v` 再轉，前端只把它當成「是不是舊格式」用。
fn typed_profile(profile: &Map<String, Value>) -> CharacterProfile {
    serde_json::from_value(Value::Object(profile.clone())).unwrap_or_else(|_| {
        let mut without_version = profile.clone();
        without_version.shift_remove("v");
        serde_json::from_value(Value::Object(without_version)).unwrap_or_else(|error| {
            eprintln!("[Pixel Agents] 角色轉換失敗（不應該發生）：{error}");
            CharacterProfile {
                body: profile.get("body").and_then(Value::as_str).unwrap_or_default().to_owned(),
                ..CharacterProfile::default()
            }
        })
    })
}

fn typed_items(items: &[Value]) -> Vec<WardrobeItem> {
    items.iter().filter_map(|item| serde_json::from_value(item.clone()).ok()).collect()
}

/// 目前的角色清單（快取在 PersistenceState；檔案不存在或無效時是預設角色）。
pub fn character_profiles(world: &mut World) -> Vec<CharacterProfile> {
    cached_profiles(world).iter().map(typed_profile).collect()
}

pub fn wardrobe_items(world: &mut World) -> Vec<WardrobeItem> {
    typed_items(cached_items(world))
}

pub struct ProfilesLoaded {
    pub save_id: Option<String>,
    pub profiles: Vec<CharacterProfile>,
    pub items: Vec<WardrobeItem>,
    /// 重新編號後改變的 agent 外觀（空的就不送這個欄位）。
    pub agent_looks: Vec<AgentLook>,
}

pub fn character_profiles_loaded_message(loaded: ProfilesLoaded) -> ServerMessage {
    ServerMessage::CharacterProfilesLoaded {
        profiles: loaded.profiles,
        items: loaded.items,
        agent_looks: (!loaded.agent_looks.is_empty()).then_some(loaded.agent_looks),
        save_id: loaded.save_id,
    }
}

/// 存檔的 id。協定上必填，但舊的前端沒帶也照存。
fn save_id_of(save_id: &Value) -> Option<String> {
    save_id.as_str().map(str::to_owned)
}

/// 目前快取的清單組成的訊息。
fn current_message(world: &mut World, extra: (Option<String>, Vec<AgentLook>)) -> ServerMessage {
    let (save_id, agent_looks) = extra;
    let profiles = character_profiles(world);
    let items = wardrobe_items(world);
    character_profiles_loaded_message(ProfilesLoaded { save_id, profiles, items, agent_looks })
}

/// 被拒絕的儲存（唯讀連線或內容無效）的回覆：目前的清單＋原本的 saveId。
pub fn refused_save_answer(world: &mut World, save_id: &Value) -> ServerMessage {
    current_message(world, (save_id_of(save_id), Vec::new()))
}

#[derive(Clone, Copy)]
pub struct SaveProfiles<'a> {
    pub profiles: &'a Value,
    /// `Value::Null`＝沒帶（保留已存的零件）。
    pub items: &'a Value,
    pub save_id: &'a Value,
}

/// `saveCharacterProfiles` 的結果。
pub enum SaveProfilesOutcome {
    /// 只回覆給發訊者（被拒絕）。
    Refused(ServerMessage),
    Saved {
        broadcast: ServerMessage,
        /// 資料夾預設角色或最近角色被重新編號：client 區塊要重送 `directoriesLoaded`、`recentCharactersLoaded`。
        shared_refs_changed: bool,
    },
}

/// 驗證 → 寫檔 → 角色有搬動就重新編號（store 裡的 agent、conversations、config 裡的資料夾與最近角色）。
///
/// 先寫零件再寫角色：角色永遠不會穿著沒寫成功的零件。任何一個驗證或寫入失敗，快取都不動、回 Refused。
pub fn save_character_profiles(world: &mut World, save: SaveProfiles<'_>) -> SaveProfilesOutcome {
    let Some(profiles) = parse_character_profiles(save.profiles) else {
        return SaveProfilesOutcome::Refused(refused_save_answer(world, save.save_id));
    };
    let has_items = !save.items.is_null();
    let items = if has_items { parse_wardrobe_items(save.items) } else { Some(cached_items(world).clone()) };
    let Some(items) = items else {
        return SaveProfilesOutcome::Refused(refused_save_answer(world, save.save_id));
    };
    let remap = character_remap(cached_profiles(world), &profiles);
    let paths = std::sync::Arc::clone(&world.paths);
    if let Err(error) = write_cast(WriteCast { paths: &paths, profiles: &profiles, items: has_items.then_some(&items) }) {
        eprintln!("[Pixel Agents] 寫角色設定失敗：{error}");
        return SaveProfilesOutcome::Refused(refused_save_answer(world, save.save_id));
    }
    if has_items {
        world.persistence.items = Some(items);
    }
    world.persistence.profiles = Some(profiles);
    let (looks, shared_refs_changed) = match &remap {
        Some(remap) => {
            let apply = |palette: u32| remap.apply(palette);
            let looks = remap_agent_looks(world, &apply);
            (looks, remap_shared_character_refs(&paths, &apply))
        }
        None => (Vec::new(), false),
    };
    SaveProfilesOutcome::Saved { broadcast: current_message(world, (save_id_of(save.save_id), looks)), shared_refs_changed }
}

struct WriteCast<'a> {
    paths: &'a AppPaths,
    profiles: &'a [Map<String, Value>],
    items: Option<&'a Vec<Value>>,
}

fn write_cast(cast: WriteCast<'_>) -> std::io::Result<()> {
    if let Some(items) = cast.items {
        write_json_atomic(&cast.paths.wardrobe_items_file(), &Value::Array(items.clone()))?;
    }
    let profiles: Vec<Value> = cast.profiles.iter().cloned().map(Value::Object).collect();
    write_json_atomic(&cast.paths.character_profiles_file(), &Value::Array(profiles))
}

/// 別的程序改了 characters.json：重讀、更新快取、重新編號「這個程序的」agent（共用檔案由存檔的那個程序負責），廣播。
/// 跟原本的清單沒有任何共同角色：是換了一整組（例如讀不到檔時的預設角色被取代），不是編輯，所以不跟隨。
fn on_profiles_changed(world: &mut World, value: Value) {
    let Some(profiles) = parse_character_profiles(&value) else {
        eprintln!("[Pixel Agents] 略過格式不對的 characters.json 修改");
        return;
    };
    let before = cached_profiles(world).clone();
    let ids: HashSet<&str> = profiles.iter().filter_map(|p| p.get("id").and_then(Value::as_str)).collect();
    let shares_a_character = before.iter().any(|p| p.get("id").and_then(Value::as_str).is_some_and(|id| ids.contains(id)));
    let remap = shares_a_character.then(|| character_remap(&before, &profiles)).flatten();
    world.persistence.profiles = Some(profiles);
    let looks = remap.map(|remap| remap_agent_looks(world, &|palette| remap.apply(palette))).unwrap_or_default();
    let message = current_message(world, (None, looks));
    world.store.broadcast(message);
}

fn on_items_changed(world: &mut World, value: Value) {
    let Some(items) = parse_wardrobe_items(&value) else {
        eprintln!("[Pixel Agents] 略過格式不對的 wardrobe-items.json 修改");
        return;
    };
    world.persistence.items = Some(items);
    let message = current_message(world, (None, Vec::new()));
    world.store.broadcast(message);
}

/// 監看兩個檔，別的程序改了就重新編號並廣播（`watchCharacterProfiles`）。
pub fn watch_character_profiles(paths: &AppPaths, runtime: RuntimeHandle) -> notify::Result<Vec<JsonFileWatcher>> {
    let profiles = watch_json_file(WatchJsonFile {
        path: paths.character_profiles_file(),
        label: "character profiles",
        runtime: runtime.clone(),
        on_change: Box::new(on_profiles_changed),
    })?;
    let items = watch_json_file(WatchJsonFile {
        path: paths.wardrobe_items_file(),
        label: "wardrobe items",
        runtime,
        on_change: Box::new(on_items_changed),
    })?;
    Ok(vec![profiles, items])
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// `ch('a')`：最小的目前格式角色。
    pub fn ch(id: &str) -> Value {
        json!({ "id": id, "body": "flat", "v": CHARACTER_PROFILE_VERSION })
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::ch;
    use super::*;
    use crate::core::agent::test_support::agent;
    use crate::core::agent::AgentState;
    use crate::core::provider::test_support::FakeProvider;
    use crate::core::store::test_support::{received, subscribe};
    use crate::core::store::Access;
    use crate::core::world::WorldDeps;
    use crate::persistence::config::{read_config, write_config, UserDirectory};
    use crate::persistence::conversations::{conversation_look, record_conversation_looks_for_seats, RecordSeatLooks};
    use crate::persistence::state_adapter::FileStateAdapter;
    use crate::core::schemas::PersistedSeat;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    fn realistic() -> Value {
        json!({
            "id": "mark", "name": "Mark", "body": "flat", "eyeShape": "stern", "eyeRows": "top", "under": "basic",
            "hair": "mop", "full": "business_suit",
            "colors": {
                "skin": { "h": 0, "s": 0, "b": 0, "c": 0, "palette": "Tan" },
                "hair": { "h": 29, "s": 42, "b": -18, "c": 6, "colorize": true }
            },
            "edits": {
                "full:business_suit": { "cells": { "3": { "17": "#1a2B3c", "18": null } } },
                "body:flat": { "cells": {} }
            },
            "v": 35
        })
    }

    struct Fixture {
        _home: tempfile::TempDir,
        world: World,
    }

    fn fixture() -> Fixture {
        let home = tempfile::tempdir().expect("暫存資料夾");
        let paths = Arc::new(AppPaths::new(home.path().to_path_buf()));
        let world = World::for_test(WorldDeps {
            provider: Arc::new(FakeProvider::default()),
            paths: Arc::clone(&paths),
            adapter: Some(Arc::new(FileStateAdapter::new(paths))),
        });
        Fixture { _home: home, world }
    }

    fn save(world: &mut World, profiles: Value) -> SaveProfilesOutcome {
        save_character_profiles(world, SaveProfiles { profiles: &profiles, items: &Value::Null, save_id: &json!("x") })
    }

    fn saved_looks(outcome: SaveProfilesOutcome) -> (Option<Vec<AgentLook>>, bool) {
        match outcome {
            SaveProfilesOutcome::Saved { broadcast: ServerMessage::CharacterProfilesLoaded { agent_looks, .. }, shared_refs_changed } => {
                (agent_looks, shared_refs_changed)
            }
            _ => panic!("應該存成功"),
        }
    }

    fn wearer(world: &mut World, request: (u32, u32, Option<u32>)) {
        let (id, palette, lead) = request;
        world.store.insert(AgentState {
            palette: Some(palette),
            repeat: Some(0),
            lead_agent_id: lead,
            ..agent(id)
        });
    }

    fn palette_of(world: &World, id: u32) -> Option<u32> {
        world.store.get(id).and_then(|a| a.palette)
    }

    // ── 驗證 ──

    #[test]
    fn the_defaults_and_a_realistic_profile_pass_unchanged() {
        let defaults: Vec<Value> = default_character_profiles().into_iter().map(Value::Object).collect();
        assert!(defaults.iter().all(is_character_profile));
        let list: Vec<Value> = defaults.iter().cloned().chain(std::iter::once(realistic())).collect();
        let parsed = parse_character_profiles(&Value::Array(list.clone())).expect("合法");
        let parsed: Vec<Value> = parsed.into_iter().map(Value::Object).collect();
        assert_eq!(parsed, list);
        assert_eq!(super::super::json_file::to_js_json(&parsed[6]), super::super::json_file::to_js_json(&list[6]));
    }

    /// 預設角色要跟 Node 版寫出的 characters.json 一字不差（golden 裡第一個被改了名字）。
    #[test]
    fn the_defaults_match_the_node_golden() {
        let golden_file = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/server-conformance/golden/ws-messages.json");
        let golden: Value = serde_json::from_str(&std::fs::read_to_string(golden_file).expect("讀得到 golden")).expect("golden 是 JSON");
        let mut expected = golden["result"]["filesAfterSteps"]["characters.json"].clone();
        expected[0]["name"] = json!("Suit");
        let defaults = Value::Array(default_character_profiles().into_iter().map(Value::Object).collect());
        assert_eq!(serde_json::to_string(&defaults).expect("轉得成文字"), serde_json::to_string(&expected).expect("轉得成文字"));
    }

    #[test]
    fn unknown_keys_are_let_through_for_the_migration() {
        assert!(is_character_profile(&json!({ "body": "light_male", "someLegacyField": [1], "v": 30 })));
    }

    #[test]
    fn malformed_profiles_are_refused() {
        let bad = [
            json!("flat"),
            json!([{ "body": "flat" }]),
            json!({ "name": "x" }),
            json!({ "body": 1 }),
            json!({ "body": "flat", "hair": 3 }),
            json!({ "body": "flat", "name": null }),
            json!({ "body": "flat", "id": "has space" }),
            json!({ "body": "flat", "eyeRows": "middle" }),
            json!({ "body": "flat", "v": "31" }),
            json!({ "body": "flat", "colors": [] }),
            json!({ "body": "flat", "colors": { "hair": "red" } }),
            json!({ "body": "flat", "colors": { "hair": { "h": 1, "s": 2, "b": 3 } } }),
            json!({ "body": "flat", "colors": { "hair": { "h": "1", "s": 2, "b": 3, "c": 4 } } }),
            json!({ "body": "flat", "colors": { "hair": { "h": 0, "s": 0, "b": 0, "c": 0, "palette": 1 } } }),
            json!({ "body": "flat", "colors": { "hair": { "h": 0, "s": 0, "b": 0, "c": 0, "colorize": 1 } } }),
            json!({ "body": "flat", "edits": { "top:x": null } }),
            json!({ "body": "flat", "edits": { "top:x": { "rev": "1", "cells": {} } } }),
            json!({ "body": "flat", "edits": { "top:x": { "rev": 1, "cells": [] } } }),
            json!({ "body": "flat", "edits": { "top:x": { "rev": 1, "cells": { "0": null } } } }),
            json!({ "body": "flat", "edits": { "top:x": { "rev": 1, "cells": { "24": {} } } } }),
            json!({ "body": "flat", "edits": { "top:x": { "rev": 1, "cells": { "a": {} } } } }),
            json!({ "body": "flat", "edits": { "top:x": { "rev": 1, "cells": { "0": { "512": null } } } } }),
            json!({ "body": "flat", "edits": { "top:x": { "rev": 1, "cells": { "0": { "1": "red" } } } } }),
            json!({ "body": "flat", "edits": { "top:x": { "rev": 1, "cells": { "0": { "1": "#fff" } } } } }),
            json!({ "body": "flat", "edits": { "top:x": { "rev": 1, "cells": { "0": { "1": 0 } } } } }),
        ];
        for profile in bad {
            assert!(!is_character_profile(&profile), "{profile}");
            assert_eq!(parse_character_profiles(&json!([realistic(), profile])), None);
        }
    }

    #[test]
    fn empty_non_list_and_oversized_lists_are_refused() {
        assert_eq!(parse_character_profiles(&json!([])), None);
        assert_eq!(parse_character_profiles(&json!({ "0": realistic() })), None);
        let many = |n: usize| Value::Array((0..n).map(|i| json!({ "id": format!("m{i}"), "body": "flat", "v": 35 })).collect());
        assert!(parse_character_profiles(&many(MAX_CHARACTER_PROFILES)).is_some());
        assert_eq!(parse_character_profiles(&many(MAX_CHARACTER_PROFILES + 1)), None);
    }

    #[test]
    fn ids_are_filled_and_repeated_ids_get_their_own() {
        let parsed = parse_character_profiles(&json!([
            { "body": "flat", "v": 35 },
            { "id": "a", "body": "flat", "v": 35 },
            { "id": "a", "body": "flat", "v": 35 },
            { "body": "flat", "v": 35 }
        ]))
        .expect("合法");
        let ids: Vec<&str> = parsed.iter().filter_map(|p| p.get("id").and_then(Value::as_str)).collect();
        assert_eq!(ids, vec!["char-0", "a", "a-2", "char-3"]);
        let taken = parse_character_profiles(&json!([ch("a-1"), ch("a"), ch("a")])).expect("合法");
        let taken_ids: Vec<&str> = taken.iter().filter_map(|p| p.get("id").and_then(Value::as_str)).collect();
        assert_eq!(taken_ids, vec!["a-1", "a", "a-2"]);
        // 補上的 id 在最後（`{ ...next, id }`），原本就有 id 的位置不變。
        assert_eq!(parsed[0].keys().last().map(String::as_str), Some("id"));
        assert_eq!(parsed[2].keys().next().map(String::as_str), Some("id"));
    }

    // ── 遷移 ──

    #[test]
    fn v31_renames_layer_ids_in_slots_and_edit_keys_and_drops_rev() {
        let v31 = json!({
            "name": "Old", "body": "bust", "eyeShape": "lashes", "hair": "layer_23_copy", "pants": "layer_1",
            "shoes": "layer_1", "top": "tshirt",
            "colors": { "hair": { "h": 1, "s": 2, "b": 3, "c": 4, "colorize": true } },
            "edits": {
                "hair:layer_23_copy": { "rev": 5, "cells": { "0": { "1": "#000000" } } },
                "pants:layer_1": { "rev": 6, "cells": {} },
                "shoes:layer_1": { "rev": 7, "cells": {} },
                "body:bust": { "rev": 8, "cells": {} },
                "lashes:lashes": { "rev": 9, "cells": {} }
            },
            "v": 31
        });
        let migrated = migrate_character_profile(v31.as_object().expect("物件"));
        assert_eq!(
            Value::Object(migrated),
            json!({
                "name": "Old", "body": "bust", "eyeShape": "lashes", "hair": "long", "pants": "low_cut_jeans",
                "shoes": "boots", "top": "tshirt",
                "colors": { "hair": { "h": 1, "s": 2, "b": 3, "c": 4, "colorize": true } },
                "edits": {
                    "hair:long": { "cells": { "0": { "1": "#000000" } } },
                    "pants:low_cut_jeans": { "cells": {} },
                    "shoes:boots": { "cells": {} },
                    "body:bust": { "cells": {} },
                    "lashes:lashes": { "cells": {} }
                },
                "v": 35
            })
        );
    }

    #[test]
    fn v30_renames_bodies_and_eye_shapes_then_parts() {
        let v30 = json!({
            "body": "light_male", "eyeShape": "light_female", "full": "layer_9",
            "edits": { "body:light_male": { "rev": 1, "cells": {} }, "full:layer_9": { "rev": 1, "cells": {} } },
            "v": 30
        });
        assert_eq!(
            Value::Object(migrate_character_profile(v30.as_object().expect("物件"))),
            json!({
                "body": "flat", "eyeShape": "lashes", "full": "business_suit",
                "edits": { "body:flat": { "cells": {} }, "full:business_suit": { "cells": {} } },
                "v": 35
            })
        );
    }

    #[test]
    fn v32_eye_whites_move_and_the_seated_frame_is_derived() {
        let v32 = json!({
            "body": "flat", "eyeShape": "stern",
            "edits": { "eyefix:stern": { "cells": { "3": { "40": null } } }, "iris:flat": { "cells": {} } },
            "v": 32
        });
        assert_eq!(
            Value::Object(migrate_character_profile(v32.as_object().expect("物件")))["edits"],
            json!({ "whites:stern": { "cells": { "3": { "40": null }, "7": { "40": null } } }, "iris:flat": { "cells": {} } })
        );
    }

    #[test]
    fn v33_edits_move_to_the_eight_frame_sheet() {
        let (red, blue) = ("#ff0000", "#0000ff");
        let v33 = json!({
            "body": "flat",
            "edits": { "top:tshirt": { "cells": {
                "1": { "5": red }, "3": { "2": red, "13": red }, "4": { "2": blue, "13": blue }, "8": { "0": red },
                "17": { "20": red }, "18": { "20": blue }, "20": { "1": null }
            } } },
            "v": 33
        });
        let migrated = migrate_character_profile(v33.as_object().expect("物件"));
        assert_eq!(
            migrated["edits"],
            json!({ "top:tshirt": { "cells": {
                "1": { "5": red }, "3": { "2": red, "13": red }, "4": { "2": blue, "13": blue },
                "7": { "2": blue, "13": red }, "9": { "0": red }, "19": { "20": red }, "20": { "20": blue },
                "22": { "1": null }, "23": { "20": red }
            } } })
        );
    }

    #[test]
    fn v32_people_named_parts_are_renamed() {
        let v32 = json!({
            "body": "bust", "hair": "helly_hair", "top": "helly_top", "pants": "helly_skirt", "lanyard": "helly_lanyard",
            "edits": { "top:helly_top": { "cells": {} } }, "v": 32
        });
        assert_eq!(
            Value::Object(migrate_character_profile(v32.as_object().expect("物件"))),
            json!({
                "body": "bust", "hair": "shoulder_length", "top": "turtleneck", "pants": "skirt", "lanyard": "lanyard",
                "edits": { "top:turtleneck": { "cells": {} } }, "v": 35
            })
        );
        let mark = migrate_character_profile(json!({ "body": "flat", "full": "mark_suit", "hair": "mark_hair", "v": 32 }).as_object().expect("物件"));
        assert_eq!((mark["full"].clone(), mark["hair"].clone()), (json!("suit_and_tie"), json!("side_swept")));
    }

    #[test]
    fn v32_bowling_shirt_becomes_a_tshirt_under_a_vest() {
        let v32 = json!({
            "body": "flat", "top": "bowling_shirt",
            "colors": { "top": { "h": 90, "s": 0, "b": 0, "c": 0 }, "hair": { "h": 1, "s": 2, "b": 3, "c": 4 } },
            "edits": { "top:bowling_shirt": { "cells": {} }, "hair:bob": { "cells": {} } },
            "v": 32
        });
        assert_eq!(
            Value::Object(migrate_character_profile(v32.as_object().expect("物件"))),
            json!({
                "body": "flat", "top": "tshirt",
                "colors": {
                    "top": { "h": 2, "s": 75, "b": -28, "c": -10, "colorize": true },
                    "hair": { "h": 1, "s": 2, "b": 3, "c": 4 },
                    "jacket": { "h": 0, "s": 0, "b": 0, "c": 0, "palette": "Original" }
                },
                "edits": { "hair:bob": { "cells": {} } },
                "v": 35,
                "jacket": "vest"
            })
        );
        let kept = migrate_character_profile(json!({ "body": "flat", "top": "bowling_shirt", "jacket": "blazer", "v": 32 }).as_object().expect("物件"));
        assert_eq!((kept["top"].clone(), kept["jacket"].clone()), (json!("tshirt"), json!("blazer")));
    }

    #[test]
    fn v31_uniforms_become_the_business_suit_in_its_own_colours() {
        let migrated = migrate_character_profile(
            json!({ "body": "flat", "full": "layer_13", "colors": { "full": { "h": 9, "s": 0, "b": 0, "c": 0 } }, "v": 31 })
                .as_object()
                .expect("物件"),
        );
        assert_eq!(Value::Object(migrated), json!({ "body": "flat", "full": "business_suit", "colors": {}, "v": 35 }));
    }

    #[test]
    fn pix_ids_split_at_the_first_colon() {
        assert_eq!(parse_pix_id("hair:mop"), ("hair", "mop"));
        assert_eq!(parse_pix_id("a:b:c"), ("a", "b:c"));
        assert_eq!(parse_pix_id("solo"), ("solo", ""));
    }

    // ── 重新編號 ──

    fn cast(ids: &[&str]) -> Vec<Map<String, Value>> {
        parse_character_profiles(&Value::Array(ids.iter().map(|id| ch(id)).collect())).expect("合法")
    }

    #[test]
    fn remap_maps_by_id_and_shifts_external_palettes() {
        let remap = character_remap(&cast(&["a", "b", "c"]), &cast(&["c", "a"])).expect("有搬動");
        assert_eq!((0..5).map(|p| remap.apply(p)).collect::<Vec<_>>(), vec![Some(1), None, Some(0), Some(2), Some(3)]);
        let mut edited = cast(&["a", "b"]);
        edited[1].insert("hair".into(), json!("bob"));
        assert_eq!(character_remap(&cast(&["a", "b"]), &edited), None);
        // 加在最後：舊的索引都不變，只有外部素材的 palette 往後移。
        let appended = character_remap(&cast(&["a"]), &cast(&["a", "b"])).expect("外部素材要移");
        assert_eq!((appended.apply(0), appended.apply(1)), (Some(0), Some(2)));
        let none_in_common = character_remap(&cast(&["a"]), &cast(&["x", "y"])).expect("有搬動");
        assert_eq!((none_in_common.apply(0), none_in_common.apply(1)), (None, Some(2)));
    }

    #[test]
    fn a_list_without_ids_reads_with_the_same_index_ids_every_time() {
        let raw = json!([{ "body": "flat", "v": 35 }, { "body": "bust", "v": 35 }]);
        let first = parse_character_profiles(&raw).expect("合法");
        assert_eq!(character_remap(&first, &parse_character_profiles(&raw).expect("合法")), None);
    }

    // ── 衣櫃零件 ──

    fn item(id: &str) -> Value {
        json!({ "id": id, "piece": "hair", "label": "My hair", "base": "mop", "png": "iVBORw0KGgo=" })
    }

    #[test]
    fn wardrobe_items_are_validated() {
        assert_eq!(parse_wardrobe_items(&json!([])), Some(vec![]));
        assert!(parse_wardrobe_items(&json!([item("custom_a1"), item("custom_b")])).is_some());
        assert_eq!(parse_wardrobe_items(&json!([item("custom_a"), item("custom_a")])), None);
        assert_eq!(parse_wardrobe_items(&json!({ "0": item("custom_a") })), None);
        let many: Vec<Value> = (0..=MAX_WARDROBE_ITEMS).map(|i| item(&format!("custom_{i}"))).collect();
        assert_eq!(parse_wardrobe_items(&Value::Array(many)), None);
        let bad = [
            json!({ "id": "x", "piece": "hair", "label": "l", "base": "b", "png": "AA==" }),
            json!({ "id": "custom_a", "piece": "body", "label": "l", "base": "b", "png": "AA==" }),
            json!({ "id": "custom_a", "piece": "hair", "label": "  ", "base": "b", "png": "AA==" }),
            json!({ "id": "custom_a", "piece": "hair", "label": "l", "base": "B", "png": "AA==" }),
            json!({ "id": "custom_a", "piece": "hair", "label": "l", "base": "b", "png": "A A" }),
            json!({ "id": "custom_a", "piece": "hair", "label": "l", "base": "b", "png": "AA===" }),
            json!({ "id": "custom_a", "piece": "hair", "label": "l", "base": "b", "png": "AA==", "extra": 1 }),
        ];
        for entry in bad {
            assert_eq!(parse_wardrobe_items(&json!([entry])), None, "{entry}");
        }
    }

    // ── 存檔、快取、廣播 ──

    #[test]
    fn defaults_are_served_without_a_file_and_for_a_malformed_one() {
        let mut fx = fixture();
        assert_eq!(character_profiles(&mut fx.world).len(), 6);
        assert_eq!(character_profiles(&mut fx.world)[0].id.as_deref(), Some("char-0"));
        let mut broken = fixture();
        std::fs::create_dir_all(broken.world.paths.pixel_agents_dir()).expect("建得了資料夾");
        std::fs::write(broken.world.paths.character_profiles_file(), r#"[{"body":"flat","colors":{"hair":"red"}}]"#).expect("寫得進去");
        assert_eq!(character_profiles(&mut broken.world).len(), 6);
    }

    #[test]
    fn a_save_writes_the_profiles_verbatim_and_answers_with_its_save_id() {
        let mut fx = fixture();
        let own = json!([{ "id": "mine", "name": "Mine", "body": "bust", "v": 35, "future": { "k": 1 } }]);
        let outcome = save_character_profiles(&mut fx.world, SaveProfiles { profiles: &own, items: &Value::Null, save_id: &json!("own") });
        let SaveProfilesOutcome::Saved { broadcast, shared_refs_changed } = outcome else { panic!("應該存成功") };
        // 預設角色全被換掉，但 config 裡沒有任何引用：共用檔案沒變。
        assert!(!shared_refs_changed);
        let ServerMessage::CharacterProfilesLoaded { profiles, items, agent_looks, save_id } = broadcast else { panic!("訊息種類") };
        assert_eq!((profiles.len(), items.len(), agent_looks, save_id.as_deref()), (1, 0, None, Some("own")));
        let on_disk = read_json_file(&fx.world.paths.character_profiles_file()).expect("讀得到");
        assert_eq!(on_disk, Some(own));
        assert!(!fx.world.paths.wardrobe_items_file().exists());
    }

    #[test]
    fn items_are_saved_beside_the_profiles_and_invalid_items_refuse_everything() {
        let mut fx = fixture();
        let profiles = Value::Array(vec![ch("a")]);
        let items = json!([item("custom_a")]);
        let outcome = save_character_profiles(&mut fx.world, SaveProfiles { profiles: &profiles, items: &items, save_id: &json!("1") });
        assert!(matches!(outcome, SaveProfilesOutcome::Saved { .. }));
        assert_eq!(wardrobe_items(&mut fx.world).len(), 1);
        assert_eq!(read_json_file(&fx.world.paths.wardrobe_items_file()).expect("讀得到"), Some(items));
        let kept = save(&mut fx.world, Value::Array(vec![ch("a"), ch("b")]));
        assert!(matches!(kept, SaveProfilesOutcome::Saved { .. }));
        assert_eq!(wardrobe_items(&mut fx.world).len(), 1);
        let refused = save_character_profiles(
            &mut fx.world,
            SaveProfiles { profiles: &Value::Array(vec![ch("z")]), items: &json!([{ "id": "bad" }]), save_id: &json!("2") },
        );
        let SaveProfilesOutcome::Refused(ServerMessage::CharacterProfilesLoaded { profiles, save_id, .. }) = refused else {
            panic!("應該被拒絕")
        };
        assert_eq!((profiles.len(), save_id.as_deref()), (2, Some("2")));
    }

    #[test]
    fn a_refused_save_answers_with_the_list_on_disk() {
        let mut fx = fixture();
        let refused = save_character_profiles(&mut fx.world, SaveProfiles { profiles: &json!([]), items: &Value::Null, save_id: &json!(5) });
        let SaveProfilesOutcome::Refused(ServerMessage::CharacterProfilesLoaded { profiles, save_id, .. }) = refused else {
            panic!("應該被拒絕")
        };
        assert_eq!((profiles.len(), save_id), (6, None));
    }

    #[test]
    fn an_inserted_character_keeps_every_reference_on_its_character() {
        let mut fx = fixture();
        save(&mut fx.world, Value::Array(vec![ch("a"), ch("b"), ch("c")]));
        wearer(&mut fx.world, (1, 0, None));
        wearer(&mut fx.world, (2, 1, None));
        wearer(&mut fx.world, (3, 2, None));
        let adapter = Arc::clone(fx.world.store.adapter().expect("有 adapter"));
        adapter.save_seats(&indexmap::IndexMap::from([(
            "3".to_owned(),
            PersistedSeat { palette: Some(2), repeat: Some(0), seat_id: Some("chair".into()) },
        )]));
        let seats = json!({ "3": { "seatId": "chair" } });
        record_conversation_looks_for_seats(RecordSeatLooks { paths: &fx.world.paths, agents: fx.world.store.agents(), seats: &seats, now: 1 });
        let paths = Arc::clone(&fx.world.paths);
        let mut config = read_config(&paths);
        config.user_directories = vec![UserDirectory { name: "Work".into(), path: "/w".into(), characters: Some(vec![2, 1]), character_order: None, tags: vec!["工作".into()] }];
        config.recent_characters = vec![2, 0, 1];
        write_config(&paths, &config).expect("寫得進去");

        let (looks, shared) = saved_looks(save(&mut fx.world, Value::Array(vec![ch("a"), ch("b2"), ch("b"), ch("c")])));
        assert_eq!(looks, Some(vec![AgentLook { id: 2, palette: 2, repeat: 0 }, AgentLook { id: 3, palette: 3, repeat: 0 }]));
        assert!(shared);
        assert_eq!(palette_of(&fx.world, 1), Some(0));
        assert_eq!(adapter.load_seats().get("3").map(|s| (s.palette, s.seat_id.clone())), Some((Some(3), Some("chair".into()))));
        assert_eq!(adapter.load_agents().iter().find(|p| p.id == 3).and_then(|p| p.palette), Some(3));
        assert_eq!(conversation_look(&paths, "session-3").map(|l| l.palette), Some(3));
        let config = read_config(&paths);
        assert_eq!(config.user_directories[0].characters, Some(vec![3, 2]));
        assert_eq!(config.user_directories[0].tags, vec!["工作"], "重新編號不能弄丟標籤");
        assert_eq!(config.recent_characters, vec![3, 0, 2]);
    }

    #[test]
    fn a_deleted_character_gives_its_wearers_another_and_followers_copy_their_lead() {
        let mut fx = fixture();
        save(&mut fx.world, Value::Array(vec![ch("a"), ch("b"), ch("c")]));
        wearer(&mut fx.world, (5, 1, Some(1)));
        wearer(&mut fx.world, (1, 1, None));
        wearer(&mut fx.world, (2, 2, None));
        let (looks, _) = saved_looks(save(&mut fx.world, Value::Array(vec![ch("a"), ch("c")])));
        assert_eq!(palette_of(&fx.world, 2), Some(1));
        let lead = palette_of(&fx.world, 1).expect("lead 有新外觀");
        assert!(lead < 2);
        assert_eq!(palette_of(&fx.world, 5), Some(lead));
        assert_eq!(looks.map(|l| l.len()), Some(3));
    }

    #[test]
    fn a_save_that_moves_nothing_sends_no_looks_and_leaves_shared_files_alone() {
        let mut fx = fixture();
        save(&mut fx.world, Value::Array(vec![ch("a"), ch("b"), ch("c")]));
        wearer(&mut fx.world, (1, 2, None));
        let mut edited = ch("b");
        edited["hair"] = json!("bob");
        assert_eq!(saved_looks(save(&mut fx.world, Value::Array(vec![ch("a"), edited, ch("c")]))), (None, false));
    }

    // ── 監看 ──

    fn wait_for_broadcast(world: &mut World, rx: &mut tokio::sync::mpsc::UnboundedReceiver<Arc<str>>) -> Vec<Value> {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            world.run_queued_jobs();
            let got = received(rx);
            if !got.is_empty() {
                return got;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        Vec::new()
    }

    #[test]
    fn an_external_rewrite_renumbers_this_processs_agents_only() {
        let mut fx = fixture();
        save(&mut fx.world, Value::Array(vec![ch("a"), ch("b"), ch("c")]));
        wearer(&mut fx.world, (1, 2, None));
        let paths = Arc::clone(&fx.world.paths);
        let mut config = read_config(&paths);
        config.recent_characters = vec![2];
        write_config(&paths, &config).expect("寫得進去");
        let mut rx = subscribe(&fx.world.store, Access::Privileged);
        let _watchers = watch_character_profiles(&paths, fx.world.handle()).expect("掛得上監看");
        std::thread::sleep(Duration::from_millis(50));
        std::fs::write(paths.character_profiles_file(), Value::Array(vec![ch("x"), ch("a"), ch("b"), ch("c")]).to_string()).expect("寫得進去");
        let got = wait_for_broadcast(&mut fx.world, &mut rx);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0]["type"], "characterProfilesLoaded");
        assert_eq!(got[0]["agentLooks"], json!([{ "id": 1, "palette": 3, "repeat": 0 }]));
        assert!(got[0].get("saveId").is_none());
        assert_eq!(read_config(&paths).recent_characters, vec![2]);
        assert_eq!(palette_count_of(&mut fx.world), 4);
    }

    fn palette_count_of(world: &mut World) -> u32 {
        crate::persistence::palette::palette_count(world)
    }

    #[test]
    fn an_external_cast_with_nothing_in_common_is_adopted_not_followed() {
        let mut fx = fixture();
        save(&mut fx.world, Value::Array(vec![ch("a"), ch("b")]));
        wearer(&mut fx.world, (1, 1, None));
        let paths = Arc::clone(&fx.world.paths);
        let mut rx = subscribe(&fx.world.store, Access::Privileged);
        let _watchers = watch_character_profiles(&paths, fx.world.handle()).expect("掛得上監看");
        std::thread::sleep(Duration::from_millis(50));
        std::fs::write(paths.character_profiles_file(), Value::Array(vec![ch("x"), ch("y")]).to_string()).expect("寫得進去");
        let got = wait_for_broadcast(&mut fx.world, &mut rx);
        assert_eq!(got.len(), 1);
        assert!(got[0].get("agentLooks").is_none());
        assert_eq!(palette_of(&fx.world, 1), Some(1));
    }

    #[test]
    fn own_saves_and_invalid_external_rewrites_are_not_broadcast_by_the_watcher() {
        let mut fx = fixture();
        let paths = Arc::clone(&fx.world.paths);
        let mut rx = subscribe(&fx.world.store, Access::Privileged);
        let _watchers = watch_character_profiles(&paths, fx.world.handle()).expect("掛得上監看");
        save(&mut fx.world, Value::Array(vec![ch("mine")]));
        std::thread::sleep(Duration::from_millis(50));
        std::fs::write(paths.character_profiles_file(), r#"[{"body":"flat","edits":{"top:x":{"rev":1,"cells":{"0":null}}}}]"#)
            .expect("寫得進去");
        std::thread::sleep(Duration::from_millis(600));
        fx.world.run_queued_jobs();
        assert!(received(&mut rx).is_empty());
        assert_eq!(character_profiles(&mut fx.world).iter().map(|p| p.id.clone()).collect::<Vec<_>>(), vec![Some("mine".into())]);
    }

    #[test]
    fn an_external_items_rewrite_is_followed() {
        let mut fx = fixture();
        let paths = Arc::clone(&fx.world.paths);
        let mut rx = subscribe(&fx.world.store, Access::Privileged);
        let _watchers = watch_character_profiles(&paths, fx.world.handle()).expect("掛得上監看");
        std::thread::sleep(Duration::from_millis(50));
        std::fs::write(paths.wardrobe_items_file(), json!([item("custom_new")]).to_string()).expect("寫得進去");
        let got = wait_for_broadcast(&mut fx.world, &mut rx);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0]["items"][0]["id"], "custom_new");
        assert_eq!(got[0]["profiles"].as_array().map(Vec::len), Some(6));
    }
}
