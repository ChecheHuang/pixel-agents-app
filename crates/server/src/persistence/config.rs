//! `~/.pixel-agents/config.json`：`configPersistence.ts`＋`core/src/directoryCharacters.ts`。
//!
//! 寫入要保留不認得的欄位（VS Code 擴充套件與 Node 版寫的 `vscode` 命名空間、未來的欄位）：讀成
//! `serde_json::Map` 改要改的 key 再寫回，不要整份用 struct 重寫。寫法用 [`super::json_file::write_json_atomic`]。

use serde_json::Value;

use crate::core::messages::Directory;
use crate::core::paths::AppPaths;

/// `config.json` 解析後的內容（壞掉的欄位照 TS 的 parse* 規則當作沒有）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PixelAgentsConfig {
    pub external_asset_directories: Vec<String>,
    pub area_mappings: indexmap::IndexMap<String, Vec<String>>,
    pub user_directories: Vec<UserDirectory>,
    /// 完整原文：寫回時保留不認得的欄位。
    pub raw: serde_json::Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UserDirectory {
    pub name: String,
    pub path: String,
    pub characters: Option<Vec<u32>>,
    pub character_order: Option<crate::core::messages::DirectoryCharacterOrder>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HooksConsent {
    Granted,
    Declined,
    Unanswered,
}

pub fn read_config(paths: &AppPaths) -> PixelAgentsConfig {
    let _ = paths;
    todo!("persistence 區塊")
}

pub fn write_config(paths: &AppPaths, config: &PixelAgentsConfig) -> std::io::Result<()> {
    let _ = (paths, config);
    todo!("persistence 區塊")
}

pub fn parse_area_mappings(raw: &Value) -> indexmap::IndexMap<String, Vec<String>> {
    let _ = raw;
    todo!("persistence 區塊")
}

pub fn parse_user_directories(raw: &Value) -> Vec<UserDirectory> {
    let _ = raw;
    todo!("persistence 區塊")
}

/// 角色重新編號（新增或刪除角色）後，資料夾預設角色跟著換（`withDirectoryCharacters`）。
pub fn with_directory_characters(directory: &Directory, characters: Option<Vec<u32>>) -> Directory {
    let _ = (directory, characters);
    todo!("persistence 區塊")
}

#[derive(Debug, Clone, Copy)]
pub struct ProviderKey<'a> {
    pub paths: &'a AppPaths,
    pub provider_id: &'a str,
}

pub fn hooks_consent(key: ProviderKey<'_>) -> HooksConsent {
    let _ = key;
    todo!("persistence 區塊")
}

pub fn grant_hooks_consent(key: ProviderKey<'_>) -> std::io::Result<()> {
    let _ = key;
    todo!("persistence 區塊")
}

/// 拒絕：同一次寫入記下 declined 並把偏好設成關（兩者必須一起成功或一起失敗）。
pub fn record_hooks_decline(key: ProviderKey<'_>) -> std::io::Result<()> {
    let _ = key;
    todo!("persistence 區塊")
}

/// 「之後再說」撤回之前的回答（`clearHooksAnswer`）。
pub fn clear_hooks_answer(key: ProviderKey<'_>) -> std::io::Result<()> {
    let _ = key;
    todo!("persistence 區塊")
}

/// 只刪掉同意紀錄、不動偏好（`clearHooksConsent`）：撤回一個「允許」時用（hooks 區塊的同意流程需要）。
pub fn clear_hooks_consent(key: ProviderKey<'_>) -> std::io::Result<()> {
    let _ = key;
    todo!("persistence 區塊")
}

/// 預設 true。
pub fn hooks_enabled(key: ProviderKey<'_>) -> bool {
    let _ = key;
    todo!("persistence 區塊")
}

pub fn enable_hooks_preference(key: ProviderKey<'_>) -> std::io::Result<()> {
    let _ = key;
    todo!("persistence 區塊")
}

pub fn disable_hooks_preference(key: ProviderKey<'_>) -> std::io::Result<()> {
    let _ = key;
    todo!("persistence 區塊")
}
