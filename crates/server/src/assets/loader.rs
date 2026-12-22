//! 從資料夾載入各種素材：`assetLoader.ts`（不含 VS Code 的 `send*ToWebview`）。同步實作，由 [`super::build_asset_cache`]
//! 放進 `spawn_blocking`。每種素材一個函式，回傳 None＝資料夾裡沒有這種素材（或整類讀取失敗，TS 一樣回 null）。
//!
//! 跟 TS 一致的細節：
//! - 檔名比對 `^floor_(\d+)\.png$`（不分大小寫，只認 ASCII）、依數字排序，同號維持目錄順序（JS 的 sort 是穩定的）。
//! - 目錄順序：Node 在 Windows 照檔案系統給的順序（NTFS 已排序），在 macOS／Linux 用 libuv 的 scandir（依位元組排序）；
//!   [`read_dir_sorted`] 照做。寵物資料夾另外用 JS 預設的 `sort()`（UTF-16）。
//! - 路徑：`path.join(資料夾, manifest 寫的 file)` 之後 `path.resolve`，不在資料夾裡的略過（擋 `../`）。
//! - 單一檔案壞掉只記 log、略過那一個；整個資料夾讀不了才整類回 None。log 一個問題一行（啟動時一次，不會重複）。

use std::ffi::OsString;
use std::fs;
use std::path::{Component, Path, PathBuf};

use indexmap::IndexMap;
use serde_json::Value;

use super::js;
use super::manifest::{flatten_furniture_manifest, FurnitureAsset};
use super::png::{self, SpriteSize};
use crate::core::constants::LAYOUT_REVISION_KEY;
use crate::core::messages::{CharacterSpriteSet, PetSpriteFrameSet, SpriteData};

const ASSETS_DIR: &str = "assets";

/// 家具：目錄＋每個素材 id 的圖。`S` 是圖的形式（解碼後的 [`SpriteData`]，或 assets 模組預先序列化的 JSON）。
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedFurniture<S = SpriteData> {
    pub catalog: Vec<FurnitureAsset>,
    /// key 是 `String(asset.id)`（TS 的 Map 之後用 `Object.fromEntries` 轉物件，key 一樣變字串）。
    pub sprites: IndexMap<String, S>,
}

impl<S> Default for LoadedFurniture<S> {
    fn default() -> Self {
        Self { catalog: Vec::new(), sprites: IndexMap::new() }
    }
}

/// 寵物：每隻的格子＋名字（兩個陣列一一對應；名字是 manifest 的 `name` 原值）。
#[derive(Debug, Clone, PartialEq)]
pub struct LoadedPets<F = PetSpriteFrameSet> {
    pub pets: Vec<F>,
    pub pet_names: Vec<Value>,
}

impl<F> Default for LoadedPets<F> {
    fn default() -> Self {
        Self { pets: Vec::new(), pet_names: Vec::new() }
    }
}

// ── 目錄與路徑 ──────────────────────────────────────────────

/// 目錄裡的一項。
#[derive(Debug, Clone)]
struct Entry {
    /// 顯示與比對用（非 UTF-8 的檔名換成替代字元，比對時自然不符合）。
    name: String,
    path: PathBuf,
    /// 項目本身是資料夾（不跟隨捷徑，同 Node 的 `Dirent.isDirectory()`）。
    is_dir: bool,
}

/// 讀目錄。順序照 Node 的 `readdirSync`（見模組說明）。
fn read_dir_sorted(dir: &Path) -> std::io::Result<Vec<Entry>> {
    let entries = fs::read_dir(dir)?
        .map(|entry| {
            let entry = entry?;
            let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
            Ok((entry.file_name(), Entry { name: entry.file_name().to_string_lossy().into_owned(), path: entry.path(), is_dir }))
        })
        .collect::<std::io::Result<Vec<(OsString, Entry)>>>()?;
    Ok(order_like_node(entries))
}

#[cfg(unix)]
fn order_like_node(mut entries: Vec<(OsString, Entry)>) -> Vec<Entry> {
    use std::os::unix::ffi::OsStrExt;
    // libuv 的 scandir 用 strcmp 排序
    entries.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()));
    entries.into_iter().map(|(_, e)| e).collect()
}

#[cfg(not(unix))]
fn order_like_node(entries: Vec<(OsString, Entry)>) -> Vec<Entry> {
    // Windows：libuv 不排序，跟 Rust 的 read_dir 一樣是檔案系統給的順序
    entries.into_iter().map(|(_, e)| e).collect()
}

