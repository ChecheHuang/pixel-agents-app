//! 「開在獨立分支」的 agent：同一個 repo 開好幾個 agent 時，各自在一個 git worktree 裡改，不會互相蓋掉檔案或搶著編譯。
//! - 位置跟 Claude Code 自己的 worktree 一樣：<repo>/.claude/worktrees/<名字>，分支 agent/<名字>；
//!   路徑加進 .git/info/exclude（只影響這台電腦），不動 repo 的 .gitignore
//! - 從哪個分支開的記在 git config 的 branch.<分支>.paBase，合併時合回那裡；分支刪掉時 git 會一起清掉這段設定
//! - 合併在主資料夾做 `git merge`；有衝突就 `git merge --abort` 還原並列出衝突的檔案，不自動解
//! - 專案根目錄有 .worktreeinclude（寫法跟 .gitignore 一樣）時，把清單裡、又被 git 忽略的檔案（例如 .env）複製到新的 worktree。
//!   專案裡的檔案不會讓工坊執行任何指令：專案可能是別人的，開個分支不該跑起它的腳本
//! - 準備指令（例如 npm ci）只跑使用者自己在視窗裡填的那一行，由前端記在這台電腦（worktree.js），見 setup.rs
//! - 只認 .claude/worktrees/ 底下、分支是 agent/ 開頭的資料夾，免得刪到使用者自己的 worktree

use super::{is_safe_relative_path, run_git, run_git_ok};
use crate::files::ignored_paths;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};

const WORKTREES_DIR: [&str; 2] = [".claude", "worktrees"];
const BRANCH_PREFIX: &str = "agent/";
const BASE_KEY: &str = "paBase";
const EXCLUDE_LINE: &str = "/.claude/worktrees/";
const INCLUDE_FILE: &str = ".worktreeinclude";
const MAX_SLUG_CHARS: usize = 40;
// 名字撞到既有的分支或資料夾時加 -2、-3…，最多試這麼多次
const MAX_SUFFIX: usize = 99;

/// 分支與資料夾名稱：只留英文字母、數字、-，其他字元換成 -；全部都不能用（例如全是中文）就回 None
pub(crate) fn slug_of(name: &str) -> Option<String> {
    let mapped: String = name.trim().chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
    let slug = mapped.split('-').filter(|part| !part.is_empty()).collect::<Vec<_>>().join("-");
    let slug: String = slug.chars().take(MAX_SLUG_CHARS).collect();
    let slug = slug.trim_end_matches('-').to_string();
    (!slug.is_empty()).then_some(slug)
}

fn worktree_path(root: &Path, slug: &str) -> PathBuf {
    WORKTREES_DIR.iter().fold(root.to_path_buf(), |path, part| path.join(part)).join(slug)
}

/// 資料夾是不是我們開的 worktree：回傳主資料夾與名字（只看路徑形狀，不碰檔案）
pub(crate) fn parse_worktree_path(dir: &str) -> Option<(PathBuf, String)> {
    let parts: Vec<&str> = dir.trim_end_matches(['/', '\\']).split(['/', '\\']).collect();
    let [.., claude, worktrees, slug] = parts.as_slice() else { return None };
    if *claude != WORKTREES_DIR[0] || *worktrees != WORKTREES_DIR[1] || slug_of(slug).as_deref() != Some(slug) {
        return None;
    }
    let root = parts[..parts.len() - 3].join(std::path::MAIN_SEPARATOR_STR);
    (!root.is_empty()).then(|| (PathBuf::from(root), slug.to_string()))
}

/// exclude 檔加上 worktree 資料夾；已經有就回 None（不必寫）
pub(crate) fn exclude_with_worktrees(existing: &str) -> Option<String> {
    if existing.lines().any(|line| line.trim() == EXCLUDE_LINE) {
        return None;
    }
    let separator = if existing.is_empty() || existing.ends_with('\n') { "" } else { "\n" };
    Some(format!("{existing}{separator}{EXCLUDE_LINE}\n"))
}

fn trimmed(output: String) -> String {
    output.trim().to_string()
}

fn current_branch(dir: &Path) -> Result<String, String> {
    run_git_ok(dir, &["symbolic-ref", "--quiet", "--short", "HEAD"]).map(trimmed).map_err(|_| "目前不在任何分支上（detached HEAD）".to_string())
}

