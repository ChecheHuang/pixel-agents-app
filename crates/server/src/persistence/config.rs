//! `~/.pixel-agents/config.json`：`configPersistence.ts`＋`core/src/directoryCharacters.ts`。
//!
//! 寫入要保留不認得的欄位（VS Code 擴充套件與 Node 版寫的 `vscode` 命名空間、未來的欄位）：讀成
//! `serde_json::Map` 改要改的 key 再寫回，不要整份用 struct 重寫。寫法用 [`super::json_file::write_json_atomic`]。
//!
//! 寫出的形狀照 Node 的 `writeConfig`（`JSON.stringify(readConfig() 的結果)`）：認得的 key 依 Node 的順序
//! （vscode、standalone、externalAssetDirectories、hooksConsent、hooksEnabled、directories、recentCharacters），
//! 每個值都是正規化過的（型別不對的欄位換成預設值）；不認得的 key 接在後面原樣保留（Node 會丟掉它們，
//! 這裡保留是為了讓之後加的欄位、工坊自己寫的欄位不會被 Rust 版洗掉）。
//!
//! 跟 Node 一樣每次都重讀檔案（檔案只有幾 KB；另一個工坊或 VS Code 隨時可能改它，快取反而會讀到舊的）。

use indexmap::IndexMap;
use serde_json::{Map, Value};

use crate::core::adapter::AdapterSetting;
use crate::core::messages::{Directory, DirectoryCharacterOrder};
use crate::core::paths::AppPaths;

use super::json_file::{read_json_file, write_json_atomic};

/// 一個資料夾最多記幾個預設角色（`MAX_DIRECTORY_CHARACTERS`）。
pub const MAX_DIRECTORY_CHARACTERS: usize = 64;
/// 一個資料夾最多幾個標籤。
const MAX_DIRECTORY_TAGS: usize = 10;

/// config.json 裡兩個命名空間（每個介面一份設定）。工坊只用 standalone；vscode 原樣保留（正規化後寫回，跟 Node 一樣）。
const NAMESPACE_VSCODE: &str = "vscode";
pub(crate) const NAMESPACE_STANDALONE: &str = "standalone";

const KEY_EXTERNAL_ASSET_DIRECTORIES: &str = "externalAssetDirectories";
const KEY_HOOKS_CONSENT: &str = "hooksConsent";
const KEY_HOOKS_ENABLED: &str = "hooksEnabled";
const KEY_DIRECTORIES: &str = "directories";
const KEY_RECENT_CHARACTERS: &str = "recentCharacters";
const KEY_AREA_MAPPINGS: &str = "areaMappings";
/// 工坊專用：資料夾路徑 → 標籤。不放在 `directories` 的每一筆裡：0.10.19 以前的版本（與 Node 版）重寫那裡時只留認得的
/// 子欄位，放頂層它們才會原樣保留。
const KEY_DIRECTORY_TAGS: &str = "directoryTags";

const CONSENT_GRANTED: &str = "granted";
const CONSENT_DECLINED: &str = "declined";

/// Node 版寫出的頂層 key（順序就是寫出的順序）。
const KNOWN_TOP_LEVEL_KEYS: [&str; 7] = [
    NAMESPACE_VSCODE,
    NAMESPACE_STANDALONE,
    KEY_EXTERNAL_ASSET_DIRECTORIES,
    KEY_HOOKS_CONSENT,
    KEY_HOOKS_ENABLED,
    KEY_DIRECTORIES,
    KEY_RECENT_CHARACTERS,
];

/// `ADAPTER_SETTING_KEYS`，照 Node 的順序（寫出的順序）。
pub const ADAPTER_SETTINGS: [AdapterSetting; 10] = [
    AdapterSetting::SoundEnabled,
    AdapterSetting::LastSeenVersion,
    AdapterSetting::AlwaysShowLabels,
    AdapterSetting::GhostHeadlessAgents,
    AdapterSetting::WatchAllSessions,
    AdapterSetting::HooksInfoShown,
    AdapterSetting::ShowAreas,
    AdapterSetting::AreaMappings,
    AdapterSetting::BypassPermissions,
    AdapterSetting::ShowHostDirectories,
];

