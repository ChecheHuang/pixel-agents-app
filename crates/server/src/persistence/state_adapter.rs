//! `core::adapter::StateAdapter` 的檔案實作：`fileStateAdapter.ts`。
//! agent 清單、座位、卡片順序寫 `~/.pixel-agents/standalone-state.json`（`AppPaths::state_file`），
//! 使用者設定寫 config.json 的 `standalone` 命名空間（key 與預設值照 `configPersistence.ts` 的 ADAPTER_SETTING_KEYS）。
//! 只在 World 執行緒上呼叫（store.persist 每次 agent 變動都會寫）；寫入失敗要記 log，不能讓 agent 狀態更新失敗。

use std::sync::Arc;

use crate::core::paths::AppPaths;

pub struct FileStateAdapter {
    _private: (),
}

impl FileStateAdapter {
    pub fn new(paths: Arc<AppPaths>) -> Self {
        let _ = paths;
        todo!("persistence 區塊")
    }
}

// worker：`impl crate::core::adapter::StateAdapter for FileStateAdapter { ... }`
