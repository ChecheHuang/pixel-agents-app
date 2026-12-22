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
//! - JS 的值規則（真假值、`String(x)`、物件 key 順序）→ [`js`]
//!
//! ## 輸出要跟 Node 逐位元組相同
//!
//! 前端用索引直接取這些結構，所以每則訊息的 JSON 字串要跟 Node 的 `JSON.stringify` 一樣（欄位順序也一樣）。
//! `tests/fixtures/assets` 是一份小素材資料夾（真素材的子集＋各種色彩型態、位元深度與壞檔），
//! `tests/fixtures/assets/node-reference.json` 是 Node 版對它產生的每則訊息的 sha256；測試
//! `fixture_messages_match_node_byte_for_byte` 逐則比對。完整的真素材另有一個要指定資料夾才跑的測試
//! （`PIXEL_AGENTS_ASSETS_DIR`，見 [`tests`]）。重新產生參考值的方法見 `tests/fixtures/assets/README.md`。
//!
//! 刻意跟 TS 不同的地方：
//! - 地毯 PNG 檔尾有多餘位元組時，TS 沒先清掉（其他素材都有清），pngjs 失敗後整類地毯不送；這裡照其他素材清掉。
//! - manifest 寫了離譜的寬高（像素數超過 4096²）時，Node 會配置巨大陣列；這裡把那張圖當讀取失敗略過。
//! - 重載外部素材時，清單裡原本就有的外部資料夾沿用上次解碼的結果，不重讀（TS 每次全部重讀）。
//!   所以改了某個外部資料夾裡的檔案，要先移除再加回那個資料夾才會更新。
//!
//! ## 效能
//!
//! - 解碼在 `spawn_blocking` 裡，各類素材（地板、牆、地毯、內建家具＋寵物、每個外部資料夾）各一條執行緒平行做；
//!   啟動時做一次，之後只有使用者改外部素材資料夾才重做，而且只解碼新加的資料夾。
//! - 素材訊息很大：**預先序列化成 `Arc<str>`**（[`AssetCache::webview_messages`]），每個連線只複製指標。
//!   重載時需要重組的家具與寵物，另外留著每張圖序列化好的片段（[`AssetSources`]），合併時只接字串，不重新解碼。
//!   解碼後的像素陣列用完就丟，不常駐。
//!
//! ## 要用真的前端驗證
//!
//! - 加／移除外部素材資料夾後，角色、寵物、家具立刻更新；新 agent 能穿到外部角色。

pub mod js;
pub mod loader;
pub mod manifest;
pub mod png;

use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use std::thread;
use std::time::Instant;

use serde::Serialize;
use serde_json::Value;

use loader::{LoadedFurniture, LoadedPets};