/// `config.json` 解析後的內容（壞掉的欄位照 TS 的 parse* 規則當作沒有）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PixelAgentsConfig {
    pub external_asset_directories: Vec<String>,
    /// standalone 命名空間的 areaMappings（工坊只用 standalone）。寫回時以這個欄位為準。
    pub area_mappings: indexmap::IndexMap<String, Vec<String>>,
    pub user_directories: Vec<UserDirectory>,
    /// 名冊「最近穿過」（palette 索引，最近的在前）。
    pub recent_characters: Vec<u32>,
    /// 每個提供者的同意紀錄；沒有 key＝還沒回答。
    pub hooks_consent: IndexMap<String, HooksConsent>,
    /// 每個提供者的 hook 偏好；沒有 key＝預設（開）。
    pub hooks_enabled: IndexMap<String, bool>,
    /// 完整原文：寫回時保留不認得的欄位。
    pub raw: serde_json::Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UserDirectory {
    pub name: String,
    pub path: String,
    pub characters: Option<Vec<u32>>,
    pub character_order: Option<crate::core::messages::DirectoryCharacterOrder>,
    /// 工坊的資料夾面板用來分組（Node 版沒有）；存在頂層的 `directoryTags`。
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HooksConsent {
    Granted,
    Declined,
    Unanswered,
}

// ── 讀 ──────────────────────────────────────────────────────

/// 讀不到或壞掉就是空設定（Node 也是記 log 後回空設定）。
pub fn read_config(paths: &AppPaths) -> PixelAgentsConfig {
    match read_json_file(&paths.config_file()) {
        Ok(Some(value)) => config_from_value(&value),
        Ok(None) => PixelAgentsConfig::default(),
        Err(error) => {
            eprintln!("[Pixel Agents] 讀 config.json 失敗：{error}");
            PixelAgentsConfig::default()
        }
    }
}

/// 解析（純函式）。不是物件（例如 `[]`、`3`）時各欄位都是預設值，跟 Node 讀 `parsed.xxx` 得到 undefined 一樣。
pub fn config_from_value(value: &Value) -> PixelAgentsConfig {
    let raw = value.as_object().cloned().unwrap_or_default();
    let field = |key: &str| raw.get(key).unwrap_or(&Value::Null);
    let area_mappings = field(NAMESPACE_STANDALONE)
        .as_object()
        .map(|ns| parse_area_mappings(ns.get(KEY_AREA_MAPPINGS).unwrap_or(&Value::Null)))
        .unwrap_or_default();
    PixelAgentsConfig {
        external_asset_directories: string_list(field(KEY_EXTERNAL_ASSET_DIRECTORIES)),
        area_mappings,
        user_directories: with_stored_tags(TaggedDirectories { directories: parse_user_directories(field(KEY_DIRECTORIES)), tags: field(KEY_DIRECTORY_TAGS) }),
        recent_characters: field(KEY_RECENT_CHARACTERS)
            .as_array()
            .map(|list| list.iter().filter_map(js_index).collect())
            .unwrap_or_default(),
        hooks_consent: parse_hooks_consent(field(KEY_HOOKS_CONSENT)),
        hooks_enabled: parse_hooks_enabled(field(KEY_HOOKS_ENABLED)),
        raw,
    }
}

fn string_list(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|list| list.iter().filter_map(|v| v.as_str().map(str::to_owned)).collect())
        .unwrap_or_default()
}

/// JS 的 `Number.isInteger(v) && v >= 0`：`3.0` 也算整數（JSON 的 3.0 在 JS 就是 3）。
pub(crate) fn js_index(value: &Value) -> Option<u32> {
    if let Some(n) = value.as_u64() {
        return u32::try_from(n).ok();
    }
    let n = value.as_f64()?;
    let is_whole = n.is_finite() && n.fract() == 0.0 && n >= 0.0 && n <= f64::from(u32::MAX);
    // 上一行確認過是 u32 範圍內的整數。
    is_whole.then_some(n as u32)
}

fn parse_hooks_consent(raw: &Value) -> IndexMap<String, HooksConsent> {
    let Some(map) = raw.as_object() else { return IndexMap::new() };
    map.iter()
        .filter_map(|(provider, state)| match state.as_str() {
            Some(CONSENT_GRANTED) => Some((provider.clone(), HooksConsent::Granted)),
            Some(CONSENT_DECLINED) => Some((provider.clone(), HooksConsent::Declined)),
            _ => None,
        })
        .collect()
}

fn parse_hooks_enabled(raw: &Value) -> IndexMap<String, bool> {
    let Some(map) = raw.as_object() else { return IndexMap::new() };
    map.iter().filter_map(|(provider, enabled)| enabled.as_bool().map(|b| (provider.clone(), b))).collect()
}

/// 物件 → `{ 資料夾: [標籤] }`，值不是陣列的丟掉、陣列裡不是字串的丟掉；空陣列保留（「沒有偏好的區域」）。
/// 跟 TS 一樣陣列也算物件：`[["a"]]` 會變成 `{ "0": ["a"] }`。
pub fn parse_area_mappings(raw: &Value) -> indexmap::IndexMap<String, Vec<String>> {
    let entries: Vec<(String, &Value)> = match raw {
        Value::Object(map) => map.iter().map(|(k, v)| (k.clone(), v)).collect(),
        Value::Array(list) => list.iter().enumerate().map(|(i, v)| (i.to_string(), v)).collect(),
        _ => return IndexMap::new(),
    };
    entries
        .into_iter()
        .filter_map(|(directory, labels)| labels.as_array().map(|_| (directory, string_list(labels))))
        .collect()
}

