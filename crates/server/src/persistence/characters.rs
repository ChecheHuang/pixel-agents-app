//! 角色（衣櫃）設定：`characterProfilesStore.ts`、`characterProfilesPersistence.ts`，以及共用的
//! `core/src/characterProfiles.ts`（驗證、正規化、重新編號）、`core/src/defaultCharacterProfiles.ts`（預設角色）、
//! `core/src/wardrobeItems.ts`、`core/src/localId.ts`。
//! 檔案：`AppPaths::character_profiles_file`、`AppPaths::wardrobe_items_file`。

use serde_json::Value;

use crate::core::messages::{AgentLook, CharacterProfile, ServerMessage, WardrobeItem};
use crate::core::paths::AppPaths;
use crate::core::world::{RuntimeHandle, World};

use super::json_file::JsonFileWatcher;

/// 目前的角色清單（快取在 PersistenceState；檔案不存在或無效時是預設角色）。
pub fn character_profiles(world: &mut World) -> Vec<CharacterProfile> {
    let _ = world;
    todo!("persistence 區塊")
}

pub fn wardrobe_items(world: &mut World) -> Vec<WardrobeItem> {
    let _ = world;
    todo!("persistence 區塊")
}

pub struct ProfilesLoaded {
    pub save_id: Option<String>,
    pub profiles: Vec<CharacterProfile>,
    pub items: Vec<WardrobeItem>,
    /// 重新編號後改變的 agent 外觀（空的就不送這個欄位）。
    pub agent_looks: Vec<AgentLook>,
}

pub fn character_profiles_loaded_message(loaded: ProfilesLoaded) -> ServerMessage {
    let _ = loaded;
    todo!("persistence 區塊")
}

/// 被拒絕的儲存（唯讀連線或內容無效）的回覆：目前的清單＋原本的 saveId。
pub fn refused_save_answer(world: &mut World, save_id: &Value) -> ServerMessage {
    let _ = (world, save_id);
    todo!("persistence 區塊")
}

#[derive(Clone, Copy)]
pub struct SaveProfiles<'a> {
    pub profiles: &'a Value,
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
pub fn save_character_profiles(world: &mut World, save: SaveProfiles<'_>) -> SaveProfilesOutcome {
    let _ = (world, save);
    todo!("persistence 區塊")
}

/// 監看兩個檔，別的程序改了就重新編號並廣播（`watchCharacterProfiles`）。
pub fn watch_character_profiles(paths: &AppPaths, runtime: RuntimeHandle) -> notify::Result<Vec<JsonFileWatcher>> {
    let _ = (paths, runtime);
    todo!("persistence 區塊")
}