/// 路徑分隔字元（Node 的 path.join／resolve 在 Windows 兩種都認）。
fn is_separator(c: char) -> bool {
    c == '/' || (cfg!(windows) && c == '\\')
}

/// 整理後的路徑：每段的文字，加上它是不是一般名稱（`..` 只能退掉一般名稱，碰到根目錄或磁碟代號就停，同 path.resolve）。
type Segments = Vec<(String, bool)>;

fn push_segment(mut acc: Segments, part: &str) -> Segments {
    match part {
        "" | "." => {}
        ".." => {
            if acc.last().is_some_and(|(_, is_name)| *is_name) {
                acc.pop();
            }
        }
        name => acc.push((name.to_owned(), true)),
    }
    acc
}

/// 只用字串規則整理路徑（`path.resolve`：相對路徑先接在目前資料夾後面，再處理 `.`、`..`；不碰檔案系統）。
fn resolve_segments(path: &Path) -> Segments {
    // 拿不到目前資料夾時用原路徑（只影響相對路徑；dist 一定是絕對路徑）
    let absolute = std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf());
    absolute.components().fold(Vec::new(), |acc, c| match c {
        Component::Normal(name) => push_segment(acc, &name.to_string_lossy()),
        Component::CurDir => acc,
        Component::ParentDir => push_segment(acc, ".."),
        other => {
            let mut acc = acc;
            acc.push((other.as_os_str().to_string_lossy().into_owned(), false));
            acc
        }
    })
}

/// `path.join(dir, relative)`：字串串接（relative 是絕對路徑也一樣接在後面，跟 Rust 的 `Path::join` 不同）。
fn join_like_node(dir: &Path, relative: &str) -> PathBuf {
    let mut joined = dir.as_os_str().to_owned();
    joined.push(std::path::MAIN_SEPARATOR_STR);
    joined.push(relative);
    PathBuf::from(joined)
}

/// `path.resolve(dir, relative)` 有沒有落在 `dir` 裡面或就是 `dir`（TS：`startsWith(dir + sep) || === dir`）。
fn stays_inside(dir: &Path, relative: &str) -> bool {
    let base = resolve_segments(dir);
    let target = relative.split(is_separator).fold(base.clone(), push_segment);
    target.starts_with(&base)
}

/// `^<prefix>(\d+)\.png$`（不分大小寫，ASCII）→ 數字（parseInt 的結果，可能很大，用 f64 比）。
fn numbered_png_index(name: &str, prefix: &str) -> Option<f64> {
    const EXTENSION: &str = ".png";
    let head = name.get(..prefix.len())?;
    let tail_at = name.len().checked_sub(EXTENSION.len())?;
    let tail = name.get(tail_at..)?;
    if !head.eq_ignore_ascii_case(prefix) || !tail.eq_ignore_ascii_case(EXTENSION) {
        return None;
    }
    let digits = name.get(prefix.len()..tail_at)?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<f64>().ok()
}

/// 資料夾裡符合 `<prefix>N.png` 的檔案，依 N 排序。
fn numbered_pngs(dir: &Path, prefix: &str) -> std::io::Result<Vec<Entry>> {
    let mut numbered: Vec<(f64, Entry)> = read_dir_sorted(dir)?
        .into_iter()
        .filter_map(|e| numbered_png_index(&e.name, prefix).map(|n| (n, e)))
        .collect();
    // 穩定排序；f64 不會是 NaN（只由數字字元組成）
    numbered.sort_by(|a, b| a.0.total_cmp(&b.0));
    Ok(numbered.into_iter().map(|(_, e)| e).collect())
}

fn read_json(path: &Path) -> Result<Value, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    // Node 的 readFileSync('utf-8') 遇到壞的 UTF-8 換成替代字元，不會失敗
    serde_json::from_str(&String::from_utf8_lossy(&bytes)).map_err(|e| e.to_string())
}

// ── 家具 ────────────────────────────────────────────────────

