//! 監看 repo 的檔案變動：工作區有檔案被改、或 .git 裡的 HEAD／index／refs 變了，就通知前端重讀。
//! 比每隔幾秒輪詢便宜得多（閒置時幾乎不花資源）。略過 .git/objects、node_modules、target 這類會大量寫入又跟 Git 面板無關的地方。
//! 有些檔案系統事件可能漏掉，所以前端仍保留一個很慢的輪詢當保底。
//! 監看綁在資料夾本身、不是路徑：repo 被刪掉再重建（同一路徑）後，舊的監看不會再有事件也不會報錯。
//! 所以監看時記下資料夾的身分，路徑換了一個資料夾就算失效：放掉它、告訴前端，讓前端重新要求監看。

use notify::event::{EventKind, ModifyKind, RenameMode};
use notify::{recommended_watcher, Event, RecommendedWatcher, RecursiveMode, Watcher};
use std::hash::{DefaultHasher, Hash, Hasher};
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
const RELEVANT_GIT_ENTRIES: [&str; 10] = [
    "HEAD",
    "index",
    "packed-refs",
    "refs",
    "MERGE_HEAD",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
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

/// 獨立分支（git worktree）、submodule 的 `.git` 是一個檔案，HEAD 與 index 在 git_dir、分支在（跟主資料夾共用的）common_dir
struct LinkedGit {
    git_dir: PathBuf,
    common_dir: PathBuf,
}

/// `.git` 是檔案時，它指到的真正位置；一般的 repo（`.git` 是資料夾）回 None
fn linked_git_of(root: &Path) -> Option<LinkedGit> {
    let pointer = std::fs::read_to_string(root.join(".git")).ok()?;
    let git_dir = root.join(pointer.strip_prefix("gitdir:")?.trim()).canonicalize().ok()?;
    // 沒有 commondir 檔（submodule）：分支就在 git_dir 裡
    let common_dir = match std::fs::read_to_string(git_dir.join("commondir")) {
        Ok(common) => git_dir.join(common.trim()).canonicalize().ok()?,
        Err(_) => git_dir.clone(),
    };
    Some(LinkedGit { git_dir, common_dir })
}

/// 事件裡的路徑會用的根目錄。Mac 回報的是解開 symlink 之後的路徑，拿原本的路徑去比會全部對不上；
/// Windows 照開始監看時給的路徑回報（canonicalize 還會多出特殊的開頭），不能換
fn event_root(root: &Path) -> PathBuf {
    if cfg!(windows) {
        return root.to_path_buf();
    }
    root.canonicalize().unwrap_or_else(|_| root.to_path_buf())
}

struct EventPath<'a> {
    root: &'a Path,
    linked: Option<&'a LinkedGit>,
    path: &'a Path,
}

/// 事件的完整路徑 → 相對於 repo 根目錄的路徑；放在別處的 git 資料當成在 `.git` 底下，後面的判斷就跟一般 repo 一樣
fn relative_path(EventPath { root, linked, path }: EventPath) -> Option<PathBuf> {
    if let Ok(relative) = path.strip_prefix(root) {
        return Some(relative.to_path_buf());
    }
    let linked = linked?;
    if let Ok(entry) = path.strip_prefix(&linked.git_dir) {
        return Some(Path::new(".git").join(entry));
    }
    // 共用的那一份只看分支：裡面的 HEAD、index 是主資料夾自己的
    let entry = path.strip_prefix(&linked.common_dir).ok()?;
    (entry.starts_with("refs") || entry.starts_with("packed-refs")).then(|| Path::new(".git").join(entry))
}

/// 資料夾的身分（磁碟＋檔案編號）：同一個路徑刪掉再建會不一樣。不用建立時間：Windows 會讓短時間內同名重建的沿用舊的時間。
/// 只留雜湊、不留開著的 handle，免得擋住別人刪這個資料夾
fn identity_of(directory: &Path) -> Option<u64> {
    let handle = same_file::Handle::from_path(directory).ok()?;
    let mut hasher = DefaultHasher::new();
    handle.hash(&mut hasher);
    Some(hasher.finish())
}

/// 正在監看的 repo。watcher 放掉（drop）就停止監看
struct Watched {
    root: PathBuf,
    /// 監看中的資料夾與開始監看時的身分
    directories: Vec<(PathBuf, Option<u64>)>,
    _watcher: RecommendedWatcher,
}

impl Watched {
    /// 監看的資料夾被刪掉、搬走或重建過：不會再收到事件了
    fn is_stale(&self) -> bool {
        self.directories.iter().any(|(directory, identity)| identity_of(directory) != *identity)
    }
}

/// 監看的資料夾已經失效就放掉它；回傳有沒有放掉
fn drop_if_stale(root: &Path) -> bool {
    let Ok(mut watched) = WATCHED.lock() else { return false };
    match watched.iter().position(|entry| entry.root == root && entry.is_stale()) {
        Some(index) => {
            watched.remove(index);
            true
        }
        None => false,
    }
}

