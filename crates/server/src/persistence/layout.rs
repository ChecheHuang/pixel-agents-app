//! 辦公室版面：`layoutPersistence.ts`。`~/.pixel-agents/layout.json`；版本（`layoutRevision`）比內建預設舊就重設。

use serde_json::Value;

use crate::core::paths::AppPaths;
use crate::core::world::RuntimeHandle;

use super::json_file::JsonFileWatcher;

#[derive(Debug, Clone, PartialEq)]
pub struct LayoutLoad {
    pub layout: Value,
    pub was_reset: bool,
}

pub fn read_layout_from_file(paths: &AppPaths) -> Option<Value> {
    let _ = paths;
    todo!("persistence 區塊")
}

pub fn write_layout_to_file(paths: &AppPaths, layout: &Value) -> std::io::Result<()> {
    let _ = (paths, layout);
    todo!("persistence 區塊")
}

/// 讀檔；沒有檔或比預設舊就寫入預設（assets 區塊的 `AssetCache::default_layout`）。
pub fn load_layout(paths: &AppPaths, default_layout: Option<&Value>) -> Option<LayoutLoad> {
    let _ = (paths, default_layout);
    todo!("persistence 區塊")
}

/// 別的程序改了版面：廣播 `layoutLoaded`（在 World 上）。
pub fn watch_layout_file(paths: &AppPaths, runtime: RuntimeHandle) -> notify::Result<JsonFileWatcher> {
    let _ = (paths, runtime);
    todo!("persistence 區塊")
}