/// 陣列裡「有字串 name 與非空字串 path 的物件」才留；預設角色照 [`parse_directory_characters`]。
pub fn parse_user_directories(raw: &Value) -> Vec<UserDirectory> {
    let Some(list) = raw.as_array() else { return Vec::new() };
    list.iter()
        .filter_map(|entry| {
            let object = entry.as_object()?;
            let name = object.get("name")?.as_str()?;
            let path = object.get("path")?.as_str().filter(|p| !p.is_empty())?;
            Some(user_directory_with_characters(UserDirectoryInput {
                name,
                path,
                characters: object.get("characters").unwrap_or(&Value::Null),
                character_order: object.get("characterOrder").unwrap_or(&Value::Null),
                tags: &Value::Null,
            }))
        })
        .collect()
}

struct TaggedDirectories<'a> {
    directories: Vec<UserDirectory>,
    tags: &'a Value,
}

fn with_stored_tags(input: TaggedDirectories<'_>) -> Vec<UserDirectory> {
    input
        .directories
        .into_iter()
        .map(|directory| {
            let tags = input.tags.get(&directory.path).map(parse_directory_tags).unwrap_or_default();
            UserDirectory { tags, ..directory }
        })
        .collect()
}

/// 資料夾＋還沒驗證的預設角色欄位（`withDirectoryCharacters` 的 `raw`）。
#[derive(Debug, Clone, Copy)]
pub struct UserDirectoryInput<'a> {
    pub name: &'a str,
    pub path: &'a str,
    pub characters: &'a Value,
    pub character_order: &'a Value,
    pub tags: &'a Value,
}

/// `withDirectoryCharacters`：只在有預設角色時才存欄位；順序是預設（priority）就不存 characterOrder。
pub fn user_directory_with_characters(input: UserDirectoryInput<'_>) -> UserDirectory {
    let tags = parse_directory_tags(input.tags);
    let characters = parse_directory_characters(input.characters);
    if characters.is_empty() {
        return UserDirectory { name: input.name.to_owned(), path: input.path.to_owned(), characters: None, character_order: None, tags };
    }
    let order = parse_character_order(input.character_order);
    UserDirectory {
        name: input.name.to_owned(),
        path: input.path.to_owned(),
        characters: Some(characters),
        character_order: (order == DirectoryCharacterOrder::Random).then_some(order),
        tags,
    }
}

/// 去掉前後空白與空的、去重、最多 [`MAX_DIRECTORY_TAGS`] 個。
pub fn parse_directory_tags(raw: &Value) -> Vec<String> {
    string_list(raw).iter().map(|tag| tag.trim()).filter(|tag| !tag.is_empty()).fold(Vec::new(), |mut out, tag| {
        if out.len() < MAX_DIRECTORY_TAGS && !out.iter().any(|known| known == tag) {
            out.push(tag.to_owned());
        }
        out
    })
}

/// 非負整數、去重（第一次出現的優先）、最多 [`MAX_DIRECTORY_CHARACTERS`] 個。
pub fn parse_directory_characters(raw: &Value) -> Vec<u32> {
    let Some(list) = raw.as_array() else { return Vec::new() };
    list.iter().filter_map(js_index).fold(Vec::new(), |mut out, index| {
        if out.len() < MAX_DIRECTORY_CHARACTERS && !out.contains(&index) {
            out.push(index);
        }
        out
    })
}

/// 只有 `'random'` 是 random，其他一律 priority。
pub fn parse_character_order(raw: &Value) -> DirectoryCharacterOrder {
    if raw.as_str() == Some("random") {
        DirectoryCharacterOrder::Random
    } else {
        DirectoryCharacterOrder::Priority
    }
}

/// 角色重新編號（新增或刪除角色）後，資料夾預設角色跟著換（`withDirectoryCharacters`）。
pub fn with_directory_characters(directory: &Directory, characters: Option<Vec<u32>>) -> Directory {
    let list: Vec<Value> = characters.unwrap_or_default().into_iter().map(Value::from).collect();
    let order = match directory.character_order {
        Some(DirectoryCharacterOrder::Random) => Value::from("random"),
        _ => Value::Null,
    };
    let stored = user_directory_with_characters(UserDirectoryInput {
        name: &directory.name,
        path: &directory.path,
        characters: &Value::Array(list),
        character_order: &order,
        tags: &Value::from(directory.tags.clone()),
    });
    Directory { characters: stored.characters, character_order: stored.character_order, ..directory.clone() }
}

// ── 寫 ──────────────────────────────────────────────────────