/// 啟動時建好的素材（TS 的 AssetCache）。`characters`／`pets`／`furniture` 可以被外部資料夾的變動換掉，
/// 其他只來自內建 dist。
#[derive(Debug, Clone, Default)]
pub struct AssetCache {
    /// 外部角色數（新 agent 能選的角色上限要加上它；persistence 區塊的 `palette::set_external_character_count`）。
    pub external_character_count: u32,
    /// 預先序列化的素材訊息，依 `handleWebviewReady` 的順序：characterSpritesLoaded（一定有）、petSpritesLoaded、
    /// floorTilesLoaded、wallTilesLoaded、carpetTilesLoaded、furnitureAssetsLoaded（沒有的就略過）。
    pub webview_messages: Vec<Arc<str>>,
    /// 外部素材變動後重送的那三則（characterSpritesLoaded、petSpritesLoaded、furnitureAssetsLoaded；後兩則沒有就略過）。
    pub reloadable_messages: Vec<Arc<str>>,
    /// `assets/default-layout-*.json`（版本最大的），persistence 區塊 `layout::load_layout` 用。
    pub default_layout: Option<Value>,
    /// 重載外部素材時要重用的部分（只有本模組看得懂，其他區塊不用理）。
    pub sources: Arc<AssetSources>,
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

/// 重組素材訊息用的片段：每張圖已經序列化成 JSON 字串。
#[derive(Debug, Default)]
pub struct AssetSources {
    /// 地板、牆、地毯的訊息（有的才有，依這個順序）。只來自內建素材，重載時原樣沿用。
    tile_messages: Vec<Arc<str>>,
    /// 內建的寵物與家具（內建沒有角色）。
    bundled: Arc<SourceParts>,
    /// 每個外部資料夾一份，依設定裡的順序。
    external: Vec<(PathBuf, Arc<SourceParts>)>,
}

/// 一個來源（內建或某個外部資料夾）的角色、寵物、家具片段。
#[derive(Debug, Default)]
struct SourceParts {
    characters: Vec<Box<str>>,
    pets: Option<LoadedPets<Box<str>>>,
    furniture: Option<LoadedFurniture<Box<str>>>,
}

/// 解碼全部素材（內部用 `spawn_blocking`）。單一素材壞掉只記 log 並略過，跟 TS 一樣。
pub async fn build_asset_cache(request: BuildAssets<'_>) -> AssetCache {
    let dist_root = request.dist_root.to_path_buf();
    let external_dirs = request.external_dirs.to_vec();
    let built = tokio::task::spawn_blocking(move || build_blocking(BuildOwned { dist_root, external_dirs })).await;
    built.unwrap_or_else(|error| {
        eprintln!("[AssetLoader] 載入素材的工作中斷了：{error}");
        assemble(Assemble { sources: Arc::new(AssetSources::default()), default_layout: None })
    })
}

/// 外部素材資料夾變了：只重做角色、寵物、家具，沿用其他部分，回傳新的快取（呼叫端 `AssetStore::replace`、
/// 更新角色上限、把 `reloadable_messages` 送給發出請求的連線）。只解碼新加的資料夾。
pub async fn reload_external(current: &AssetCache, request: BuildAssets<'_>) -> AssetCache {
    let previous = Arc::clone(&current.sources);
    let default_layout = current.default_layout.clone();
    let external_dirs = request.external_dirs.to_vec();
    let reloaded = tokio::task::spawn_blocking(move || {
        let external = load_external_dirs(ExternalLoad { dirs: &external_dirs, previous: &previous.external });
        let sources = AssetSources {
            tile_messages: previous.tile_messages.clone(),
            bundled: Arc::clone(&previous.bundled),
            external,
        };
        assemble(Assemble { sources: Arc::new(sources), default_layout })
    })
    .await;
    reloaded.unwrap_or_else(|error| {
        eprintln!("[AssetLoader] 重載外部素材的工作中斷了，沿用原本的素材：{error}");
        current.clone()
    })
}

#[derive(Debug)]
struct BuildOwned {
    dist_root: PathBuf,
    external_dirs: Vec<PathBuf>,
}

fn build_blocking(request: BuildOwned) -> AssetCache {
    let started = Instant::now();
    let dist = request.dist_root.as_path();
    let (tile_messages, bundled, default_layout, external) = thread::scope(|scope| {
        let floors = scope.spawn(|| loader::load_floor_tiles(dist).map(|t| tiles_message(TileKind::Floor, &t)));
        let walls = scope.spawn(|| loader::load_wall_tiles(dist).map(|t| tiles_message(TileKind::Wall, &t)));
        let carpets = scope.spawn(|| loader::load_carpet_tiles(dist).map(|t| tiles_message(TileKind::Carpet, &t)));
        let layout = scope.spawn(|| loader::load_default_layout(dist));
        let bundled = scope.spawn(|| load_bundled(dist));
        let external = load_external_dirs(ExternalLoad { dirs: &request.external_dirs, previous: &[] });
        let tiles: Vec<Arc<str>> = [floors, walls, carpets].into_iter().filter_map(|h| joined(h, "tiles")).collect();
        (tiles, joined(bundled, "bundled"), joined(layout, "default layout"), external)
    });
    let cache = assemble(Assemble {
        sources: Arc::new(AssetSources { tile_messages, bundled: Arc::new(bundled), external }),
        default_layout,
    });
    let total_bytes: usize = cache.webview_messages.iter().map(|m| m.len()).sum();
    eprintln!(
        "[AssetLoader] 素材載入完成：{} ms，{} 則訊息共 {} bytes，外部角色 {} 個",
        started.elapsed().as_millis(),
        cache.webview_messages.len(),
        total_bytes,
        cache.external_character_count
    );
    cache
}

/// 等執行緒做完；執行緒 panic 時記 log，當作這類素材沒有（TS 的 catch → null）。
fn joined<T: Default>(handle: thread::ScopedJoinHandle<'_, T>, label: &str) -> T {
    handle.join().unwrap_or_else(|_| {
        eprintln!("[AssetLoader] 載入 {label} 時發生錯誤，略過");
        T::default()
    })
}

fn load_bundled(dist: &Path) -> SourceParts {
    SourceParts {
        characters: Vec::new(),
        pets: loader::load_pet_sprites(dist).map(pets_parts),
        furniture: loader::load_furniture_assets(dist).map(furniture_parts),
    }
}

fn load_external(dir: &Path) -> SourceParts {
    SourceParts {
        characters: loader::load_external_character_sprites(dir).iter().map(to_json).collect(),
        pets: loader::load_external_pet_sprites(dir).map(pets_parts),
        furniture: loader::load_furniture_assets(dir).map(furniture_parts),
    }
}

#[derive(Debug, Clone, Copy)]
struct ExternalLoad<'a> {
    dirs: &'a [PathBuf],
    /// 上一次載入的結果：同一個資料夾沿用，不重讀。
    previous: &'a [(PathBuf, Arc<SourceParts>)],
}