fn branch_exists(root: &Path, branch: &str) -> bool {
    run_git(root, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{branch}")]).is_ok_and(|output| output.code == Some(0))
}

fn base_of(root: &Path, branch: &str) -> Result<String, String> {
    run_git_ok(root, &["config", &format!("branch.{branch}.{BASE_KEY}")]).map(trimmed).map_err(|_| format!("找不到「{branch}」是從哪個分支開的，請自己用 git 合併"))
}

fn is_dirty(dir: &Path) -> Result<bool, String> {
    run_git_ok(dir, &["status", "--porcelain"]).map(|output| !output.trim().is_empty())
}

fn add_exclude(root: &Path) -> Result<(), String> {
    let common = PathBuf::from(trimmed(run_git_ok(root, &["rev-parse", "--git-common-dir"])?));
    let common = if common.is_absolute() { common } else { root.join(common) };
    let info = common.join("info");
    let file = info.join("exclude");
    let existing = std::fs::read_to_string(&file).unwrap_or_default();
    let Some(next) = exclude_with_worktrees(&existing) else { return Ok(()) };
    std::fs::create_dir_all(&info).and_then(|_| std::fs::write(&file, next)).map_err(|e| format!("寫不進 {}：{e}", file.display()))
}

/// 名字沒被用過的版本：name、name-2、name-3…
fn free_slug(root: &Path, slug: &str) -> Result<String, String> {
    std::iter::once(slug.to_string())
        .chain((2..=MAX_SUFFIX).map(|n| format!("{slug}-{n}")))
        .find(|candidate| !worktree_path(root, candidate).exists() && !branch_exists(root, &format!("{BRANCH_PREFIX}{candidate}")))
        .ok_or_else(|| format!("「{slug}」這個名字用太多次了，換一個"))
}

/// 清單裡要帶去新 worktree 的檔案（相對路徑）：要符合 .worktreeinclude，而且真的被 git 忽略。
/// 沒被忽略的不帶：帶過去會變成那個分支上的未追蹤檔案，agent 可能順手 commit
fn included_files(root: &Path) -> Result<Vec<String>, String> {
    if !root.join(INCLUDE_FILE).is_file() {
        return Ok(Vec::new());
    }
    let output = run_git_ok(root, &["ls-files", "-z", "--others", "--ignored", &format!("--exclude-from={INCLUDE_FILE}")])?;
    let wanted: Vec<String> = output.split('\0').filter(|path| !path.is_empty()).map(str::to_string).collect();
    let ignored = ignored_paths(&root.to_string_lossy(), &wanted);
    Ok(wanted.into_iter().filter(|path| ignored.contains(path) && is_safe_relative_path(path) && !path.starts_with(&EXCLUDE_LINE[1..])).collect())
}

/// 不覆蓋：worktree 裡已經有的檔案是 git 簽出來的版本
fn copy_included(root: &Path, target: &Path, file: &str) -> Result<(), String> {
    let destination = target.join(file);
    if destination.exists() {
        return Ok(());
    }
    let parent = destination.parent().ok_or("路徑不對")?;
    std::fs::create_dir_all(parent).and_then(|_| std::fs::copy(root.join(file), &destination)).map(|_| ()).map_err(|e| e.to_string())
}

/// 帶過去幾個、哪些沒成功。分支已經開好了，所以帶檔案失敗只回報，不讓整件事失敗
fn bring_included(root: &Path, target: &Path) -> (usize, Vec<String>) {
    let files = match included_files(root) {
        Ok(files) => files,
        Err(error) => return (0, vec![format!("{INCLUDE_FILE}：{error}")]),
    };
    let failed: Vec<String> = files.iter().filter_map(|file| copy_included(root, target, file).err().map(|error| format!("{file}：{error}"))).collect();
    (files.len() - failed.len(), failed)
}

fn create(dir: &str, name: &str) -> Result<Value, String> {
    let slug = slug_of(name).ok_or("名字要有英文字母或數字（會拿來當分支名稱）")?;
    let root = PathBuf::from(trimmed(run_git_ok(Path::new(dir), &["rev-parse", "--show-toplevel"]).map_err(|e| format!("這個資料夾不是 git 專案（{e}）"))?));
    if parse_worktree_path(&root.to_string_lossy()).is_some() {
        return Err("這個資料夾本身已經是獨立分支了，請從主資料夾開".to_string());
    }
    let base = current_branch(&root).map_err(|e| format!("{e}，沒辦法從這裡開獨立分支"))?;
    run_git_ok(&root, &["rev-parse", "--verify", "HEAD"]).map_err(|_| "這個 repo 還沒有任何 commit，先 commit 一次才能開獨立分支".to_string())?;
    let slug = free_slug(&root, &slug)?;
    let branch = format!("{BRANCH_PREFIX}{slug}");
    let path = worktree_path(&root, &slug);
    add_exclude(&root)?;
    run_git_ok(&root, &["worktree", "add", "-b", &branch, &path.to_string_lossy(), &base])?;
    run_git_ok(&root, &["config", &format!("branch.{branch}.{BASE_KEY}"), &base])?;
    let (copied, failed) = bring_included(&root, &path);
    Ok(json!({ "path": path.to_string_lossy(), "branch": branch, "base": base, "slug": slug, "copied": copied, "copyFailed": failed }))
}

struct Worktree {
    root: PathBuf,
    path: PathBuf,
    branch: String,
}

fn open(dir: &str) -> Result<Worktree, String> {
    let (root, slug) = parse_worktree_path(dir).ok_or("這個 agent 不是開在獨立分支（.claude/worktrees/）")?;
    let path = PathBuf::from(dir);
    let branch = current_branch(&path).unwrap_or_else(|_| format!("{BRANCH_PREFIX}{slug}"));
    if !branch.starts_with(BRANCH_PREFIX) {
        return Err(format!("這個資料夾的分支是「{branch}」，不是工坊開的獨立分支，請自己用 git 處理"));
    }
    Ok(Worktree { root, path, branch })
}

fn info(dir: &str) -> Result<Value, String> {
    let worktree = open(dir)?;
    let base = base_of(&worktree.root, &worktree.branch)?;
    let ahead = trimmed(run_git_ok(&worktree.root, &["rev-list", "--count", &format!("{base}..{}", worktree.branch)])?);
    Ok(json!({ "branch": worktree.branch, "base": base, "ahead": ahead.parse::<u64>().unwrap_or(0), "isDirty": is_dirty(&worktree.path)?, "root": worktree.root.to_string_lossy() }))
}

fn conflicted_files(root: &Path) -> Vec<String> {
    run_git_ok(root, &["diff", "--name-only", "--diff-filter=U"]).map(|output| output.lines().map(str::to_string).collect()).unwrap_or_default()
}

fn merge(dir: &str) -> Result<String, String> {
    let worktree = open(dir)?;
    let base = base_of(&worktree.root, &worktree.branch)?;
    if is_dirty(&worktree.path)? {
        return Err("這個分支還有沒 commit 的改動。先請 agent commit（或在 Git 面板提交），再合併".to_string());
    }
    let ahead = trimmed(run_git_ok(&worktree.root, &["rev-list", "--count", &format!("{base}..{}", worktree.branch)])?);
    if ahead == "0" {
        return Ok(format!("「{}」沒有新的 commit，不用合併", worktree.branch));
    }
    let main_branch = current_branch(&worktree.root)?;
    if main_branch != base {
        return Err(format!("主資料夾現在在「{main_branch}」分支，要先切回「{base}」才能合併"));
    }
    let output = run_git(&worktree.root, &["merge", "--no-edit", &worktree.branch])?;
    if output.code == Some(0) {
        return Ok(format!("已把「{}」的 {ahead} 個 commit 合併回「{base}」", worktree.branch));
    }
    let conflicts = conflicted_files(&worktree.root);
    if conflicts.is_empty() {
        return Err(format!("合併失敗：{}", output.stderr));
    }
    run_git_ok(&worktree.root, &["merge", "--abort"])?;
    Err(format!("合併時有衝突，已經還原、什麼都沒改。衝突的檔案：\n{}\n請自己解決衝突再合併（例如請 agent 先把「{base}」合進它的分支）", conflicts.join("\n")))
}

/// 拿掉工作樹與分支：remove_args 是 `git worktree remove` 的參數，branch_flag 是 `git branch` 刪除用的旗標
fn drop_worktree(worktree: &Worktree, remove_args: &[&str], branch_flag: &str) -> Result<(), String> {
    let path = worktree.path.to_string_lossy().into_owned();
    let args: Vec<&str> = ["worktree", "remove"].into_iter().chain(remove_args.iter().copied()).chain([path.as_str()]).collect();
    run_git_ok(&worktree.root, &args).map_err(|e| format!("刪不掉工作樹（可能還有程式開著這個資料夾）：{e}"))?;
    run_git_ok(&worktree.root, &["branch", branch_flag, &worktree.branch]).map(|_| ())
}

/// 合併完收尾：git 會擋還有沒 commit 改動的工作樹、還沒合併的分支
fn remove_merged(dir: &str) -> Result<(), String> {
    drop_worktree(&open(dir)?, &[], "-d")
}

/// 丟棄：不管有沒有合併、有沒有沒 commit 的改動都刪
fn discard(dir: &str) -> Result<(), String> {
    drop_worktree(&open(dir)?, &["--force"], "-D")
}

/// 能不能從這個資料夾開獨立分支：在 git repo 裡，而且自己不是獨立分支。只看檔案、不開 git，選單每次打開都會問
fn can_branch(dir: &str) -> bool {
    parse_worktree_path(dir).is_none() && Path::new(dir).ancestors().any(|folder| folder.join(".git").exists())
}

/// 準備指令只能在工坊開的獨立分支裡跑
pub(super) fn own_worktree(dir: &str) -> Result<PathBuf, String> {
    open(dir).map(|worktree| worktree.path)
}

async fn blocking<T: Send + 'static>(task: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(task).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn worktree_create(dir: String, name: String) -> Result<Value, String> {
    blocking(move || create(&dir, &name)).await
}