pub fn write_config(paths: &AppPaths, config: &PixelAgentsConfig) -> std::io::Result<()> {
    keep_unreadable_copy(paths)?;
    write_json_atomic(&paths.config_file(), &config_to_value(config))
}

/// 現有的檔案讀不懂（手改時少一個逗號）時，[`read_config`] 給的是空設定，寫回去就把使用者的設定全洗掉了：先留一份原檔。
fn keep_unreadable_copy(paths: &AppPaths) -> std::io::Result<()> {
    let file = paths.config_file();
    match read_json_file(&file) {
        Err(error) if error.kind() == std::io::ErrorKind::InvalidData => {
            let copy = file.with_extension("broken.json");
            eprintln!("[Pixel Agents] config.json 讀不懂（{error}），原檔另存在 {}", copy.display());
            std::fs::copy(&file, copy).map(drop)
        }
        _ => Ok(()),
    }
}

/// 要寫進檔案的 JSON（純函式，見模組說明的形狀）。
pub fn config_to_value(config: &PixelAgentsConfig) -> Value {
    let field = |key: &str| config.raw.get(key);
    let known: [(&str, Value); 7] = [
        (NAMESPACE_VSCODE, namespace_value(NamespaceInput { raw: field(NAMESPACE_VSCODE), area_mappings: None })),
        (
            NAMESPACE_STANDALONE,
            namespace_value(NamespaceInput { raw: field(NAMESPACE_STANDALONE), area_mappings: Some(&config.area_mappings) }),
        ),
        (KEY_EXTERNAL_ASSET_DIRECTORIES, Value::from(config.external_asset_directories.clone())),
        (
            KEY_HOOKS_CONSENT,
            Value::Object(
                config
                    .hooks_consent
                    .iter()
                    .filter_map(|(provider, state)| consent_text(*state).map(|text| (provider.clone(), Value::from(text))))
                    .collect(),
            ),
        ),
        (
            KEY_HOOKS_ENABLED,
            Value::Object(config.hooks_enabled.iter().map(|(provider, on)| (provider.clone(), Value::from(*on))).collect()),
        ),
        (KEY_DIRECTORIES, Value::Array(config.user_directories.iter().map(user_directory_value).collect())),
        (KEY_RECENT_CHARACTERS, Value::from(config.recent_characters.clone())),
    ];
    let unknown = config.raw.iter().filter(|(key, _)| !KNOWN_TOP_LEVEL_KEYS.contains(&key.as_str()) && key.as_str() != KEY_DIRECTORY_TAGS);
    let tags: Map<String, Value> = config
        .user_directories
        .iter()
        .filter(|directory| !directory.tags.is_empty())
        .map(|directory| (directory.path.clone(), Value::from(directory.tags.clone())))
        .collect();
    let tags = (!tags.is_empty()).then(|| (KEY_DIRECTORY_TAGS.to_owned(), Value::Object(tags)));
    let object: Map<String, Value> =
        known.into_iter().map(|(key, value)| (key.to_owned(), value)).chain(unknown.map(|(k, v)| (k.clone(), v.clone()))).chain(tags).collect();
    Value::Object(object)
}

fn consent_text(state: HooksConsent) -> Option<&'static str> {
    match state {
        HooksConsent::Granted => Some(CONSENT_GRANTED),
        HooksConsent::Declined => Some(CONSENT_DECLINED),
        HooksConsent::Unanswered => None,
    }
}

/// 存檔的資料夾：`{ name, path, characters?, characterOrder? }`（照 Node 的欄位順序）。
pub(crate) fn user_directory_value(directory: &UserDirectory) -> Value {
    let mut object = Map::new();
    object.insert("name".into(), Value::from(directory.name.clone()));
    object.insert("path".into(), Value::from(directory.path.clone()));
    if let Some(characters) = &directory.characters {
        object.insert("characters".into(), Value::from(characters.clone()));
    }
    if directory.character_order == Some(DirectoryCharacterOrder::Random) {
        object.insert("characterOrder".into(), Value::from("random"));
    }
    Value::Object(object)
}

#[derive(Debug, Clone, Copy)]
struct NamespaceInput<'a> {
    raw: Option<&'a Value>,
    /// 有給就用它當 areaMappings（standalone 以 PixelAgentsConfig 的欄位為準）。
    area_mappings: Option<&'a IndexMap<String, Vec<String>>>,
}

