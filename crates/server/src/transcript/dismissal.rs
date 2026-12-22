//! 不要再認領的對話紀錄：`dismissalTracker.ts`。所有路徑都經過 `core::path_key`（Windows 的兩種拼法）。
//! 純資料結構；需要現在時間的方法收 `now` 參數（不要自己讀時鐘）。照 TS 搬並把 `__tests__/dismissalTracker.test.ts` 一起搬。

use std::collections::HashMap;
use std::path::Path;

use crate::core::constants::DISMISSED_COOLDOWN_MS;
use crate::core::path_key::to_path_key;

/// 四種狀態：使用者按 X 的暫時 dismiss（`DISMISSED_COOLDOWN_MS` 後失效）、/clear 造成的永久 dismiss、
/// 啟動時記下的修改時間（之後變了＝被 --resume）、等第二次掃描才認領的 /clear 新檔。
#[derive(Debug, Default)]
pub struct DismissalTracker {
    /// 使用者關掉的檔案 → 關掉的時間（ms）。
    dismissed: HashMap<String, u64>,
    /// /clear 換檔後的舊檔：這次執行期間永遠不再認領。
    permanent: std::collections::HashSet<String>,
    /// 啟動時記下的修改時間（ms）。
    seeded: HashMap<String, u64>,
    /// 等第二次掃描的 /clear 新檔 → 第一次看到的時間。
    pending: HashMap<String, u64>,
}

#[derive(Debug, Clone, Copy)]
pub struct At<'a> {
    pub path: &'a Path,
    pub now: u64,
}

fn key_of(path: &Path) -> String {
    to_path_key(&path.to_string_lossy())
}

impl DismissalTracker {
    pub fn dismiss(&mut self, at: At<'_>) {
        self.dismissed.insert(key_of(at.path), at.now);
    }

    pub fn clear_dismissal(&mut self, path: &Path) {
        self.dismissed.remove(&key_of(path));
    }

    /// 還在冷卻期內才算；過期的順便清掉。
    pub fn is_dismissed(&mut self, at: At<'_>) -> bool {
        let key = key_of(at.path);
        let Some(&dismissed_at) = self.dismissed.get(&key) else { return false };
        if at.now.saturating_sub(dismissed_at) < DISMISSED_COOLDOWN_MS {
            return true;
        }
        self.dismissed.remove(&key);
        false
    }

    pub fn permanently_dismiss(&mut self, path: &Path) {
        self.permanent.insert(key_of(path));
    }

    pub fn is_permanently_dismissed(&self, path: &Path) -> bool {
        self.permanent.contains(&key_of(path))
    }

    /// `now` 在這裡是檔案的修改時間（ms），不是時鐘。
    pub fn seed_mtime(&mut self, at: At<'_>) {
        self.seeded.insert(key_of(at.path), at.now);
    }

    pub fn seeded_mtime(&self, path: &Path) -> Option<u64> {
        self.seeded.get(&key_of(path)).copied()
    }

    pub fn clear_seeded_mtime(&mut self, path: &Path) {
        self.seeded.remove(&key_of(path));
    }

    pub fn register_pending_clear(&mut self, at: At<'_>) {
        self.pending.insert(key_of(at.path), at.now);
    }

    pub fn has_pending_clear(&self, path: &Path) -> bool {
        self.pending.contains_key(&key_of(path))
    }

    pub fn clear_pending_clear(&mut self, path: &Path) {
        self.pending.remove(&key_of(path));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T0: u64 = 1_700_000_000_000;

    fn at(path: &str, now: u64) -> At<'_> {
        At { path: Path::new(path), now }
    }

    #[test]
    fn dismissal_blocks_during_the_cooldown_then_expires() {
        let mut tracker = DismissalTracker::default();
        tracker.dismiss(at("/p/a.jsonl", T0));
        assert!(tracker.is_dismissed(at("/p/a.jsonl", T0 + DISMISSED_COOLDOWN_MS - 1)));
        assert!(!tracker.is_dismissed(at("/p/a.jsonl", T0 + DISMISSED_COOLDOWN_MS)));
        // 過期就清掉：時間倒回去也不會再算
        assert!(!tracker.is_dismissed(at("/p/a.jsonl", T0)));
    }

    #[test]
    fn clearing_a_dismissal_makes_it_adoptable_again() {
        let mut tracker = DismissalTracker::default();
        tracker.dismiss(at("/p/a.jsonl", T0));
        tracker.clear_dismissal(Path::new("/p/a.jsonl"));
        assert!(!tracker.is_dismissed(at("/p/a.jsonl", T0)));
    }

    #[test]
    fn permanent_dismissal_does_not_touch_siblings() {
        let mut tracker = DismissalTracker::default();
        tracker.permanently_dismiss(Path::new("/p/old.jsonl"));
        assert!(tracker.is_permanently_dismissed(Path::new("/p/old.jsonl")));
        assert!(!tracker.is_permanently_dismissed(Path::new("/p/new.jsonl")));
    }

    #[test]
    fn seeded_mtimes_round_trip() {
        let mut tracker = DismissalTracker::default();
        tracker.seed_mtime(at("/p/a.jsonl", 42));
        assert_eq!(tracker.seeded_mtime(Path::new("/p/a.jsonl")), Some(42));
        tracker.clear_seeded_mtime(Path::new("/p/a.jsonl"));
        assert_eq!(tracker.seeded_mtime(Path::new("/p/a.jsonl")), None);
    }

    #[test]
    fn pending_clear_round_trips() {
        let mut tracker = DismissalTracker::default();
        assert!(!tracker.has_pending_clear(Path::new("/p/c.jsonl")));
        tracker.register_pending_clear(at("/p/c.jsonl", T0));
        assert!(tracker.has_pending_clear(Path::new("/p/c.jsonl")));
        tracker.clear_pending_clear(Path::new("/p/c.jsonl"));
        assert!(!tracker.has_pending_clear(Path::new("/p/c.jsonl")));
    }

    #[cfg(windows)]
    #[test]
    fn honors_a_dismissal_recorded_under_a_different_spelling() {
        let mut tracker = DismissalTracker::default();
        tracker.dismiss(at(r"C:\Users\me\.claude\projects\C--x\a.jsonl", T0));
        assert!(tracker.is_dismissed(at("c:/users/ME/.claude/projects/c--x/a.jsonl", T0 + 1)));
    }

    // 冷卻期必須比「活躍」門檻長，否則冷卻一結束檔案還算活躍，會被重新認領（編譯時檢查）
    const _: () = assert!(DISMISSED_COOLDOWN_MS > crate::core::constants::EXTERNAL_ACTIVE_THRESHOLD_MS);
}