/// 「+」選單：哪些資料夾要有「獨立分支」按鈕（順序跟傳進來的一樣）
#[tauri::command]
pub async fn worktree_available(dirs: Vec<String>) -> Result<Vec<bool>, String> {
    blocking(move || Ok(dirs.iter().map(|dir| can_branch(dir)).collect())).await
}

#[tauri::command]
pub async fn worktree_info(dir: String) -> Result<Value, String> {
    blocking(move || info(&dir)).await
}

#[tauri::command]
pub async fn worktree_merge(dir: String) -> Result<String, String> {
    blocking(move || merge(&dir)).await
}

/// 合併完收尾：分支已經合進去了才刪得掉（git branch -d 會擋沒合併的）
#[tauri::command]
pub async fn worktree_remove(dir: String) -> Result<(), String> {
    blocking(move || remove_merged(&dir)).await
}

/// 丟棄：連同沒合併的 commit 與沒 commit 的改動一起刪
#[tauri::command]
pub async fn worktree_discard(dir: String) -> Result<(), String> {
    blocking(move || discard(&dir)).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slug_keeps_ascii_letters_digits_and_dashes() {
        assert_eq!(slug_of("Fix Login Bug").as_deref(), Some("fix-login-bug"));
        assert_eq!(slug_of("  修 login／頁面 v2 ").as_deref(), Some("login-v2"));
        assert_eq!(slug_of("全中文"), None);
        assert_eq!(slug_of("---"), None);
        assert_eq!(slug_of(&"a".repeat(60)).map(|s| s.len()), Some(MAX_SLUG_CHARS));
    }

    #[test]
    fn worktree_path_is_recognised_only_under_claude_worktrees() {
        let (root, slug) = parse_worktree_path(r"C:\work\app\.claude\worktrees\fix-login").unwrap();
        assert_eq!((root.to_string_lossy().replace('\\', "/"), slug.as_str()), ("C:/work/app".to_string(), "fix-login"));
        assert!(parse_worktree_path("/home/me/app/.claude/worktrees/fix/").is_some());
        assert!(parse_worktree_path(r"C:\work\app").is_none());
        assert!(parse_worktree_path(r"C:\work\app\.claude\worktrees\有中文").is_none());
        assert!(parse_worktree_path(r"C:\work\app\worktrees\fix").is_none());
    }

    #[test]
    fn exclude_line_is_added_once() {
        assert_eq!(exclude_with_worktrees("").as_deref(), Some("/.claude/worktrees/\n"));
        assert_eq!(exclude_with_worktrees("# x\n*.log").as_deref(), Some("# x\n*.log\n/.claude/worktrees/\n"));
        assert_eq!(exclude_with_worktrees("a\n/.claude/worktrees/\n"), None);
    }

    fn git(dir: &Path, args: &[&str]) {
        assert!(super::super::git_command(dir).args(args).status().unwrap().success(), "git {args:?} 失敗");
    }

    fn new_repo(name: &str) -> (PathBuf, PathBuf) {
        let base = std::env::temp_dir().join(format!("pa-worktree-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let repo = base.join("repo");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["config", "user.email", "t@example.com"]);
        git(&repo, &["config", "user.name", "tester"]);
        std::fs::write(repo.join("a.txt"), "1\n").unwrap();
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-qm", "first"]);
        (base, repo)
    }

    #[test]
    fn create_commit_merge_and_remove() {
        let (base, repo) = new_repo("merge");
        let created = create(&repo.to_string_lossy(), "Fix Login").unwrap();
        let path = created["path"].as_str().unwrap().to_string();
        assert_eq!(created["branch"], "agent/fix-login");
        assert_eq!(created["base"], "main");
        // 主資料夾看不到 worktree 資料夾是未追蹤檔案（exclude 生效）
        assert!(!run_git_ok(&repo, &["status", "--porcelain"]).unwrap().contains(".claude"));
        // 同名再開一次會變成 -2
        assert_eq!(create(&repo.to_string_lossy(), "fix login").unwrap()["slug"], "fix-login-2");

        // 沒有 commit 時不用合併
        assert!(merge(&path).unwrap().contains("沒有新的 commit"));
        // 有沒 commit 的改動擋下來
        std::fs::write(Path::new(&path).join("b.txt"), "new\n").unwrap();
        assert!(merge(&path).unwrap_err().contains("沒 commit"));
        git(Path::new(&path), &["add", "-A"]);
        git(Path::new(&path), &["commit", "-qm", "add b"]);
        assert_eq!(info(&path).unwrap()["ahead"], 1);
        assert!(merge(&path).unwrap().contains("1 個 commit"));
        assert!(repo.join("b.txt").exists());
        remove_merged(&path).unwrap();
        assert!(!Path::new(&path).exists());
        assert!(!branch_exists(&repo, "agent/fix-login"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn conflict_is_aborted_and_reported() {
        let (base, repo) = new_repo("conflict");
        let path = create(&repo.to_string_lossy(), "edit").unwrap()["path"].as_str().unwrap().to_string();
        std::fs::write(Path::new(&path).join("a.txt"), "agent\n").unwrap();
        git(Path::new(&path), &["commit", "-qam", "agent edit"]);
        std::fs::write(repo.join("a.txt"), "me\n").unwrap();
        git(&repo, &["commit", "-qam", "my edit"]);
        let error = merge(&path).unwrap_err();
        assert!(error.contains("衝突") && error.contains("a.txt"), "{error}");
        // 還原了：主資料夾沒有合併中的狀態，檔案是自己的版本
        assert!(run_git_ok(&repo, &["status", "--porcelain"]).unwrap().trim().is_empty());
        assert_eq!(std::fs::read_to_string(repo.join("a.txt")).unwrap(), "me\n");
        // 丟棄：沒合併的分支也刪得掉
        discard(&path).unwrap();
        assert!(!branch_exists(&repo, "agent/edit"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn brings_only_listed_and_ignored_files() {
        let (base, repo) = new_repo("include");
        std::fs::create_dir_all(repo.join("apps/web")).unwrap();
        [(".gitignore", ".env\n*.log\n"), (".env", "KEY=root"), ("apps/web/.env", "KEY=web"), ("debug.log", "x"), ("note.txt", "沒被忽略")]
            .into_iter()
            .for_each(|(file, text)| std::fs::write(repo.join(file), text).unwrap());
        let root = repo.to_string_lossy().into_owned();
        // 沒有清單就什麼都不帶
        assert_eq!(create(&root, "plain").unwrap()["copied"], 0);

        std::fs::write(repo.join(INCLUDE_FILE), "# 註解\n.env\nnote.txt\n").unwrap();
        let created = create(&root, "with env").unwrap();
        let path = PathBuf::from(created["path"].as_str().unwrap());
        assert_eq!((created["copied"].clone(), created["copyFailed"].clone()), (json!(2), json!([])));
        assert_eq!(std::fs::read_to_string(path.join(".env")).unwrap(), "KEY=root");
        assert_eq!(std::fs::read_to_string(path.join("apps/web/.env")).unwrap(), "KEY=web");
        assert!(!path.join("debug.log").exists(), "沒列在清單裡的不帶");
        assert!(!path.join("note.txt").exists(), "沒被 git 忽略的不帶");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn only_repos_that_are_not_worktrees_can_branch() {
        let (base, repo) = new_repo("available");
        std::fs::create_dir_all(repo.join("apps/web")).unwrap();
        let worktree = create(&repo.to_string_lossy(), "one").unwrap()["path"].as_str().unwrap().to_string();
        assert!(can_branch(&repo.to_string_lossy()));
        assert!(can_branch(&repo.join("apps/web").to_string_lossy()), "repo 裡的子資料夾也可以");
        assert!(!can_branch(&worktree));
        assert!(!can_branch(&base.join("nope").to_string_lossy()));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn refuses_folders_that_are_not_ours() {
        let (base, repo) = new_repo("refuse");
        assert!(own_worktree(&repo.to_string_lossy()).is_err());
        assert!(merge(&repo.to_string_lossy()).is_err());
        assert!(discard(&repo.to_string_lossy()).is_err());
        let _ = std::fs::remove_dir_all(&base);
    }
}