/// 一個命名空間正規化後的值：已知設定照順序、型別不對用預設值；不認得的 key 接在後面。
fn namespace_value(input: NamespaceInput<'_>) -> Value {
    let empty = Map::new();
    let raw = input.raw.and_then(Value::as_object).unwrap_or(&empty);
    let known = ADAPTER_SETTINGS.iter().map(|setting| {
        let value = match (setting, input.area_mappings) {
            (AdapterSetting::AreaMappings, Some(mappings)) => area_mappings_value(mappings),
            _ => normalized_setting(*setting, raw.get(setting.key())),
        };
        (setting.key().to_owned(), value)
    });
    let unknown = raw
        .iter()
        .filter(|(key, _)| !ADAPTER_SETTINGS.iter().any(|setting| setting.key() == key.as_str()))
        .map(|(k, v)| (k.clone(), v.clone()));
    Value::Object(known.chain(unknown).collect())
}

pub(crate) fn area_mappings_value(mappings: &IndexMap<String, Vec<String>>) -> Value {
    Value::Object(mappings.iter().map(|(k, v)| (k.clone(), Value::from(v.clone()))).collect())
}

/// `parseAdapterSettings` 的單一欄位：型別對就用，不對就是預設值。
pub(crate) fn normalized_setting(setting: AdapterSetting, raw: Option<&Value>) -> Value {
    match setting {
        AdapterSetting::LastSeenVersion => {
            Value::from(raw.and_then(Value::as_str).map(str::to_owned).unwrap_or_default())
        }
        AdapterSetting::AreaMappings => area_mappings_value(&parse_area_mappings(raw.unwrap_or(&Value::Null))),
        _ => Value::from(raw.and_then(Value::as_bool).unwrap_or_else(|| default_flag(setting))),
    }
}

/// 布林設定的預設值：見 `AdapterSetting::is_on_by_default`。
fn default_flag(setting: AdapterSetting) -> bool {
    setting.is_on_by_default()
}

// ── hook 同意與偏好（每個提供者一份，全機共用）──────────────

#[derive(Debug, Clone, Copy)]
pub struct ProviderKey<'a> {
    pub paths: &'a AppPaths,
    pub provider_id: &'a str,
}

/// 讀 → 改 → 有變才寫。`change` 回傳 false 代表沒變。
fn update_config(paths: &AppPaths, change: impl FnOnce(&mut PixelAgentsConfig) -> bool) -> std::io::Result<()> {
    let mut config = read_config(paths);
    if !change(&mut config) {
        return Ok(());
    }
    write_config(paths, &config)
}

pub fn hooks_consent(key: ProviderKey<'_>) -> HooksConsent {
    read_config(key.paths).hooks_consent.get(key.provider_id).copied().unwrap_or(HooksConsent::Unanswered)
}

/// 同意。取代先前的拒絕時，連拒絕留下的「hook 關」一起刪掉（同一次寫入）：不然安裝失敗後再按「之後再說」，
/// 會停在「沒回答＋hook 關」，同意框永遠不會再出現。
pub fn grant_hooks_consent(key: ProviderKey<'_>) -> std::io::Result<()> {
    update_config(key.paths, |config| {
        let previous = config.hooks_consent.get(key.provider_id).copied();
        if previous == Some(HooksConsent::Granted) {
            return false;
        }
        config.hooks_consent.insert(key.provider_id.to_owned(), HooksConsent::Granted);
        if previous == Some(HooksConsent::Declined) {
            config.hooks_enabled.shift_remove(key.provider_id);
        }
        true
    })
}

/// 拒絕：同一次寫入記下 declined 並把偏好設成關（兩者必須一起成功或一起失敗）。
pub fn record_hooks_decline(key: ProviderKey<'_>) -> std::io::Result<()> {
    update_config(key.paths, |config| {
        let already = config.hooks_consent.get(key.provider_id) == Some(&HooksConsent::Declined)
            && config.hooks_enabled.get(key.provider_id) == Some(&false);
        if already {
            return false;
        }
        config.hooks_consent.insert(key.provider_id.to_owned(), HooksConsent::Declined);
        config.hooks_enabled.insert(key.provider_id.to_owned(), false);
        true
    })
}

/// 「之後再說」撤回之前的回答（`clearHooksAnswer`）。
pub fn clear_hooks_answer(key: ProviderKey<'_>) -> std::io::Result<()> {
    update_config(key.paths, |config| {
        let had_consent = config.hooks_consent.shift_remove(key.provider_id).is_some();
        let had_preference = config.hooks_enabled.shift_remove(key.provider_id).is_some();
        had_consent || had_preference
    })
}

/// 只刪掉同意紀錄、不動偏好（`clearHooksConsent`）：撤回一個「允許」時用（hooks 區塊的同意流程需要）。
pub fn clear_hooks_consent(key: ProviderKey<'_>) -> std::io::Result<()> {
    update_config(key.paths, |config| config.hooks_consent.shift_remove(key.provider_id).is_some())
}

/// 預設 true。
pub fn hooks_enabled(key: ProviderKey<'_>) -> bool {
    read_config(key.paths).hooks_enabled.get(key.provider_id).copied().unwrap_or(true)
}