/// `assets/furniture/<資料夾>/manifest.json`＋PNG。每個資料夾一組，manifest 壞掉略過那個資料夾，
/// 圖找不到或在資料夾外略過那張圖（目錄照樣列出它）。
pub fn load_furniture_assets(root: &Path) -> Option<LoadedFurniture> {
    let furniture_dir = root.join(ASSETS_DIR).join("furniture");
    if !furniture_dir.exists() {
        return None;
    }
    let dirs: Vec<Entry> = match read_dir_sorted(&furniture_dir) {
        Ok(entries) => entries.into_iter().filter(|e| e.is_dir).collect(),
        Err(error) => {
            eprintln!("[AssetLoader] Error loading furniture assets: {error}");
            return None;
        }
    };
    if dirs.is_empty() {
        return None;
    }
    let loaded = dirs.iter().filter_map(load_furniture_dir).fold(LoadedFurniture::default(), |mut acc, (catalog, sprites)| {
        acc.catalog.extend(catalog);
        // 同 id 後面的覆蓋前面的（Map.set）
        acc.sprites.extend(sprites);
        acc
    });
    Some(loaded)
}

type FurnitureDir = (Vec<FurnitureAsset>, Vec<(String, SpriteData)>);

fn load_furniture_dir(dir: &Entry) -> Option<FurnitureDir> {
    let manifest_path = dir.path.join("manifest.json");
    if !manifest_path.exists() {
        eprintln!("[AssetLoader] No manifest.json in {}", dir.name);
        return None;
    }
    let assets = read_json(&manifest_path).and_then(|m| flatten_furniture_manifest(&m).map_err(|e| e.to_string()));
    let assets = match assets {
        Ok(assets) => assets,
        Err(error) => {
            eprintln!("[AssetLoader] Error processing {}: {error}", dir.name);
            return None;
        }
    };
    let sprites = assets.iter().filter_map(|asset| load_furniture_sprite(dir, asset)).collect();
    Some((assets, sprites))
}

fn load_furniture_sprite(dir: &Entry, asset: &FurnitureAsset) -> Option<(String, SpriteData)> {
    let id = js::to_js_string(asset.id.as_ref());
    // path.join 遇到非字串會丟 TypeError（TS 在這張圖的 catch 裡略過）
    let Some(file) = asset.file.as_ref().and_then(Value::as_str) else {
        eprintln!("[AssetLoader] Error loading {id}: file is not a string");
        return None;
    };
    if !stays_inside(&dir.path, file) {
        eprintln!("[AssetLoader] Skipping asset with path outside directory: {file}");
        return None;
    }
    let asset_path = join_like_node(&dir.path, file);
    if !asset_path.exists() {
        eprintln!("[AssetLoader] Asset file not found: {file} in {}", dir.name);
        return None;
    }
    let size = SpriteSize {
        width: js::loop_count(js::to_js_number(asset.width.as_ref())),
        height: js::loop_count(js::to_js_number(asset.height.as_ref())),
    };
    let sprite = fs::read(&asset_path)
        .map_err(|e| e.to_string())
        .and_then(|bytes| png::png_to_sprite_data(&bytes, size).map_err(|e| e.to_string()));
    match sprite {
        Ok(sprite) => Some((id, sprite)),
        Err(error) => {
            eprintln!("[AssetLoader] Error loading {id}: {error}");
            None
        }
    }
}

/// 後面的覆蓋前面同 id 的（`mergeLoadedAssets`）：目錄去掉 base 裡跟 extra 同 id 的再接上 extra；
/// 圖照 Map 的規則（同 key 留在原位置、換成新值）。
pub fn merge_furniture<S>(base: LoadedFurniture<S>, extra: LoadedFurniture<S>) -> LoadedFurniture<S> {
    let kept: Vec<FurnitureAsset> =
        base.catalog.into_iter().filter(|item| !extra.catalog.iter().any(|e| e.id == item.id)).collect();
    let catalog = kept.into_iter().chain(extra.catalog).collect();
    let mut sprites = base.sprites;
    sprites.extend(extra.sprites);
    LoadedFurniture { catalog, sprites }
}

// ── 地板、牆、地毯 ──────────────────────────────────────────

/// `assets/floors/floor_N.png`（16×16）。壞掉的那張變全透明。
pub fn load_floor_tiles(root: &Path) -> Option<Vec<SpriteData>> {
    let files = numbered_category(NumberedCategory { root, folder: "floors", prefix: "floor_" })?;
    let sprites = files.iter().map(|e| fs::read(&e.path).map(|bytes| png::decode_floor_png(&bytes))).collect();
    finish_category("floor tiles", sprites)
}

