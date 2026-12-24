//! 監看 repo 的檔案變動：工作區有檔案被改、或 .git 裡的 HEAD／index／refs 變了，就通知前端重讀。
//! 比每隔幾秒輪詢便宜得多（閒置時幾乎不花資源）。略過 .git/objects、node_modules、target 這類會大量寫入又跟 Git 面板無關的地方。
//! 有些檔案系統事件可能漏掉，所以前端仍保留一個很慢的輪詢當保底。

use notify::{recommended_watcher, Event, RecommendedWatcher, RecursiveMode, Watcher};
use std::path::{Component, Path, PathBuf};
use std::sync::{mpsc, Mutex};
use std::time::Duration;

/// 事件停下來多久才算一批（agent 連續寫很多檔案時合成一次通知）
const QUIET_PERIOD: Duration = Duration::from_millis(300);
/// 同時最多監看幾個 repo；超過就放掉最早開始的。Git 面板會同時列出一個資料夾底下的好幾個 repo，再加上其他 agent 的
const MAX_WATCHED: usize = 12;

/// 工作區裡不必理會的資料夾：依賴與建置產物，改動又多又跟 Git 面板無關（它們通常也在 .gitignore 裡）
const IGNORED_DIRECTORIES: [&str; 8] = ["node_modules", "target", ".venv", "venv", "__pycache__", ".next", ".nuxt", ".gradle"];
/// .git 裡值得理會的項目：HEAD、index、refs（分支與標籤）、stash、合併／rebase 進行中的標記
const RELEVANT_GIT_ENTRIES: [&str; 9] = [
    "HEAD",
    "index",
    "packed-refs",
    "refs",
    "MERGE_HEAD",
    "CHERRY_PICK_HEAD",
    "REBASE_HEAD",
    "rebase-merge",
    "rebase-apply",
];

/// 這個相對於 repo 根目錄的路徑變動，需不需要通知前端
pub fn is_relevant(relative: &Path) -> bool {
    let mut parts = relative.components().filter_map(|part| match part {
        Component::Normal(name) => name.to_str(),
        _ => None,
    });
    let Some(first) = parts.next() else { return false };
    if first == ".git" {
        // index.lock 這類暫時的鎖檔不算（index 本身換好時才算）
        return parts.next().is_some_and(|entry| RELEVANT_GIT_ENTRIES.contains(&entry));
    }
    !std::iter::once(first).chain(parts).any(|name| IGNORED_DIRECTORIES.contains(&name))
}

/// repo 的忽略規則：根目錄的 .gitignore 加 .git/info/exclude（子資料夾自己的 .gitignore 不算，那些變動照舊通知）
fn gitignore_of(root: &Path) -> ignore::gitignore::Gitignore {
    let mut builder = ignore::gitignore::GitignoreBuilder::new(root);
    // 檔案不存在或有寫錯的規則就略過那一份，最差只是多通知幾次
    let _ = builder.add(root.join(".gitignore"));
    let _ = builder.add(root.join(".git").join("info").join("exclude"));
    builder.build().unwrap_or_else(|_| ignore::gitignore::Gitignore::empty())
}

/// 改的是忽略規則本身：要重讀規則，而且一定要通知（檔案面板的灰色標記會變）
fn is_ignore_rules(relative: &Path) -> bool {
    relative == Path::new(".gitignore") || relative == Path::new(".git/info/exclude")
}

/// 被 .gitignore 忽略的工作區檔案（例如 dist、build、log）：改了也不影響 Git 面板，不必通知。.git 裡的項目不經過這裡
fn is_ignored(Ignored { rules, root, relative }: Ignored) -> bool {
    !relative.starts_with(".git") && rules.matched_path_or_any_parents(relative, root.join(relative).is_dir()).is_ignore()
}

struct Ignored<'a> {
    rules: &'a ignore::gitignore::Gitignore,
    root: &'a Path,
    relative: &'a Path,
}

/// 正在監看的 repo。watcher 放掉（drop）就停止監看
struct Watched {
    root: PathBuf,
    _watcher: RecommendedWatcher,
}

static WATCHED: Mutex<Vec<Watched>> = Mutex::new(Vec::new());

