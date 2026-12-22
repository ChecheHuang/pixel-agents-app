//! `~/.pixel-agents/*.json` 的原子寫入與「別人改了」的監看：`jsonFileWatcher.ts`。
//!
//! **不照搬 TS 的輪詢**：TS 是 `fs.watch`＋每 `JSON_FILE_POLL_INTERVAL_MS`（2 秒）`statSync` 一次，因為 Node 的
//! fs.watch 在 Windows／macOS 不可靠、檔案不存在時掛不上。Rust 版用 notify 監看**所在資料夾**（非遞迴），
//! 只處理檔名相符的事件；這樣檔案還不存在、或被 rename 取代（我們自己與另一個 server 都是寫暫存檔再 rename）
//! 也收得到，閒置時零成本。
//!
//! 「是我們自己寫的」：[`write_json_atomic`] 寫完後通知同一路徑的所有監看器記下新的修改時間，之後修改時間
//! 沒有更新的事件就忽略（TS 的 ownWriteMarks）。這張表是程序層級的共用狀態，用 `Mutex` 包住。
//! 一次寫入 notify 會送好幾個事件：比對修改時間後只回報一次；JSON 讀不懂（寫到一半的手動編輯）記 log 並跳過。

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::core::world::{RuntimeHandle, World};

/// 寫暫存檔（`<檔名>.tmp`）再 rename，必要時建立資料夾；2 格縮排（跟 Node 的 `JSON.stringify(v, null, 2)` 相同）。
/// 失敗時不標記「自己寫的」（不然會吞掉下一次真正的外部修改）。
pub fn write_json_atomic(path: &Path, value: &Value) -> std::io::Result<()> {
    let _ = (path, value);
    todo!("persistence 區塊")
}

/// 外部修改時在 World 執行緒上執行（拿到解析好的 JSON；驗證是呼叫端的事）。
pub type OnExternalChange = Box<dyn Fn(&mut World, Value) + Send + Sync>;

pub struct WatchJsonFile {
    pub path: PathBuf,
    /// 只用於 log（`layout`、`character profiles`……）。
    pub label: &'static str,
    pub runtime: RuntimeHandle,
    pub on_change: OnExternalChange,
}

/// drop 就停止監看。
pub struct JsonFileWatcher {
    _private: (),
}

pub fn watch_json_file(request: WatchJsonFile) -> notify::Result<JsonFileWatcher> {
    let _ = request;
    todo!("persistence 區塊")
}