pub fn enable_hooks_preference(key: ProviderKey<'_>) -> std::io::Result<()> {
    set_hooks_preference(key, true)
}

pub fn disable_hooks_preference(key: ProviderKey<'_>) -> std::io::Result<()> {
    set_hooks_preference(key, false)
}

/// `setHooksEnabled`：明確寫入 true／false（跟「刪掉 key 回到預設」不同，那是 clear_hooks_answer）。
fn set_hooks_preference(key: ProviderKey<'_>, enabled: bool) -> std::io::Result<()> {
    update_config(key.paths, |config| {
        if config.hooks_enabled.get(key.provider_id) == Some(&enabled) {
            return false;
        }
        config.hooks_enabled.insert(key.provider_id.to_owned(), enabled);
        true
    })
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// 暫存家目錄＋對應的 AppPaths。
    pub fn temp_paths() -> (tempfile::TempDir, AppPaths) {
        let home = tempfile::tempdir().expect("暫存資料夾");
        let paths = AppPaths::new(home.path().to_path_buf());
        (home, paths)
    }

    pub fn write_raw_config(paths: &AppPaths, value: &Value) {
        std::fs::create_dir_all(paths.pixel_agents_dir()).expect("建得了資料夾");
        std::fs::write(paths.config_file(), value.to_string()).expect("寫得進去");
    }

    pub fn raw_config(paths: &AppPaths) -> Value {
        read_json_file(&paths.config_file()).expect("讀得到").expect("檔案存在")
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::{raw_config, temp_paths, write_raw_config};
    use super::*;
    use serde_json::json;

    fn key<'a>(paths: &'a AppPaths, provider_id: &'a str) -> ProviderKey<'a> {
        ProviderKey { paths, provider_id }
    }

    // ── parseAreaMappings ──

    #[test]
    fn area_mappings_are_empty_for_non_objects() {
        for raw in [Value::Null, json!(42), json!("foo"), json!(true)] {
            assert!(parse_area_mappings(&raw).is_empty());
        }
    }

    #[test]
    fn area_mappings_keep_valid_entries_and_filter_the_rest() {
        let input = json!({ "frontend": ["Engineering", 3, "Design"], "bad": "x", "empty": [] });
        let parsed = parse_area_mappings(&input);
        assert_eq!(area_mappings_value(&parsed), json!({ "frontend": ["Engineering", "Design"], "empty": [] }));
    }

    #[test]
    fn area_mappings_treat_an_array_like_js_object_entries() {
        assert_eq!(area_mappings_value(&parse_area_mappings(&json!([["a"], 3]))), json!({ "0": ["a"] }));
    }

    // ── hook 同意與偏好 ──

    #[test]
    fn hooks_default_to_unanswered_and_enabled() {
        let (_home, paths) = temp_paths();
        assert_eq!(hooks_consent(key(&paths, "claude")), HooksConsent::Unanswered);
        assert!(hooks_enabled(key(&paths, "claude")));
        write_raw_config(&paths, &json!({ "standalone": {} }));
        assert_eq!(hooks_consent(key(&paths, "claude")), HooksConsent::Unanswered);
        assert!(hooks_enabled(key(&paths, "claude")));
    }

    #[test]
    fn junk_hook_values_are_dropped() {
        let (_home, paths) = temp_paths();
        write_raw_config(
            &paths,
            &json!({
                "hooksConsent": { "claude": "yes", "other": "declined", "junk": 1 },
                "hooksEnabled": { "claude": "true", "other": false }
            }),
        );
        assert_eq!(hooks_consent(key(&paths, "claude")), HooksConsent::Unanswered);
        assert_eq!(hooks_consent(key(&paths, "other")), HooksConsent::Declined);
        assert_eq!(hooks_consent(key(&paths, "junk")), HooksConsent::Unanswered);
        assert!(hooks_enabled(key(&paths, "claude")));
        assert!(!hooks_enabled(key(&paths, "other")));
    }

    #[test]
    fn grant_is_per_provider_and_idempotent() {
        let (_home, paths) = temp_paths();
        grant_hooks_consent(key(&paths, "claude")).expect("寫得進去");
        assert_eq!(hooks_consent(key(&paths, "claude")), HooksConsent::Granted);
        assert_eq!(hooks_consent(key(&paths, "other")), HooksConsent::Unanswered);
        grant_hooks_consent(key(&paths, "claude")).expect("寫得進去");
        assert_eq!(hooks_consent(key(&paths, "claude")), HooksConsent::Granted);
    }

    #[test]
    fn decline_writes_both_and_clear_undoes_both() {
        let (_home, paths) = temp_paths();
        record_hooks_decline(key(&paths, "claude")).expect("寫得進去");
        assert_eq!(hooks_consent(key(&paths, "claude")), HooksConsent::Declined);
        assert!(!hooks_enabled(key(&paths, "claude")));
        clear_hooks_answer(key(&paths, "claude")).expect("寫得進去");
        assert_eq!(hooks_consent(key(&paths, "claude")), HooksConsent::Unanswered);
        assert!(hooks_enabled(key(&paths, "claude")));
        let raw = raw_config(&paths);
        assert!(raw["hooksConsent"].get("claude").is_none());
        assert!(raw["hooksEnabled"].get("claude").is_none());
    }

    #[test]
    fn a_grant_replacing_a_decline_clears_the_decline_remnant() {
        let (_home, paths) = temp_paths();
        record_hooks_decline(key(&paths, "claude")).expect("寫得進去");
        grant_hooks_consent(key(&paths, "claude")).expect("寫得進去");
        assert_eq!(hooks_consent(key(&paths, "claude")), HooksConsent::Granted);
        assert!(hooks_enabled(key(&paths, "claude")));
        assert!(raw_config(&paths)["hooksEnabled"].get("claude").is_none());
    }

    #[test]
    fn a_repeat_grant_leaves_a_toggle_written_preference_alone() {
        let (_home, paths) = temp_paths();
        grant_hooks_consent(key(&paths, "claude")).expect("寫得進去");
        disable_hooks_preference(key(&paths, "claude")).expect("寫得進去");
        grant_hooks_consent(key(&paths, "claude")).expect("寫得進去");
        assert!(!hooks_enabled(key(&paths, "claude")));
        enable_hooks_preference(key(&paths, "claude")).expect("寫得進去");
        assert_eq!(raw_config(&paths)["hooksEnabled"], json!({ "claude": true }));
    }

    // ── 讀寫整份 ──

    #[test]
    fn a_fresh_write_has_the_node_shape_and_key_order() {
        let (_home, paths) = temp_paths();
        grant_hooks_consent(key(&paths, "claude")).expect("寫得進去");
        let text = std::fs::read_to_string(paths.config_file()).expect("讀得到");
        let expected = json!({
            "vscode": {
                "soundEnabled": true, "lastSeenVersion": "", "alwaysShowLabels": true, "ghostHeadlessAgents": false,
                "watchAllSessions": true, "hooksInfoShown": false, "showAreas": true, "areaMappings": {},
                "bypassPermissions": false, "showHostDirectories": true
            },
            "standalone": {
                "soundEnabled": true, "lastSeenVersion": "", "alwaysShowLabels": true, "ghostHeadlessAgents": false,
                "watchAllSessions": true, "hooksInfoShown": false, "showAreas": true, "areaMappings": {},
                "bypassPermissions": false, "showHostDirectories": true
            },
            "externalAssetDirectories": [],
            "hooksConsent": { "claude": "granted" },
            "hooksEnabled": {},
            "directories": [],
            "recentCharacters": []
        });
        assert_eq!(text, super::super::json_file::to_js_json(&expected));
    }

    #[test]
    fn unknown_keys_survive_a_rewrite_at_both_levels() {
        let (_home, paths) = temp_paths();
        write_raw_config(
            &paths,
            &json!({
                "future": { "x": 1 },
                "standalone": { "soundEnabled": false, "workshopOnly": "keep" },
                "vscode": { "showAreas": true, "vscodeExtra": [1] }
            }),
        );
        grant_hooks_consent(key(&paths, "claude")).expect("寫得進去");
        let raw = raw_config(&paths);
        assert_eq!(raw["future"], json!({ "x": 1 }));
        assert_eq!(raw["standalone"]["workshopOnly"], "keep");
        assert_eq!(raw["standalone"]["soundEnabled"], false);
        assert_eq!(raw["vscode"]["vscodeExtra"], json!([1]));
        assert_eq!(raw["vscode"]["showAreas"], true);
        let keys: Vec<&String> = raw.as_object().expect("物件").keys().collect();
        assert_eq!(keys.last().map(|k| k.as_str()), Some("future"));
    }

    #[test]
    fn malformed_settings_coerce_to_defaults() {
        let parsed = config_from_value(&json!({
            "vscode": { "showAreas": "yes please", "areaMappings": "not-an-object", "bypassPermissions": "sure" },
            "standalone": { "showAreas": true, "areaMappings": { "frontend": "broken" }, "bypassPermissions": true }
        }));
        assert!(parsed.area_mappings.is_empty());
        let written = config_to_value(&parsed);
        assert_eq!(written["vscode"]["showAreas"], true);
        assert_eq!(written["vscode"]["bypassPermissions"], false);
        assert_eq!(written["vscode"]["areaMappings"], json!({}));
        assert_eq!(written["standalone"]["showAreas"], true);
        assert_eq!(written["standalone"]["bypassPermissions"], true);
    }

    #[test]
    fn a_broken_file_reads_as_empty() {
        let (_home, paths) = temp_paths();
        std::fs::create_dir_all(paths.pixel_agents_dir()).expect("建得了資料夾");
        std::fs::write(paths.config_file(), "{ nope").expect("寫得進去");
        assert_eq!(read_config(&paths), PixelAgentsConfig::default());
        assert_eq!(config_from_value(&json!([1, 2])), PixelAgentsConfig::default());
    }

    #[test]
    fn user_directories_round_trip_and_malformed_entries_are_dropped() {
        let parsed = parse_user_directories(&json!([
            { "name": "Good", "path": "/tmp/good" },
            { "name": "Nameless" },
            { "path": "/tmp/pathless-name-missing" },
            { "name": 42, "path": "/tmp/bad-name" },
            { "name": "x", "path": "" },
            "not-an-object",
            null,
            { "name": "Chars", "path": "/c", "characters": [2, 0, 2, -1, 1.5, "3", null, 5], "characterOrder": "random" },
            { "name": "NoChars", "path": "/n", "characters": [], "characterOrder": "random" }
        ]));
        let values: Vec<Value> = parsed.iter().map(user_directory_value).collect();
        assert_eq!(
            values,
            vec![
                json!({ "name": "Good", "path": "/tmp/good" }),
                json!({ "name": "Chars", "path": "/c", "characters": [2, 0, 5], "characterOrder": "random" }),
                json!({ "name": "NoChars", "path": "/n" }),
            ]
        );
        assert!(parse_user_directories(&json!({ "name": "x", "path": "/tmp" })).is_empty());
    }

    #[test]
    fn directory_characters_are_capped_and_deduped() {
        let many: Vec<u32> = (0..100).collect();
        assert_eq!(parse_directory_characters(&json!(many)).len(), MAX_DIRECTORY_CHARACTERS);
        assert!(parse_directory_characters(&json!({ "0": 1 })).is_empty());
        assert_eq!(parse_directory_characters(&json!([3.0, 3])), vec![3]);
    }

    #[test]
    fn character_order_defaults_to_priority() {
        assert_eq!(parse_character_order(&json!("random")), DirectoryCharacterOrder::Random);
        for raw in [json!("priority"), json!("shuffle"), Value::Null] {
            assert_eq!(parse_character_order(&raw), DirectoryCharacterOrder::Priority);
        }
    }

    #[test]
    fn tags_live_in_their_own_top_level_field_so_older_versions_keep_them() {
        let raw = json!({ "directories": [{ "name": "A", "path": "/a" }, { "name": "B", "path": "/b" }], "directoryTags": { "/a": ["工作"], "/gone": ["x"] } });
        let config = config_from_value(&raw);
        assert_eq!(config.user_directories[0].tags, vec!["工作"]);
        let written = config_to_value(&config);
        assert_eq!(written["directoryTags"], json!({ "/a": ["工作"] }));
        assert_eq!(written["directories"][0], json!({ "name": "A", "path": "/a" }));
        assert!(config_to_value(&config_from_value(&json!({}))).get("directoryTags").is_none());
    }

    #[test]
    fn a_config_that_cannot_be_read_is_kept_aside_before_it_is_replaced() {
        let (_home, paths) = test_support::temp_paths();
        std::fs::create_dir_all(paths.pixel_agents_dir()).expect("建得了資料夾");
        std::fs::write(paths.config_file(), "{ broken").expect("寫得進去");
        write_config(&paths, &read_config(&paths)).expect("寫得進去");
        assert_eq!(std::fs::read_to_string(paths.config_file().with_extension("broken.json")).expect("留了一份"), "{ broken");
    }

    #[test]
    fn with_directory_characters_drops_the_order_with_an_emptied_list() {
        let directory = Directory {
            tags: Vec::new(),
            last_used: None,
            name: "P".into(),
            path: "/p".into(),
            source: crate::core::messages::DirectorySource::User,
            characters: Some(vec![1]),
            character_order: Some(DirectoryCharacterOrder::Random),
        };
        let emptied = with_directory_characters(&directory, Some(vec![]));
        assert_eq!((emptied.characters, emptied.character_order), (None, None));
        let kept = with_directory_characters(&directory, Some(vec![4, 4, 2]));
        assert_eq!(kept.characters, Some(vec![4, 2]));
        assert_eq!(kept.character_order, Some(DirectoryCharacterOrder::Random));
    }

    #[test]
    fn recent_characters_keep_only_non_negative_integers() {
        let parsed = config_from_value(&json!({ "recentCharacters": [3, -1, 2.5, "1", 0, 4.0] }));
        assert_eq!(parsed.recent_characters, vec![3, 0, 4]);
    }
}