/// 開始監看 root；on_change 會在變動安靜下來之後呼叫一次（在另一條執行緒）。已經在監看就什麼都不做
/// 回傳因為超過上限而被擠掉的舊 repo（呼叫端要通知前端它不再被監看了）
pub fn start(root: &Path, on_change: impl Fn() + Send + 'static) -> Result<Option<PathBuf>, String> {
    let mut watched = WATCHED.lock().map_err(|e| e.to_string())?;
    if watched.iter().any(|entry| entry.root == root) {
        return Ok(None);
    }
    let (sender, receiver) = mpsc::channel::<()>();
    let base = root.to_path_buf();
    let rules = Mutex::new(gitignore_of(root));
    let mut watcher = recommended_watcher(move |event: notify::Result<Event>| {
        let Ok(event) = event else { return };
        let changed: Vec<&Path> = event.paths.iter().filter_map(|path| path.strip_prefix(&base).ok()).filter(|relative| is_relevant(relative)).collect();
        if changed.is_empty() {
            return;
        }
        let is_rules_change = changed.iter().any(|relative| is_ignore_rules(relative));
        if is_rules_change {
            if let Ok(mut current) = rules.lock() {
                *current = gitignore_of(&base);
            }
        }
        // 讀不到規則（鎖壞了）就當作沒忽略，照舊通知
        let is_wanted = is_rules_change
            || rules.lock().map_or(true, |current| changed.iter().any(|relative| !is_ignored(Ignored { rules: &current, root: &base, relative })));
        if is_wanted {
            // 接收端已結束（監看被放掉）時送不出去也沒關係
            let _ = sender.send(());
        }
    })
    .map_err(|e| format!("無法建立檔案監看：{e}"))?;
    watcher.watch(root, RecursiveMode::Recursive).map_err(|e| format!("無法監看 {}：{e}", root.display()))?;
    // 等事件安靜下來再通知：收到第一個事件後持續吃掉後續事件，直到 QUIET_PERIOD 內沒有新的為止
    std::thread::spawn(move || {
        while receiver.recv().is_ok() {
            while receiver.recv_timeout(QUIET_PERIOD).is_ok() {}
            on_change();
        }
    });
    watched.push(Watched { root: root.to_path_buf(), _watcher: watcher });
    Ok((watched.len() > MAX_WATCHED).then(|| watched.remove(0).root))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    #[test]
    fn working_tree_files_are_relevant_but_dependency_folders_are_not() {
        assert!(is_relevant(Path::new("src/main.rs")));
        assert!(is_relevant(Path::new("說明.md")));
        assert!(!is_relevant(Path::new("node_modules/react/index.js")));
        assert!(!is_relevant(Path::new("web/node_modules/x/y.js")));
        assert!(!is_relevant(Path::new("target/debug/app.exe")));
        assert!(!is_relevant(Path::new("")));
    }

    #[test]
    fn only_head_index_and_refs_matter_inside_dot_git() {
        assert!(is_relevant(Path::new(".git/HEAD")));
        assert!(is_relevant(Path::new(".git/index")));
        assert!(is_relevant(Path::new(".git/refs/heads/main")));
        assert!(is_relevant(Path::new(".git/refs/stash")));
        assert!(!is_relevant(Path::new(".git/objects/ab/cdef")));
        assert!(!is_relevant(Path::new(".git/index.lock")));
        assert!(!is_relevant(Path::new(".git/logs/HEAD")));
        assert!(!is_relevant(Path::new(".git")));
    }

    fn wait_until(condition: impl Fn() -> bool) -> bool {
        (0..60).any(|_| {
            std::thread::sleep(Duration::from_millis(100));
            condition()
        })
    }

    #[test]
    fn real_file_changes_notify_once_and_ignored_ones_do_not() {
        let root = std::env::temp_dir().join(format!("pa-watch-test-{}", std::process::id()));
        std::fs::create_dir_all(root.join("node_modules")).unwrap();
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir_all(root.join("dist")).unwrap();
        std::fs::write(root.join(".gitignore"), "dist/\n*.log\n").unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&count);
        start(&root, move || {
            counter.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
        // 先讓監看就緒
        std::thread::sleep(Duration::from_millis(500));

        // 忽略的資料夾裡寫檔案：不通知
        std::fs::write(root.join("node_modules/x.js"), "x").unwrap();
        std::thread::sleep(Duration::from_millis(1200));
        assert_eq!(count.load(Ordering::SeqCst), 0, "node_modules 的變動不該通知");

        // .gitignore 忽略的檔案：不通知
        std::fs::write(root.join("dist/bundle.js"), "x").unwrap();
        std::fs::write(root.join("server.log"), "x").unwrap();
        std::thread::sleep(Duration::from_millis(1200));
        assert_eq!(count.load(Ordering::SeqCst), 0, ".gitignore 忽略的檔案不該通知");

        // 連續改幾個檔案：合成一次通知
        (0..5).for_each(|n| std::fs::write(root.join(format!("src/f{n}.rs")), "x").unwrap());
        assert!(wait_until(|| count.load(Ordering::SeqCst) >= 1), "工作區的變動要通知");
        std::thread::sleep(Duration::from_millis(1000));
        assert_eq!(count.load(Ordering::SeqCst), 1, "連續的變動要合成一次通知");

        // 改忽略規則本身要通知，之後照新規則判斷（不再忽略 *.log）
        std::fs::write(root.join(".gitignore"), "dist/\n").unwrap();
        assert!(wait_until(|| count.load(Ordering::SeqCst) >= 2), "改 .gitignore 要通知");
        std::thread::sleep(Duration::from_millis(1000));
        std::fs::write(root.join("server.log"), "y").unwrap();
        assert!(wait_until(|| count.load(Ordering::SeqCst) >= 3), "規則改掉之後，log 檔的變動要通知");

        // 重複 start 同一個 repo 不會多開
        start(&root, || {}).unwrap();
        assert_eq!(WATCHED.lock().unwrap().iter().filter(|entry| entry.root == root).count(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }
}
