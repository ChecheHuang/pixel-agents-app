//! 「檔案」分頁的資料夾監看：外部（終端機、agent、解壓縮）新增、刪除、改名檔案或資料夾時通知前端重讀。
//! 跟 git/watch.rs 分開：那個綁在 git 專案上，不是 git 專案的資料夾完全沒有監看。
//! 只監看「根目錄與使用者展開的資料夾」，而且不遞迴：node_modules 這種大資料夾沒展開就不花資源。
//! 一次只監看一個專案資料夾（只有主視窗有檔案分頁）；換資料夾就整個重建。

use notify::{recommended_watcher, Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{mpsc, Mutex};
use std::time::Duration;

/// 事件停下來多久才算一批（解壓縮、agent 連續寫很多檔案時合成一次通知）
const QUIET_PERIOD: Duration = Duration::from_millis(300);

pub struct Watch {
    /// 專案資料夾（前端用它判斷事件是不是自己這個）
    pub dir: String,
    /// 要監看的資料夾（實際路徑，已確認在專案資料夾內）
    pub folders: HashSet<PathBuf>,
    /// 變動安靜下來之後呼叫一次（在另一條執行緒）。同一個專案資料夾重複呼叫時沿用第一次的
    pub on_change: Box<dyn Fn() + Send + 'static>,
}

struct Active {
    dir: String,
    /// 確實監看成功的資料夾
    folders: HashSet<PathBuf>,
    /// 放掉（drop）就停止監看，通知用的執行緒也跟著結束
    watcher: RecommendedWatcher,
}

static ACTIVE: Mutex<Option<Active>> = Mutex::new(None);

fn new_watcher(on_change: Box<dyn Fn() + Send + 'static>) -> Result<RecommendedWatcher, String> {
    let (sender, receiver) = mpsc::channel::<()>();
    let watcher = recommended_watcher(move |event: notify::Result<Event>| {
        let Ok(event) = event else { return };
        // 只是被讀取、開啟不算變動
        if !matches!(event.kind, EventKind::Access(_)) {
            // 接收端已結束（監看被放掉）時送不出去也沒關係
            let _ = sender.send(());
        }
    })
    .map_err(|e| format!("無法建立檔案監看：{e}"))?;
    // 等事件安靜下來再通知：收到第一個事件後持續吃掉後續事件，直到 QUIET_PERIOD 內沒有新的為止
    std::thread::spawn(move || {
        while receiver.recv().is_ok() {
            while receiver.recv_timeout(QUIET_PERIOD).is_ok() {}
            on_change();
        }
    });
    Ok(watcher)
}

/// 讓監看的資料夾變成 watch.folders：只增減差異（每次展開資料夾不必整個重設）
pub fn sync(Watch { dir, folders, on_change }: Watch) -> Result<(), String> {
    let mut active = ACTIVE.lock().map_err(|e| e.to_string())?;
    let mut current = match active.take() {
        Some(current) if current.dir == dir => current,
        _ => Active { dir, folders: HashSet::new(), watcher: new_watcher(on_change)? },
    };
    for removed in current.folders.difference(&folders) {
        // 資料夾已經不在了，取消監看會失敗，沒關係
        let _ = current.watcher.unwatch(removed);
    }
    // 剛被刪掉的資料夾監看不了：略過，它的上一層會通知，前端重讀後就不再要求監看它；沒記進 folders，下次還會再試
    let watched: HashSet<PathBuf> = folders.into_iter().filter(|folder| current.folders.contains(folder) || current.watcher.watch(folder, RecursiveMode::NonRecursive).is_ok()).collect();
    current.folders = watched;
    *active = Some(current);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    fn wait_until(condition: impl Fn() -> bool) -> bool {
        (0..60).any(|_| {
            std::thread::sleep(Duration::from_millis(100));
            condition()
        })
    }

    #[test]
    fn notifies_for_watched_folders_only_and_follows_the_folder_list() {
        let root = std::env::temp_dir().join(format!("pa-files-watch-test-{}", std::process::id()));
        let sub = root.join("sub");
        std::fs::create_dir_all(sub.join("deep")).unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&count);
        let only_root: HashSet<PathBuf> = [root.clone()].into();
        sync(Watch {
            dir: "test".into(),
            folders: only_root.clone(),
            on_change: Box::new(move || {
                counter.fetch_add(1, Ordering::SeqCst);
            }),
        })
        .unwrap();
        std::thread::sleep(Duration::from_millis(500));

        // 不是 git 專案也一樣：根目錄多一個資料夾要通知
        std::fs::create_dir(root.join("new-folder")).unwrap();
        assert!(wait_until(|| count.load(Ordering::SeqCst) >= 1), "新增資料夾要通知");
        std::thread::sleep(Duration::from_millis(1000));
        let before = count.load(Ordering::SeqCst);

        // 沒展開（沒監看）的資料夾裡面的變動不通知
        std::fs::write(sub.join("deep").join("a.txt"), "x").unwrap();
        std::thread::sleep(Duration::from_millis(1200));
        assert_eq!(count.load(Ordering::SeqCst), before, "沒監看的資料夾不該通知");

        // 展開 sub 之後：裡面的變動要通知
        sync(Watch { dir: "test".into(), folders: [root.clone(), sub.clone()].into(), on_change: Box::new(|| {}) }).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        std::fs::write(sub.join("b.txt"), "x").unwrap();
        assert!(wait_until(|| count.load(Ordering::SeqCst) > before), "展開的資料夾裡的變動要通知");

        // 不存在的資料夾不會讓整個同步失敗
        sync(Watch { dir: "test".into(), folders: [root.clone(), root.join("missing")].into(), on_change: Box::new(|| {}) }).unwrap();
        let _ = ACTIVE.lock().map(|mut active| active.take());
        let _ = std::fs::remove_dir_all(&root);
    }
}