/// `assets/walls/wall_N.png`（64×128，16 張）。任何一張失敗整類不送（TS 的外層 catch）。
pub fn load_wall_tiles(root: &Path) -> Option<Vec<Vec<SpriteData>>> {
    let files = numbered_category(NumberedCategory { root, folder: "walls", prefix: "wall_" })?;
    let sets = files.iter().map(|e| read_and(&e.path, png::parse_wall_png)).collect();
    finish_category("wall tiles", sets)
}

/// `assets/carpets/carpet_N.png`（64×64，16 張）。任何一張失敗整類不送。
pub fn load_carpet_tiles(root: &Path) -> Option<Vec<Vec<SpriteData>>> {
    let files = numbered_category(NumberedCategory { root, folder: "carpets", prefix: "carpet_" })?;
    let sets = files.iter().map(|e| read_and(&e.path, png::parse_carpet_png)).collect();
    finish_category("carpet tiles", sets)
}

#[derive(Debug, Clone, Copy)]
struct NumberedCategory<'a> {
    root: &'a Path,
    folder: &'a str,
    prefix: &'a str,
}

/// 資料夾在而且有符合的檔案才回傳清單。
fn numbered_category(category: NumberedCategory<'_>) -> Option<Vec<Entry>> {
    let dir = category.root.join(ASSETS_DIR).join(category.folder);
    if !dir.exists() {
        return None;
    }
    match numbered_pngs(&dir, category.prefix) {
        Ok(files) if files.is_empty() => None,
        Ok(files) => Some(files),
        Err(error) => {
            eprintln!("[AssetLoader] Error loading {}: {error}", category.folder);
            None
        }
    }
}

fn read_and<T>(path: &Path, decode: fn(&[u8]) -> Result<T, png::ImageError>) -> Result<T, String> {
    let bytes = fs::read(path).map_err(|e| e.to_string())?;
    decode(&bytes).map_err(|e| format!("{}: {e}", path.display()))
}

fn finish_category<T, E: std::fmt::Display>(label: &str, items: Result<Vec<T>, E>) -> Option<Vec<T>> {
    items.map_err(|error| eprintln!("[AssetLoader] Error loading {label}: {error}")).ok()
}

// ── 角色 ────────────────────────────────────────────────────

/// 外部資料夾的 `assets/characters/char_N.png`。壞掉的那張略過。沒有就是空清單。
pub fn load_external_character_sprites(root: &Path) -> Vec<CharacterSpriteSet> {
    let Some(files) = numbered_category(NumberedCategory { root, folder: "characters", prefix: "char_" }) else {
        return Vec::new();
    };
    let char_dir = root.join(ASSETS_DIR).join("characters");
    files
        .iter()
        .filter(|e| {
            let inside = stays_inside(&char_dir, &e.name);
            if !inside {
                eprintln!("[AssetLoader] Skipping character with path outside directory: {}", e.name);
            }
            inside
        })
        .filter_map(|e| match read_and(&e.path, png::decode_character_png) {
            Ok(sprites) => Some(sprites),
            Err(error) => {
                eprintln!("[AssetLoader] Error loading character {}: {error}", e.name);
                None
            }
        })
        .collect()
}

// ── 寵物 ────────────────────────────────────────────────────

/// 內建的 `assets/pets/<id>/{manifest.json,pet.png}`，資料夾名稱排序。
pub fn load_pet_sprites(root: &Path) -> Option<LoadedPets> {
    load_pets(root)
}

/// 外部資料夾的寵物（規則同內建；TS 是兩份一樣的程式，只差 log 文字）。
pub fn load_external_pet_sprites(root: &Path) -> Option<LoadedPets> {
    load_pets(root)
}

fn load_pets(root: &Path) -> Option<LoadedPets> {
    let pet_dir = root.join(ASSETS_DIR).join("pets");
    if !pet_dir.exists() {
        return None;
    }
    let entries = match fs::read_dir(&pet_dir) {
        Ok(entries) => entries,
        Err(error) => {
            eprintln!("[AssetLoader] Error loading pet sprites: {error}");
            return None;
        }
    };
    // statSync 會跟隨捷徑；讀不到的項目默默略過（同 TS）
    let mut dirs: Vec<(String, PathBuf)> = entries
        .filter_map(Result::ok)
        .filter(|e| fs::metadata(e.path()).is_ok_and(|m| m.is_dir()))
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .collect();
    dirs.sort_by(|a, b| js::utf16_cmp(&a.0, &b.0));
    let loaded = dirs.iter().filter_map(|(name, path)| load_pet(name, path)).fold(LoadedPets::default(), |mut acc, (pet, name)| {
        acc.pets.push(pet);
        acc.pet_names.push(name);
        acc
    });
    (!loaded.pets.is_empty()).then_some(loaded)
}