/// 監看執行緒收到的訊號
#[derive(Clone, Copy, PartialEq, Eq)]
enum Signal {
    /// 有 Git 面板在意的變動
    Changed,
    /// 可能整個 repo 都不見了（最上層的東西被刪、監看出錯），要確認監看還有沒有效
    MaybeGone,
}

/// 這個事件是不是有東西被刪掉或搬走
fn is_removal(kind: &EventKind) -> bool {
    matches!(kind, EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(RenameMode::From)))
}

pub struct Watch<'a, C, L> {
    pub root: &'a Path,
    /// 變動安靜下來之後呼叫一次（在另一條執行緒）
    pub on_change: C,
    /// 監看失效（repo 被刪掉或重建）時呼叫一次，之後不會再有任何通知
    pub on_lost: L,
}

#[derive(Debug, Default)]
pub struct Started {
    /// 因為超過上限而被擠掉的舊 repo（呼叫端要通知前端它不再被監看了）
    pub evicted: Option<PathBuf>,
    /// 原本的監看已經失效、換成新的：中間的變動沒有通知到，呼叫端要請前端重讀
    pub is_renewed: bool,
}

static WATCHED: Mutex<Vec<Watched>> = Mutex::new(Vec::new());

/// 開始監看。已經在監看、而且還有效就什麼都不做；失效了就換成新的
pub fn start<C: Fn() + Send + 'static, L: FnOnce() + Send + 'static>(watch: Watch<'_, C, L>) -> Result<Started, String> {
    let Watch { root, on_change, on_lost } = watch;
    let is_renewed = drop_if_stale(root);
    let mut watched = WATCHED.lock().map_err(|e| e.to_string())?;
    if watched.iter().any(|entry| entry.root == root) {
        return Ok(Started::default());
    }
    let (sender, receiver) = mpsc::channel::<Signal>();
    let base = event_root(root);
    let linked = linked_git_of(root);
    // 遞迴監看 common_dir 就包含 git_dir（worktree 的在 .git/worktrees/<名字>）
    let common_dir = linked.as_ref().map(|linked| linked.common_dir.clone());
    // 身分要在開始監看之前記：之後才記的話，中間被重建就會把新的當成監看中的
    let directories: Vec<(PathBuf, Option<u64>)> =
        std::iter::once(root.to_path_buf()).chain(common_dir).map(|directory| (directory.clone(), identity_of(&directory))).collect();
    let rules = Mutex::new(gitignore_of(root));
    let mut watcher = recommended_watcher(move |event: notify::Result<Event>| {
        // 接收端已結束（監看被放掉）時送不出去也沒關係
        let Ok(event) = event else {
            let _ = sender.send(Signal::MaybeGone);
            return;
        };
        let relatives: Vec<PathBuf> =
            event.paths.iter().filter_map(|path| relative_path(EventPath { root: &base, linked: linked.as_ref(), path })).collect();
        // 刪掉整個 repo 時，最後刪的一定是最上層的項目
        if is_removal(&event.kind) && relatives.iter().any(|relative| relative.components().count() <= 1) {
            let _ = sender.send(Signal::MaybeGone);
        }
        let changed: Vec<&Path> = relatives.iter().map(PathBuf::as_path).filter(|relative| is_relevant(relative)).collect();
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
            let _ = sender.send(Signal::Changed);
        }
    })
    .map_err(|e| format!("無法建立檔案監看：{e}"))?;
    directories
        .iter()
        .try_for_each(|(directory, _)| watcher.watch(directory, RecursiveMode::Recursive).map_err(|e| format!("無法監看 {}：{e}", directory.display())))?;
    let thread_root = root.to_path_buf();
    // 等事件安靜下來再通知：收到第一個事件後持續吃掉後續事件，直到 QUIET_PERIOD 內沒有新的為止
    std::thread::spawn(move || {
        while let Ok(first) = receiver.recv() {
            let rest = std::iter::from_fn(|| receiver.recv_timeout(QUIET_PERIOD).ok());
            // 用 fold 不用 any：any 一找到就停，後面的事件會被當成下一批
            #[allow(clippy::unnecessary_fold)]
            let is_changed = std::iter::once(first).chain(rest).fold(false, |is_changed, signal| is_changed || signal == Signal::Changed);
            if drop_if_stale(&thread_root) {
                on_lost();
                return;
            }
            if is_changed {
                on_change();
            }
        }
    });
    watched.push(Watched { root: root.to_path_buf(), directories, _watcher: watcher });
    Ok(Started { evicted: (watched.len() > MAX_WATCHED).then(|| watched.remove(0).root), is_renewed })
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
        // Mac 會把開始監看前一瞬間的變動也補報一次：等上面建的檔案過去再開始
        #[cfg(not(windows))]
        std::thread::sleep(Duration::from_millis(1500));
        let count = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&count);
        let on_change = move || {
            counter.fetch_add(1, Ordering::SeqCst);
        };
        start(Watch { root: &root, on_change, on_lost: || {} }).unwrap();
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
        assert!(!start(Watch { root: &root, on_change: || {}, on_lost: || {} }).unwrap().is_renewed);
        assert_eq!(WATCHED.lock().unwrap().iter().filter(|entry| entry.root == root).count(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    fn git(dir: &Path, args: &[&str]) {
        assert!(super::super::git_command(dir).args(args).status().unwrap().success(), "git {args:?} 失敗");
    }

    fn commit(dir: &Path, name: &str) {
        std::fs::write(dir.join(name), name).unwrap();
        git(dir, &["add", "-A"]);
        git(dir, &["-c", "user.email=t@example.com", "-c", "user.name=tester", "commit", "-qm", name]);
    }

    fn new_repo(repo: &Path) {
        std::fs::create_dir_all(repo).unwrap();
        git(repo, &["init", "-q", "-b", "main"]);
        commit(repo, "first");
    }

    struct Counted {
        changes: Arc<AtomicUsize>,
        losses: Arc<AtomicUsize>,
        is_renewed: bool,
    }

    /// 開始監看並數通知次數；回來時監看已經就緒
    fn watch_counted(root: &Path) -> Counted {
        let (changes, losses) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
        let (change_counter, loss_counter) = (Arc::clone(&changes), Arc::clone(&losses));
        let on_change = move || {
            change_counter.fetch_add(1, Ordering::SeqCst);
        };
        let on_lost = move || {
            loss_counter.fetch_add(1, Ordering::SeqCst);
        };
        let started = start(Watch { root, on_change, on_lost }).unwrap();
        std::thread::sleep(Duration::from_millis(500));
        Counted { changes, losses, is_renewed: started.is_renewed }
    }

    fn temp_base(name: &str) -> PathBuf {
        let base = std::env::temp_dir().join(format!("pa-watch-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        base
    }

    #[test]
    fn a_recreated_repo_is_reported_as_lost_and_can_be_watched_again() {
        let base = temp_base("recreate");
        let repo = base.join("repo");
        new_repo(&repo);
        let first = watch_counted(&repo);

        // 只刪掉最上層的一個檔案：監看還有效
        std::fs::remove_file(repo.join("first")).unwrap();
        std::thread::sleep(Duration::from_millis(1000));
        assert_eq!(first.losses.load(Ordering::SeqCst), 0, "repo 還在，不能當成失效");

        std::fs::remove_dir_all(&repo).unwrap();
        new_repo(&repo);
        assert!(wait_until(|| first.losses.load(Ordering::SeqCst) == 1), "刪掉重建之後要回報監看失效");

        let second = watch_counted(&repo);
        commit(&repo, "second");
        assert!(wait_until(|| second.changes.load(Ordering::SeqCst) >= 1), "重新監看之後，commit 要通知");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn starting_again_renews_a_watch_whose_folder_was_swapped_without_events() {
        let base = temp_base("swap");
        let repo = base.join("repo");
        new_repo(&repo);
        watch_counted(&repo);
        // 整個資料夾改名：裡面沒有任何變動，監看不會有事件
        std::fs::rename(&repo, base.join("old")).unwrap();
        new_repo(&repo);
        let renewed = watch_counted(&repo);
        assert!(renewed.is_renewed, "路徑上換了一個資料夾，要換成新的監看");
        commit(&repo, "second");
        assert!(wait_until(|| renewed.changes.load(Ordering::SeqCst) >= 1));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_linked_worktree_hears_its_own_commits_and_the_shared_branches() {
        let base = temp_base("worktree");
        let (repo, tree) = (base.join("repo"), base.join("tree"));
        new_repo(&repo);
        git(&repo, &["worktree", "add", "-q", "-b", "agent/x", &tree.to_string_lossy()]);
        let watched = watch_counted(&tree);

        // 工作樹的檔案沒變，只有主資料夾的 .git 裡的分支動了
        git(&tree, &["-c", "user.email=t@example.com", "-c", "user.name=tester", "commit", "-q", "--allow-empty", "-m", "empty"]);
        assert!(wait_until(|| watched.changes.load(Ordering::SeqCst) >= 1), "工作樹裡的 commit 要通知");
        std::thread::sleep(Duration::from_millis(1000));
        let before_merge = watched.changes.load(Ordering::SeqCst);
        git(&repo, &["merge", "-q", "agent/x"]);
        assert!(wait_until(|| watched.changes.load(Ordering::SeqCst) > before_merge), "合併回主分支要通知看著工作樹的面板");
        let _ = std::fs::remove_dir_all(&base);
    }
}
