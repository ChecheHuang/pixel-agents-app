//! 區塊 (f) 素材：啟動時把 `webview-ui/dist/assets`（家具、地板、牆、地毯、寵物、預設版面）與使用者加的外部素材資料夾
//! （角色 `char_N.png`、寵物、家具）解碼成前端要的像素陣列，快取在記憶體，每個新連線送一次。
//!
//! 取代的 TS 檔：
//! - `server/src/assetLoader.ts`（801 行；`send*ToWebview` 是 VS Code 專用，不搬）→ [`loader`]
//! - `server/src/assetReload.ts` → 本檔的 [`build_asset_cache`]、[`reload_external`]
//! - `clientMessageHandler.ts` 的 `AssetCache` 型別 → 本檔的 [`AssetCache`]
//! - `core/src/assets/pngDecoder.ts`、`characterSheet.ts`、`colorUtils.ts`、`seatedFrame.ts`、`constants.ts` → [`png`]
//! - `core/src/assets/manifestUtils.ts`、`types.ts` → [`manifest`]
//! - `core/src/assets/build.ts`、`loader.ts`：只有 webview-ui 的 vite 建置用，不搬（見 lib.rs）。
//!
//! PNG 解碼用 `png` crate（純 Rust）；像素轉 `#RRGGBB`／`#RRGGBBAA` 字串的規則（alpha 門檻 `PNG_ALPHA_THRESHOLD`、
//! 全不透明不寫 alpha）要跟 TS 的 `rgbaToHex` 完全一樣，前端拿字串直接比對。
//!
//! ## 效能
//!
//! - 解碼在 `spawn_blocking`（幾百張 PNG）；啟動時做一次，之後只有使用者改外部素材資料夾才重做。
//! - 素材訊息很大（家具 sprites 可到數 MB JSON）：**預先序列化成 `Arc<str>`**（[`AssetCache::webview_messages`]），
//!   每個連線只複製指標，不要每次 `webviewReady` 都重新 `serde_json::to_string`。
//!
//! ## 要用真的 Claude session 驗證（其實不需要 Claude，只要前端）
//!
//! - 跟 Node 版逐則比對六種素材訊息的 JSON（同一份 dist 與外部資料夾）：位元組完全相同，或至少 `serde_json::Value` 相等。
//! - 加／移除外部素材資料夾後，角色、寵物、家具立刻更新；新 agent 能穿到外部角色。

pub mod loader;
pub mod manifest;
pub mod png;

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use serde_json::Value;

/// 啟動時建好的素材（TS 的 AssetCache）。`characters`／`pets`／`furniture` 可以被外部資料夾的變動換掉，
/// 其他只來自內建 dist。
#[derive(Debug, Clone, Default)]
pub struct AssetCache {
    /// 外部角色數（新 agent 能選的角色上限要加上它；persistence 區塊的 `palette::set_external_character_count`）。
    pub external_character_count: u32,
    /// 預先序列化的素材訊息，依 `handleWebviewReady` 的順序：characterSpritesLoaded（一定有）、petSpritesLoaded、
    /// floorTilesLoaded、wallTilesLoaded、carpetTilesLoaded、furnitureAssetsLoaded（沒有的就略過）。
    pub webview_messages: Vec<Arc<str>>,
    /// 外部素材變動後重送的那三則（characterSpritesLoaded、petSpritesLoaded、furnitureAssetsLoaded）。
    pub reloadable_messages: Vec<Arc<str>>,
    /// `assets/default-layout-*.json`（版本最大的），persistence 區塊 `layout::load_layout` 用。
    pub default_layout: Option<Value>,
}

/// 整個 server 共用一份（`ServerContext::assets`）。讀多寫少：連線時讀、重載時整份換掉。
#[derive(Debug, Default)]
pub struct AssetStore {
    current: RwLock<Arc<AssetCache>>,
}

impl AssetStore {
    pub fn new(cache: AssetCache) -> Self {
        Self { current: RwLock::new(Arc::new(cache)) }
    }

    /// 目前的快照（拿到後就不受之後的重載影響）。
    pub fn current(&self) -> Arc<AssetCache> {
        // 鎖只包住一次 Arc 複製，持鎖期間不可能 panic；真的中毒時沿用裡面的值（快照本身不會是半寫入狀態）。
        Arc::clone(&self.current.read().unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    pub fn replace(&self, cache: AssetCache) {
        *self.current.write().unwrap_or_else(std::sync::PoisonError::into_inner) = Arc::new(cache);
    }
}

#[derive(Debug, Clone, Copy)]
pub struct BuildAssets<'a> {
    /// 內建素材的根目錄（`webview-ui/dist`，底下有 `assets/`）。
    pub dist_root: &'a Path,
    /// config.json 的 `externalAssetDirectories`。
    pub external_dirs: &'a [PathBuf],
}

/// 解碼全部素材（內部用 `spawn_blocking`）。單一素材壞掉只記 log 並略過，跟 TS 一樣。
pub async fn build_asset_cache(request: BuildAssets<'_>) -> AssetCache {
    let _ = request;
    todo!("assets 區塊")
}

/// 外部素材資料夾變了：只重做角色、寵物、家具，沿用其他部分，回傳新的快取（呼叫端 `AssetStore::replace`、
/// 更新角色上限、把 `reloadable_messages` 送給發出請求的連線）。
pub async fn reload_external(current: &AssetCache, request: BuildAssets<'_>) -> AssetCache {
    let _ = (current, request);
    todo!("assets 區塊")
}