fn load_pet(name: &str, dir: &Path) -> Option<(PetSpriteFrameSet, Value)> {
    let manifest_path = dir.join("manifest.json");
    let png_path = dir.join("pet.png");
    if !manifest_path.exists() || !png_path.exists() {
        eprintln!("[AssetLoader] Skipping pet {name}: missing manifest.json or pet.png");
        return None;
    }
    let manifest = match read_json(&manifest_path) {
        Ok(Value::Null) => Err("manifest is null".to_owned()),
        other => other,
    };
    let manifest = match manifest {
        Ok(m) => m,
        Err(error) => {
            eprintln!("[AssetLoader] Error loading pet {name}: {error}");
            return None;
        }
    };
    let field = |key: &str| manifest.as_object().and_then(|m| m.get(key));
    if !js::truthy(field("id")) || !js::truthy(field("name")) {
        eprintln!("[AssetLoader] Skipping pet {name}: manifest missing id or name");
        return None;
    }
    let pet_name = field("name").cloned().map(js::with_js_key_order).unwrap_or(Value::Null);
    let size = match fs::metadata(&png_path) {
        Ok(meta) => meta.len(),
        Err(error) => {
            eprintln!("[AssetLoader] Error loading pet {name}: {error}");
            return None;
        }
    };
    if size > png::MAX_PET_PNG_SIZE {
        eprintln!("[AssetLoader] Skipping oversized pet {name}: {size} bytes (max {})", png::MAX_PET_PNG_SIZE);
        return None;
    }
    match fs::read(&png_path) {
        Ok(bytes) => Some((png::decode_pet_png(&bytes), pet_name)),
        Err(error) => {
            eprintln!("[AssetLoader] Error loading pet {name}: {error}");
            None
        }
    }
}

/// 外部的寵物接在內建的後面（前端用陣列索引當寵物種類）。
pub fn merge_pets<F>(base: LoadedPets<F>, extra: LoadedPets<F>) -> LoadedPets<F> {
    LoadedPets {
        pets: base.pets.into_iter().chain(extra.pets).collect(),
        pet_names: base.pet_names.into_iter().chain(extra.pet_names).collect(),
    }
}

// ── 預設版面 ────────────────────────────────────────────────

/// `^default-layout-(\d+)\.json$`（分大小寫）→ 數字。
fn default_layout_revision(name: &str) -> Option<f64> {
    let digits = name.strip_prefix("default-layout-")?.strip_suffix(".json")?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse::<f64>().ok()
}

/// `assets/default-layout-N.json` 取 N 最大的（同號取先列出的），沒有就 `default-layout.json`。
/// 檔案沒寫 `layoutRevision`（或是假值）時補上 N。
pub fn load_default_layout(root: &Path) -> Option<Value> {
    let assets_dir = root.join(ASSETS_DIR);
    let best = if assets_dir.exists() {
        match read_dir_sorted(&assets_dir) {
            Ok(entries) => entries
                .into_iter()
                .filter_map(|e| default_layout_revision(&e.name).map(|n| (n, e.path)))
                // 只有嚴格大於才換（同號取第一個），起點 0 所以 default-layout-0.json 不算
                .fold(None::<(f64, PathBuf)>, |best, (n, path)| match best {
                    Some((b, _)) if n <= b => best,
                    _ if n > 0.0 => Some((n, path)),
                    _ => best,
                }),
            Err(error) => {
                eprintln!("[AssetLoader] Error loading default layout: {error}");
                return None;
            }
        }
    } else {
        None
    };
    let fallback = assets_dir.join("default-layout.json");
    let (revision, path) = match best {
        Some(found) => found,
        None if fallback.exists() => (0.0, fallback),
        None => return None,
    };
    let layout = match read_json(&path) {
        Ok(layout) => js::with_js_key_order(layout),
        Err(error) => {
            eprintln!("[AssetLoader] Error loading default layout: {error}");
            return None;
        }
    };
    with_revision(layout, revision)
        .map_err(|error| eprintln!("[AssetLoader] Error loading default layout: {error}"))
        .ok()
}

