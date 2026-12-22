//! 從資料夾載入各種素材：`assetLoader.ts`（不含 VS Code 的 `send*ToWebview`）。同步實作，由 [`super::build_asset_cache`]
//! 放進 `spawn_blocking`。每種素材一個函式，回傳 None＝資料夾裡沒有這種素材。

use std::path::Path;

use indexmap::IndexMap;
use serde_json::Value;

use crate::core::messages::{CharacterSpriteSet, FurnitureAssetMessage, PetSpriteFrameSet, SpriteData};

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LoadedFurniture {
    pub catalog: Vec<FurnitureAssetMessage>,
    pub sprites: IndexMap<String, SpriteData>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct LoadedPets {
    pub pets: Vec<PetSpriteFrameSet>,
    pub pet_names: Vec<String>,
}

pub fn load_furniture_assets(root: &Path) -> Option<LoadedFurniture> {
    let _ = root;
    todo!("assets 區塊")
}

/// 後面的覆蓋前面同 id 的（`mergeLoadedAssets`）。
pub fn merge_furniture(base: LoadedFurniture, extra: LoadedFurniture) -> LoadedFurniture {
    let _ = (base, extra);
    todo!("assets 區塊")
}

pub fn load_floor_tiles(root: &Path) -> Option<Vec<SpriteData>> {
    let _ = root;
    todo!("assets 區塊")
}

pub fn load_wall_tiles(root: &Path) -> Option<Vec<Vec<SpriteData>>> {
    let _ = root;
    todo!("assets 區塊")
}

pub fn load_carpet_tiles(root: &Path) -> Option<Vec<Vec<SpriteData>>> {
    let _ = root;
    todo!("assets 區塊")
}

pub fn load_pet_sprites(root: &Path) -> Option<LoadedPets> {
    let _ = root;
    todo!("assets 區塊")
}

pub fn load_external_pet_sprites(root: &Path) -> Option<LoadedPets> {
    let _ = root;
    todo!("assets 區塊")
}

pub fn merge_pets(base: LoadedPets, extra: LoadedPets) -> LoadedPets {
    let _ = (base, extra);
    todo!("assets 區塊")
}

pub fn load_external_character_sprites(root: &Path) -> Vec<CharacterSpriteSet> {
    let _ = root;
    todo!("assets 區塊")
}

pub fn load_default_layout(root: &Path) -> Option<Value> {
    let _ = root;
    todo!("assets 區塊")
}