/// 依設定順序拿到每個外部資料夾的片段；新的資料夾各開一條執行緒解碼。
fn load_external_dirs(request: ExternalLoad<'_>) -> Vec<(PathBuf, Arc<SourceParts>)> {
    let reuse = |dir: &PathBuf| request.previous.iter().find(|(p, _)| p == dir).map(|(_, parts)| Arc::clone(parts));
    thread::scope(|scope| {
        let pending: Vec<_> = request
            .dirs
            .iter()
            .map(|dir| match reuse(dir) {
                Some(parts) => Ok(parts),
                None => Err(scope.spawn(move || load_external(dir))),
            })
            .collect();
        request
            .dirs
            .iter()
            .zip(pending)
            .map(|(dir, parts)| {
                let parts = parts.unwrap_or_else(|handle| Arc::new(joined(handle, "external assets")));
                (dir.clone(), parts)
            })
            .collect()
    })
}

// ── 序列化 ──────────────────────────────────────────────────

/// 序列化成 JSON。這裡的型別（字串、數字、陣列、字串 key 的物件）不會序列化失敗；萬一失敗記 log 並送 null，
/// 不讓單一素材拖垮 server。
fn to_json<T: Serialize>(value: &T) -> Box<str> {
    serde_json::to_string(value)
        .unwrap_or_else(|error| {
            eprintln!("[AssetLoader] 素材序列化失敗：{error}");
            "null".to_owned()
        })
        .into_boxed_str()
}

fn pets_parts(pets: LoadedPets) -> LoadedPets<Box<str>> {
    LoadedPets { pets: pets.pets.iter().map(to_json).collect(), pet_names: pets.pet_names }
}

fn furniture_parts(furniture: LoadedFurniture) -> LoadedFurniture<Box<str>> {
    LoadedFurniture {
        catalog: furniture.catalog,
        sprites: furniture.sprites.into_iter().map(|(id, sprite)| (id, to_json(&sprite))).collect(),
    }
}

#[derive(Debug, Clone, Copy)]
enum TileKind {
    Floor,
    Wall,
    Carpet,
}