/// 補 `layoutRevision`（只在 revision > 0 而且原本是假值時）。照 JS 對非物件的行為：
/// null 讀屬性丟錯；陣列可以設屬性但 JSON.stringify 看不到；其他原始值在 strict mode 設屬性丟錯。
fn with_revision(layout: Value, revision: f64) -> Result<Value, &'static str> {
    if layout.is_null() {
        return Err("layout is null");
    }
    if revision <= 0.0 {
        return Ok(layout);
    }
    match layout {
        Value::Object(mut map) => {
            if !js::truthy(map.get(LAYOUT_REVISION_KEY)) {
                // parseInt 的結果是整數；超出 i64 的極端值保留 f64
                let number = if revision < i64::MAX as f64 {
                    serde_json::Number::from(revision as i64)
                } else {
                    serde_json::Number::from_f64(revision).unwrap_or_else(|| serde_json::Number::from(0))
                };
                // 已經有這個 key（值是假值）時 IndexMap 保留原位置，跟 JS 的屬性賦值一樣
                map.insert(LAYOUT_REVISION_KEY.to_owned(), Value::Number(number));
            }
            Ok(Value::Object(map))
        }
        Value::Array(items) => Ok(Value::Array(items)),
        _ => Err("cannot create property on a primitive"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn numbered_png_names_match_like_the_ts_regex() {
        assert_eq!(numbered_png_index("floor_3.png", "floor_"), Some(3.0));
        assert_eq!(numbered_png_index("FLOOR_10.PNG", "floor_"), Some(10.0));
        assert_eq!(numbered_png_index("floor_007.png", "floor_"), Some(7.0));
        assert_eq!(numbered_png_index("floor_.png", "floor_"), None);
        assert_eq!(numbered_png_index("floor_x.png", "floor_"), None);
        assert_eq!(numbered_png_index("floor_1.png.bak", "floor_"), None);
        // \d 只認 ASCII 數字（JS 沒有 u 旗標）
        assert_eq!(numbered_png_index("floor_١.png", "floor_"), None);
        assert_eq!(default_layout_revision("default-layout-12.json"), Some(12.0));
        assert_eq!(default_layout_revision("Default-layout-1.json"), None);
    }

    #[test]
    fn inside_check_follows_path_resolve() {
        let dir = Path::new("/a/furniture/BIN");
        assert!(stays_inside(dir, "BIN.png"));
        assert!(stays_inside(dir, "sub/../BIN.png"));
        assert!(stays_inside(dir, "../BIN/BIN.png"));
        assert!(stays_inside(dir, "."));
        assert!(!stays_inside(dir, "../PC/PC.png"));
        assert!(!stays_inside(dir, "../../../../../../etc/passwd"));
    }

    #[test]
    fn merge_replaces_same_ids_and_keeps_sprite_positions() {
        let item = |id: &str, name: &str| FurnitureAsset { id: Some(json!(id)), name: Some(json!(name)), ..Default::default() };
        let base = LoadedFurniture {
            catalog: vec![item("A", "a"), item("B", "b")],
            sprites: [("A".to_owned(), 1), ("B".to_owned(), 2)].into_iter().collect(),
        };
        let extra = LoadedFurniture { catalog: vec![item("A", "a2")], sprites: [("A".to_owned(), 9)].into_iter().collect() };
        let merged = merge_furniture(base, extra);
        assert_eq!(merged.catalog, vec![item("B", "b"), item("A", "a2")]);
        assert_eq!(merged.sprites.into_iter().collect::<Vec<_>>(), vec![("A".to_owned(), 9), ("B".to_owned(), 2)]);
    }

    #[test]
    fn revision_is_added_only_when_missing_or_falsy() {
        assert_eq!(with_revision(json!({"cols": 1}), 3.0), Ok(json!({"cols": 1, "layoutRevision": 3})));
        assert_eq!(with_revision(json!({"layoutRevision": 0, "cols": 1}), 3.0), Ok(json!({"layoutRevision": 3, "cols": 1})));
        assert_eq!(with_revision(json!({"layoutRevision": 1}), 3.0), Ok(json!({"layoutRevision": 1})));
        assert_eq!(with_revision(json!({"cols": 1}), 0.0), Ok(json!({"cols": 1})));
        assert_eq!(with_revision(json!([1]), 2.0), Ok(json!([1])));
        assert!(with_revision(json!(null), 2.0).is_err());
        assert!(with_revision(json!(5), 2.0).is_err());
        assert_eq!(with_revision(json!(5), 0.0), Ok(json!(5)));
    }
}
