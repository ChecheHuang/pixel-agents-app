//! 區塊 (e) 設定檔與清單：`~/.pixel-agents/` 底下各種 JSON 檔的讀寫、資料夾、角色、對話清單、用量。
//!
//! 取代的 TS 檔（`pixel-agents/server/src/`，另有兩個 `core/src`）：
//! - `configPersistence.ts`＋`core/src/directoryCharacters.ts` → [`config`]
//! - `fileStateAdapter.ts` → [`state_adapter`]
//! - `directories.ts`＋`hostDirectory.ts` → [`directories`]
//! - `directorySuggestions.ts` → [`suggestions`]
//! - `conversations.ts` → [`conversations`]
//! - `usageLimits.ts` → [`usage_limits`]
//! - `characterProfilesStore.ts`、`characterProfilesPersistence.ts`、`core/src/characterProfiles.ts`、
//!   `core/src/defaultCharacterProfiles.ts`、`core/src/wardrobeItems.ts`、`core/src/localId.ts` → [`characters`]
//! - `characterRemap.ts` → [`remap`]
//! - `paletteAssigner.ts`＋`core/src/paletteUtils.ts` → [`palette`]
//! - `cardOrder.ts` → [`card_order`]；`recentCharacters.ts` → [`recent`]
//! - `layoutPersistence.ts` → [`layout`]
//! - `jsonFileWatcher.ts` → [`json_file`]
//!
//! 檔案格式、檔名、欄位名**一字不改**：使用者從 Node 版升級後要讀得到原本的設定、版面、角色與對話外觀；
//! 工坊自己的 Rust 與 MCP 程式也直接讀其中幾個檔（例如 `config.json`、`standalone-state.json`）。
//!
//! ## 給其他區塊的介面
//!
//! - terminal（a）：[`directories::directory_at`]、[`palette::assign_palette_if_needed`]、[`recent::record_character_use`]。
//! - transcript（b）：[`palette::assign_palette_if_needed`]（外部 agent、隊友）。
//! - hooks（c）：[`config`] 的同意紀錄與 hook 偏好。
//! - client（d）：幾乎全部。
//! - http（g）：[`usage_limits::record_usage_report`]、[`state_adapter::FileStateAdapter`]、各檔的監看
//!   （[`characters::watch_character_profiles`]、[`display_names::watch_display_names`]；
//!   [`layout::watch_layout_file`] 有寫但沒接上，跟 Node standalone 一樣不監看版面檔）。
//!
//! ## 檔案 I/O 放哪裡
//!
//! 這些檔都很小（幾 KB），TS 是同步讀寫。Rust 版在 World 執行緒上同步讀寫可以接受（World 本來就是單一執行緒，
//! 跟 Node 的事件迴圈一樣），但**不能在 tokio worker 上做**。要掃 `~/.claude/projects` 的（[`suggestions`]、
//! [`conversations`] 的清單與搜尋）放 `spawn_blocking`，並照 CLAUDE.md 先縮小範圍。
//! 監看檔案（另一個工坊視窗或使用者手改）用 notify（[`json_file`]），**不要**照 TS 的 `fs.watchFile` 每 2 秒輪詢。
//!
//! ## 要用真的 Claude session 驗證
//!
//! - 用 Node 版留下的 `~/.pixel-agents`（config、layout、character-profiles、conversations、usage-limits）啟動：全部讀得到。
//! - 改角色、版面、資料夾後重開，內容留著；兩個工坊同時開時，一邊改另一邊會跟著更新。
//! - 對話清單（含標題、角色外觀）、搜尋、接續對話與 Node 版一致；大量對話時不卡畫面。

pub mod card_order;
pub mod characters;
pub mod config;
pub mod conversations;
pub mod directories;
pub mod display_names;
pub mod json_file;
pub mod layout;
pub mod palette;
pub mod projects;
pub mod recent;
pub mod remap;
pub mod state_adapter;
pub mod suggestions;
#[cfg(test)]
pub(crate) mod test_provider;
pub mod usage_limits;

/// persistence 區塊在 World 裡的狀態：設定檔的記憶體快取（TS 的模組層級變數，例如 usageLimits 的 `cache`、
/// characterProfilesStore 的 `cachedJsonFile`、paletteAssigner 的 `externalCharacterCount`）。
/// `new()` 必須能在測試的 World 裡直接建立（不讀檔，第一次用到才讀）。
#[derive(Debug, Default)]
pub struct PersistenceState {
    /// 驗證過的角色清單（原樣的 JSON 物件，寫回時不掉欄位）；None＝還沒讀。
    pub(crate) profiles: Option<Vec<serde_json::Map<String, serde_json::Value>>>,
    /// 驗證過的衣櫃零件；None＝還沒讀。
    pub(crate) items: Option<Vec<serde_json::Value>>,
    /// 外部素材資料夾裡的 char_N.png 數（palette 接在角色後面）。
    pub(crate) external_character_count: u32,
    /// usage-limits.json 的內容（提供者 id → 最後一次回報）；None＝還沒讀。
    pub(crate) usage: Option<serde_json::Map<String, serde_json::Value>>,
    /// display-names.json 的內容（agent 與資料夾的名字）；None＝還沒讀。
    pub(crate) display_names: Option<display_names::DisplayNames>,
}

impl PersistenceState {
    pub fn new() -> Self {
        Self::default()
    }
}