fn tiles_message<T: Serialize>(kind: TileKind, tiles: &T) -> Arc<str> {
    let (message_type, field) = match kind {
        TileKind::Floor => ("floorTilesLoaded", "sprites"),
        TileKind::Wall => ("wallTilesLoaded", "sets"),
        TileKind::Carpet => ("carpetTilesLoaded", "sets"),
    };
    message(message_type, &[(field, &to_json(tiles))])
}

/// `{"type":"<type>","<欄位>":<JSON>,...}`。type 與欄位名稱都是本檔的常數（不需要跳脫）。
fn message(message_type: &str, fields: &[(&str, &str)]) -> Arc<str> {
    let body: String = fields.iter().map(|(name, json)| format!(",\"{name}\":{json}")).collect();
    Arc::from(format!("{{\"type\":\"{message_type}\"{body}}}"))
}

/// `[a,b,c]`，每個元素已經是 JSON。
fn json_array<'a>(items: impl IntoIterator<Item = &'a Box<str>>) -> String {
    let joined: Vec<&str> = items.into_iter().map(|s| &**s).collect();
    format!("[{}]", joined.join(","))
}

/// 家具的圖：`Object.fromEntries(Map)` 的結果，key 依 JS 物件順序（數字 key 排前面）。
fn sprites_object(sprites: &indexmap::IndexMap<String, Box<str>>) -> String {
    let ordered = js::js_key_order(sprites.iter().map(|(k, v)| (k.clone(), v)));
    let entries: Vec<String> = ordered.iter().map(|(k, v)| format!("{}:{}", to_json(k), v)).collect();
    format!("{{{}}}", entries.join(","))
}

#[derive(Debug)]
struct Assemble {
    sources: Arc<AssetSources>,
    default_layout: Option<Value>,
}

/// 依 `assetReload.ts` 的合併規則（內建在前、外部依序在後）組出各則訊息。純計算。
fn assemble(request: Assemble) -> AssetCache {
    let sources = &request.sources;
    let externals = sources.external.iter().map(|(_, parts)| parts.as_ref());
    let characters: Vec<&Box<str>> = externals.clone().flat_map(|p| p.characters.iter()).collect();
    // 寵物：內建用內建的載入器，外部用外部的（assetReload.ts 刻意的不對稱）；有就接上
    let pets = std::iter::once(sources.bundled.as_ref())
        .chain(externals.clone())
        .filter_map(|p| p.pets.clone())
        .reduce(loader::merge_pets);
    let furniture = std::iter::once(sources.bundled.as_ref())
        .chain(externals)
        .filter_map(|p| p.furniture.clone())
        .reduce(loader::merge_furniture);

    let characters_message = message("characterSpritesLoaded", &[("characters", &json_array(characters.iter().copied()))]);
    let pets_message = pets.map(|p| {
        message("petSpritesLoaded", &[("pets", &json_array(&p.pets)), ("petNames", &to_json(&p.pet_names))])
    });
    let furniture_message = furniture.map(|f| {
        message("furnitureAssetsLoaded", &[("catalog", &to_json(&f.catalog)), ("sprites", &sprites_object(&f.sprites))])
    });

    let reloadable_messages: Vec<Arc<str>> =
        std::iter::once(Arc::clone(&characters_message)).chain(pets_message.clone()).chain(furniture_message.clone()).collect();
    let webview_messages: Vec<Arc<str>> = std::iter::once(characters_message)
        .chain(pets_message)
        .chain(sources.tile_messages.iter().cloned())
        .chain(furniture_message)
        .collect();
    AssetCache {
        // 外部角色數不可能超過 u32（每個都是一個檔案）
        external_character_count: u32::try_from(characters.len()).unwrap_or(u32::MAX),
        webview_messages,
        reloadable_messages,
        default_layout: request.default_layout,
        sources: Arc::clone(&request.sources),
    }
}

#[cfg(test)]
mod tests;
