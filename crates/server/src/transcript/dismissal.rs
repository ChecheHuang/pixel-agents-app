//! 不要再認領的對話紀錄：`dismissalTracker.ts`。所有路徑都經過 `core::path_key`（Windows 的兩種拼法）。
//! 純資料結構；需要現在時間的方法收 `now` 參數（不要自己讀時鐘）。照 TS 搬並把 `__tests__/dismissalTracker.test.ts` 一起搬。

use std::path::Path;

/// 四種狀態：使用者按 X 的暫時 dismiss（`DISMISSED_COOLDOWN_MS` 後失效）、/clear 造成的永久 dismiss、
/// 啟動時記下的修改時間（之後變了＝被 --resume）、等第二次掃描才認領的 /clear 新檔。
#[derive(Debug, Default)]
pub struct DismissalTracker {
    // worker：四個以 path key 為 key 的表
    _private: (),
}

#[derive(Debug, Clone, Copy)]
pub struct At<'a> {
    pub path: &'a Path,
    pub now: u64,
}

impl DismissalTracker {
    pub fn dismiss(&mut self, at: At<'_>) {
        let _ = at;
        todo!("transcript 區塊")
    }

    pub fn clear_dismissal(&mut self, path: &Path) {
        let _ = path;
        todo!("transcript 區塊")
    }

    /// 還在冷卻期內才算；過期的順便清掉。
    pub fn is_dismissed(&mut self, at: At<'_>) -> bool {
        let _ = at;
        todo!("transcript 區塊")
    }

    pub fn permanently_dismiss(&mut self, path: &Path) {
        let _ = path;
        todo!("transcript 區塊")
    }

    pub fn is_permanently_dismissed(&self, path: &Path) -> bool {
        let _ = path;
        todo!("transcript 區塊")
    }

    pub fn seed_mtime(&mut self, at: At<'_>) {
        let _ = at;
        todo!("transcript 區塊")
    }

    pub fn seeded_mtime(&self, path: &Path) -> Option<u64> {
        let _ = path;
        todo!("transcript 區塊")
    }

    pub fn clear_seeded_mtime(&mut self, path: &Path) {
        let _ = path;
        todo!("transcript 區塊")
    }

    pub fn register_pending_clear(&mut self, at: At<'_>) {
        let _ = at;
        todo!("transcript 區塊")
    }

    pub fn has_pending_clear(&self, path: &Path) -> bool {
        let _ = path;
        todo!("transcript 區塊")
    }

    pub fn clear_pending_clear(&mut self, path: &Path) {
        let _ = path;
        todo!("transcript 區塊")
    }
}
