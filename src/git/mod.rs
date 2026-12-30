//! 「Git」面板（src/git.js）的後端：呼叫使用者本機的 git，結果跟終端機打 `git status`、`git diff` 一致。
//! - 純計算（不啟動 git）在子模組：status 輸出解析、並排 diff 整理與折疊、圖譜線排版、檔案監看的過濾規則
//! - 效能：repo 根目錄快取，不在任何 repo 裡的資料夾不開 git；status 一個 git 程序就拿到分支／stash／變更；查詢加 GIT_OPTIONAL_LOCKS=0；
//!   status／log／diff 回傳簽章，前端帶上次的簽章來問，沒變就只回 { unchanged: true }；
//!   diff 原文、上好色的 diff、從頭讀的 log 各有小快取（檔案／分支沒動就不再開 git、不再上色）

mod diffview;
mod graph;
mod repos;
mod status;
mod watch;
// 開在獨立分支（worktree）的 agent：建立、合併回原分支、丟棄
pub mod setup;
pub mod worktree;
// 合併衝突：進行到一半的操作、衝突區塊
pub mod conflict;

use crate::files::highlight::Palette;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{LazyLock, Mutex};

/// 單一檔案 diff 的上限；超過就截斷，免得巨大的檔案（鎖定檔、產生物）卡住畫面
const MAX_DIFF_BYTES: usize = 1_000_000;
/// 要求 git 把整個檔案當成 context 輸出：並排檢視要自己折疊沒改的行，點開「隱藏行」才有內容可以展開
const FULL_FILE_CONTEXT: &str = "--unified=1000000";
/// Windows：不要為了每次 git 查詢閃出黑色命令列視窗
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

pub(crate) fn git_command(dir: &Path) -> Command {
    let mut command = Command::new("git");
    // quotepath=false：中文檔名照原樣輸出，不要變成 \344\270\255 這種跳脫字串
    command.arg("-c").arg("core.quotepath=false").arg("-C").arg(dir);
    // 查詢時不要順手更新 index：避免觸發檔案監看自己吵自己，也不跟 agent 自己跑的 git 搶 index.lock
    command.env("GIT_OPTIONAL_LOCKS", "0");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

pub(crate) struct GitOutput {
    pub(crate) code: Option<i32>,
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: String,
}

pub(crate) fn run_git(dir: &Path, args: &[&str]) -> Result<GitOutput, String> {
    let output = git_command(dir).args(args).output().map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => "找不到 git，請先安裝 git 並確認它在 PATH 上".to_string(),
        _ => format!("執行 git 失敗：{e}"),
    })?;
    Ok(GitOutput {
        code: output.status.code(),
        stdout: output.stdout,
        stderr: String::from_utf8_lossy(&output.stderr).trim().to_string(),
    })
}

/// 成功才回標準輸出；失敗把 git 的錯誤訊息帶出去
fn run_git_ok(dir: &Path, args: &[&str]) -> Result<String, String> {
    let output = run_git(dir, args)?;
    if output.code == Some(0) {
        return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
    }
    Err(if output.stderr.is_empty() { "git 執行失敗".to_string() } else { output.stderr })
}

/// 只收 repo 內的相對路徑：擋掉絕對路徑與「..」，免得查到 repo 外的檔案
pub(crate) fn is_safe_relative_path(path: &str) -> bool {
    let path = Path::new(path);
    !path.as_os_str().is_empty()
        && path.is_relative()
        && path.components().all(|part| matches!(part, std::path::Component::Normal(_)))
}

fn truncate_diff(text: String) -> String {
    if text.len() <= MAX_DIFF_BYTES {
        return text;
    }
    format!("{}\n\n… 內容太長，只顯示前 {} KB", cut_at_char_boundary(&text, MAX_DIFF_BYTES), MAX_DIFF_BYTES / 1000)
}

/// 資料夾 → repo 根目錄。每次查詢都問 git 要多花一個程序（Windows 上約 45ms），所以記起來；
/// 之後只確認那個根目錄的 .git 還在
static ROOT_CACHE: LazyLock<Mutex<HashMap<String, PathBuf>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// git 對不在任何 repo 裡的資料夾回的訊息
const NOT_A_REPOSITORY: &str = "fatal: not a git repository (or any of the parent directories): .git";

/// 這個資料夾往上一路都沒有 .git：一定不是 git 專案（純看檔案系統，不啟動 git）
fn is_outside_any_repo(dir: &Path) -> bool {
    !dir.ancestors().any(|folder| folder.join(".git").exists())
}

fn repo_root(dir: &str) -> Result<PathBuf, String> {
    if let Some(root) = ROOT_CACHE.lock().ok().and_then(|cache| cache.get(dir).cloned()) {
        if root.join(".git").exists() {
            return Ok(root);
        }
    }
    // 不是 git 專案的資料夾會一直被問（切換鈕上的小標、面板的定時重讀）：看一下檔案系統就知道答案，不必每次開一個 git
    if is_outside_any_repo(Path::new(dir)) {
        return Err(format!("這個資料夾不是 git 專案（{NOT_A_REPOSITORY}）"));
    }
    let output = run_git_ok(Path::new(dir), &["rev-parse", "--show-toplevel"]).map_err(|e| format!("這個資料夾不是 git 專案（{e}）"))?;
    let root = PathBuf::from(output.trim());
    if let Ok(mut cache) = ROOT_CACHE.lock() {
        cache.insert(dir.to_string(), root.clone());
    }
    Ok(root)
}

/// 內容的簽章（不是密碼學用途，只用來比對「跟上次一不一樣」）
fn signature_of(text: &str) -> String {
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    format!("{:016x}", hasher.finish())
}

/// 簽章跟前端帶來的一樣就只回 { unchanged: true }；否則把簽章加進內容一起回傳
fn answer_with_signature(mut value: Value, signature: String, known: Option<&str>) -> Value {
    if known == Some(signature.as_str()) {
        return json!({ "unchanged": true });
    }
    value["signature"] = json!(signature);
    value
}

/// 一個 git 程序就讀完 status、分支、stash；git 太舊（沒有 --show-stash）就退回 v1，分支與 stash 另外查
fn read_status(root: &Path) -> Result<status::StatusSummary, String> {
    let output = run_git(root, &["status", "--porcelain=v2", "--branch", "--show-stash", "-z", "--untracked-files=all"])?;
    if output.code == Some(0) {
        return Ok(status::parse_v2(&String::from_utf8_lossy(&output.stdout)));
    }
    let v1 = run_git_ok(root, &["status", "--porcelain=v1", "-z", "--untracked-files=all"])?;
    // 剛 init、還沒有 commit 時 HEAD 不存在，查不到分支名就當作沒有 commit
    let branch = run_git_ok(root, &["rev-parse", "--abbrev-ref", "HEAD"]).ok().map(|name| name.trim().to_string());
    let stashes = run_git_ok(root, &["stash", "list"]).map(|list| list.lines().count()).unwrap_or(0);
    Ok(status::StatusSummary { branch, stashes, changes: status::parse_v1(&v1), ..Default::default() })
}

/// 回傳 { root, branch, upstream, ahead, behind, stashes, operation, changes: [{ path, index, worktree }], signature }；
/// operation 是進行到一半的 merge／rebase／cherry-pick／revert（{ kind, message }，沒有就是 null，見 conflict.rs）；
/// index／worktree 是 git status 的兩個狀態字元（M 修改、A 新增、D 刪除、R 改名、? 未追蹤…）。
/// known 是前端上次拿到的簽章，沒變就只回 { unchanged: true }
#[tauri::command]
pub async fn git_status(dir: String, known: Option<String>) -> Result<Value, String> {
    let root = repo_root(&dir)?;
    let summary = read_status(&root)?;
    let changes: Vec<Value> = summary
        .changes
        .iter()
        .map(|entry| json!({ "path": entry.path, "index": entry.index.to_string(), "worktree": entry.worktree.to_string() }))
        .collect();
    let value = json!({
        "root": root.to_string_lossy(),
        "branch": summary.branch.unwrap_or_else(|| "（還沒有 commit）".to_string()),
        "upstream": summary.upstream,
        "ahead": summary.ahead,
        "behind": summary.behind,
        "stashes": summary.stashes,
        "operation": conflict::operation_json(&root),
        "changes": changes,
    });
    let signature = signature_of(&value.to_string());
    Ok(answer_with_signature(value, signature, known.as_deref()))
}

/// 一個 repo 在「變更」側欄的標題列要顯示的東西；查不到狀態（壞掉的 repo）就只有名字
fn repo_entry(path: String, name: String, is_root: bool) -> Value {
    let summary = repo_root(&path).and_then(|root| read_status(&root)).ok();
    json!({
        "path": path,
        "name": name,
        "isRoot": is_root,
        "branch": summary.as_ref().and_then(|status| status.branch.clone()),
        "changes": summary.as_ref().map(|status| status.changes.len()),
        // 收著的段只靠這一筆畫標題列（變更數、Pull／Push 上的數字、stash），不必每個 repo 再各查一次狀態
        "ahead": summary.as_ref().and_then(|status| status.ahead),
        "behind": summary.as_ref().and_then(|status| status.behind),
        "stashes": summary.as_ref().map(|status| status.stashes),
    })
}

fn repos_of(dir: &str) -> Vec<Value> {
    let base = Path::new(dir);
    // 資料夾本身在某個 repo 裡：排第一個，名字用資料夾名
    let own = repo_root(dir).ok().map(|root| (dir.to_string(), root.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| dir.to_string()), true));
    let nested = repos::find_nested(base).into_iter().map(|repo| (repo.to_string_lossy().into_owned(), repos::display_name(base, &repo), false));
    let all: Vec<(String, String, bool)> = own.into_iter().chain(nested).collect();
    // 每個 repo 要開一次 git 查狀態：一起查，不要一個一個等
    std::thread::scope(|scope| {
        let workers: Vec<_> = all.into_iter().map(|(path, name, is_root)| scope.spawn(move || repo_entry(path, name, is_root))).collect();
        workers.into_iter().filter_map(|worker| worker.join().ok()).collect()
    })
}

/// 這個資料夾能看的 repo：[{ path, name, isRoot, branch, changes, ahead, behind, stashes }]。isRoot 是資料夾本身所在的 repo（有的話排第一），
/// 其餘是往下兩層找到的。頁面只在換 agent、打開 Git 面板、按重新整理時問，不定時輪詢
#[tauri::command]
pub async fn git_repos(dir: String) -> Result<Vec<Value>, String> {
    tauri::async_runtime::spawn_blocking(move || repos_of(&dir)).await.map_err(|e| e.to_string())
}

/// 決定一個檔案 diff 結果的東西：檔案本身、index、HEAD 指到哪裡（HEAD 內容、它指的分支檔、packed-refs）。
/// 都沒變就沿用上次的 diff，不必再開 git（agent 一直在改別的檔案時，正在看的這個檔案每次都會被重問）。
/// worktree／submodule 的 .git 是檔案、不是資料夾：不快取
fn diff_fingerprint(root: &Path, path: &str) -> Option<String> {
    let git = root.join(".git");
    if !git.is_dir() {
        return None;
    }
    let meta = |file: PathBuf| std::fs::metadata(file).ok().map(|metadata| (metadata.len(), metadata.modified().ok()));
    let head = std::fs::read_to_string(git.join("HEAD")).ok()?;
    let branch = head.strip_prefix("ref: ").map(|reference| meta(git.join(reference.trim())));
    Some(format!("{:?}", (meta(root.join(path)), meta(git.join("index")), &head, branch, meta(git.join("packed-refs")))))
}

/// 最近讀過的 diff：(repo, 路徑, 種類) → (fingerprint, diff 原文)；滿了就整個清掉
const MAX_CACHED_DIFFS: usize = 64;
type DiffKey = (PathBuf, String, String);
static DIFF_CACHE: Mutex<Option<HashMap<DiffKey, (String, String)>>> = Mutex::new(None);

fn cached_diff(key: &DiffKey, fingerprint: &str) -> Option<String> {
    let cache = DIFF_CACHE.lock().ok()?;
    cache.as_ref()?.get(key).filter(|(saved, _)| saved == fingerprint).map(|(_, diff)| diff.clone())
}

fn remember_diff(key: DiffKey, entry: (String, String)) {
    let Ok(mut cache) = DIFF_CACHE.lock() else {
        return;
    };
    let diffs = cache.get_or_insert_with(HashMap::new);
    if diffs.len() >= MAX_CACHED_DIFFS {
        diffs.clear();
    }
    diffs.insert(key, entry);
}

/// 讀一個檔案的 diff 原文（整個檔案當 context，折疊由 diffview 處理），有快取（見 diff_fingerprint）。
/// kind：'unstaged'（工作區對暫存區）、'staged'（暫存區對 HEAD）、'untracked'（整個新檔案當成新增）
fn read_diff(dir: &str, path: &str, kind: &str) -> Result<String, String> {
    if !is_safe_relative_path(path) {
        return Err(format!("路徑不合法：{path}"));
    }
    let root = repo_root(dir)?;
    let key: DiffKey = (root.clone(), path.to_string(), kind.to_string());
    let fingerprint = diff_fingerprint(&root, path);
    if let Some(diff) = fingerprint.as_deref().and_then(|saved| cached_diff(&key, saved)) {
        return Ok(diff);
    }
    let diff = run_diff(&root, path, kind)?;
    if let Some(fingerprint) = fingerprint {
        remember_diff(key, (fingerprint, diff.clone()));
    }
    Ok(diff)
}

fn run_diff(root: &Path, path: &str, kind: &str) -> Result<String, String> {
    let args: Vec<&str> = match kind {
        "unstaged" => vec!["diff", "--no-color", FULL_FILE_CONTEXT, "--", path],
        "staged" => vec!["diff", "--cached", "--no-color", FULL_FILE_CONTEXT, "--", path],
        "untracked" => vec!["diff", "--no-index", "--no-color", "--", "/dev/null", path],
        other => return Err(format!("不認得的 diff 種類：{other}")),
    };
    let output = run_git(root, &args)?;
    // --no-index 有差異時結束碼是 1，不是錯誤
    let is_ok = output.code == Some(0) || (kind == "untracked" && output.code == Some(1));
    if !is_ok {
        return Err(if output.stderr.is_empty() { "git diff 失敗".to_string() } else { output.stderr });
    }
    Ok(truncate_diff(String::from_utf8_lossy(&output.stdout).into_owned()))
}

/// 整理好的並排 diff（見 diffview::Prepared::view_json）＋簽章；diff 原文與配色都沒變就只回 { unchanged: true }。
/// palette：程式碼配色名稱（見 highlight::Palette::from_name），換主題時簽章跟著變，前端才會拿到新顏色
fn diff_answer(DiffSource { diff, path, palette }: DiffSource, known: Option<&str>) -> Value {
    let signature = diff_signature(diff, palette);
    // 先比簽章：整理成並排的列要把兩側整個檔案上色，沒變的時候（大多數的重讀）不必做
    if known == Some(signature.as_str()) {
        return json!({ "unchanged": true });
    }
    let view = prepared_diff(DiffSource { diff, path, palette }, &signature).view_json(diff);
    answer_with_signature(view, signature, None)
}

/// 最近兩份解析好、上好色的 diff：（簽章＋路徑）→ 內容。上色要把兩側整個檔案走一遍（幾千行的檔案要好一陣子），
/// 留著的話，在兩個 diff 分頁之間切換、展開隱藏行都不必重做。只留兩份：一份大檔案的上色結果可以到好幾 MB
const MAX_PREPARED_DIFFS: usize = 2;
static PREPARED_DIFFS: Mutex<Vec<(String, std::sync::Arc<diffview::Prepared>)>> = Mutex::new(Vec::new());

/// signature 是這份 diff 原文加配色的簽章（見 diff_answer）；語法看副檔名，所以路徑也算進去
fn prepared_diff(DiffSource { diff, path, palette }: DiffSource, signature: &str) -> std::sync::Arc<diffview::Prepared> {
    let key = format!("{signature}\n{path}");
    if let Some(found) = PREPARED_DIFFS.lock().ok().and_then(|cache| cache.iter().find(|(saved, _)| *saved == key).map(|(_, prepared)| prepared.clone())) {
        return found;
    }
    // 上色時不佔著鎖
    let prepared = std::sync::Arc::new(diffview::prepare(diff, path, Palette::from_name(palette)));
    if let Ok(mut cache) = PREPARED_DIFFS.lock() {
        if cache.len() >= MAX_PREPARED_DIFFS {
            cache.remove(0);
        }
        cache.push((key, prepared.clone()));
    }
    prepared
}

/// 要畫成並排 diff 的來源：diff 原文、檔案路徑（決定語法）、配色名稱
struct DiffSource<'a> {
    diff: &'a str,
    path: &'a str,
    palette: &'a str,
}

fn fold_answer(DiffSource { diff, path, palette }: DiffSource, id: usize) -> Value {
    prepared_diff(DiffSource { diff, path, palette }, &diff_signature(diff, palette)).fold_json(id)
}

/// diff 原文加配色的簽章：兩個都沒變，畫出來的就一樣
fn diff_signature(diff: &str, palette: &str) -> String {
    signature_of(&format!("{palette}\n{diff}"))
}

/// 工作區的檔案 diff：{ kind: "empty" | "raw" | "rows", … , signature } 或 { unchanged: true }
#[tauri::command]
pub async fn git_diff(dir: String, path: String, kind: String, palette: String, known: Option<String>) -> Result<Value, String> {
    let diff = read_diff(&dir, &path, &kind)?;
    Ok(diff_answer(DiffSource { diff: &diff, path: &path, palette: &palette }, known.as_deref()))
}

/// 展開某一段隱藏行（id 來自 git_diff 回傳的 fold.id）：回傳那一段的列
#[tauri::command]
pub async fn git_diff_fold(dir: String, path: String, kind: String, palette: String, id: usize) -> Result<Value, String> {
    let diff = read_diff(&dir, &path, &kind)?;
    Ok(fold_answer(DiffSource { diff: &diff, path: &path, palette: &palette }, id))
}

// ---- Git Graph：commit 歷史 ----

const LOG_FIELD_SEP: char = '\u{1f}';
const LOG_RECORD_SEP: char = '\u{1e}';
/// 一次最多讀幾筆；大型 repo 由前端分頁往下載
const MAX_LOG_COMMITS: usize = 1000;
/// `git log --format` 的欄位：hash、父 commit、作者、時間（秒）、分支／標籤、標題；用控制字元分隔，標題裡有什麼字元都不會混淆
const LOG_FORMAT: &str = "--format=%H%x1f%P%x1f%an%x1f%at%x1f%D%x1f%s%x1e";

#[derive(Debug, PartialEq)]
struct Commit {
    hash: String,
    parents: Vec<String>,
    author: String,
    time: i64,
    refs: Vec<String>,
    subject: String,
}

fn parse_log(output: &str) -> Vec<Commit> {
    output
        .split(LOG_RECORD_SEP)
        .filter_map(|record| {
            let fields: Vec<&str> = record.trim_start_matches('\n').split(LOG_FIELD_SEP).collect();
            let [hash, parents, author, time, refs, subject] = fields[..] else {
                return None;
            };
            Some(Commit {
                hash: hash.to_string(),
                parents: parents.split_whitespace().map(String::from).collect(),
                author: author.to_string(),
                time: time.parse().unwrap_or(0),
                refs: refs.split(", ").filter(|name| !name.is_empty()).map(String::from).collect(),
                subject: subject.to_string(),
            })
        })
        .collect()
}

/// commit 的 hash 只收 4～40 碼 16 進位，擋掉以「-」開頭被當成 git 選項的字串
fn is_commit_hash(hash: &str) -> bool {
    (4..=40).contains(&hash.len()) && hash.chars().all(|c| c.is_ascii_hexdigit())
}

/// refs 底下最多看幾個檔案；超過（很少見，git 平常會把它們收進 packed-refs）就不快取，免得光是讀它們就比開一次 git 還久
const MAX_FINGERPRINT_REFS: usize = 500;

/// 決定 `git log --branches --remotes --tags HEAD` 結果的東西：HEAD 與每個分支、標籤指到哪裡
/// （HEAD 與 refs/ 底下每個檔案的內容、packed-refs 的大小與修改時間）。
/// worktree／submodule 的 .git 是檔案、不是資料夾：回 None，不快取
fn refs_fingerprint(root: &Path) -> Option<String> {
    let git = root.join(".git");
    if !git.is_dir() {
        return None;
    }
    let head = std::fs::read_to_string(git.join("HEAD")).ok()?;
    let packed = std::fs::metadata(git.join("packed-refs")).ok().map(|metadata| (metadata.len(), metadata.modified().ok()));
    let mut refs: Vec<(PathBuf, String)> = Vec::new();
    let mut folders = vec![git.join("refs")];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(&folder).ok()?.flatten() {
            if entry.file_type().ok()?.is_dir() {
                folders.push(entry.path());
            } else if refs.len() >= MAX_FINGERPRINT_REFS {
                return None;
            } else {
                // 正在被改寫而讀不到的當成空的：下次內容不同，自然會重讀
                refs.push((entry.path(), std::fs::read_to_string(entry.path()).unwrap_or_default()));
            }
        }
    }
    refs.sort();
    Some(signature_of(&format!("{head}\n{packed:?}\n{refs:?}")))
}

/// 要讀哪一段歷史
#[derive(Clone, Copy)]
struct LogRange {
    skip: usize,
    count: usize,
}

/// Graph 工具列的篩選：只看哪幾個分支（完整名稱 refs/heads/…、refs/remotes/…；空的＝全部）、要不要顯示遠端分支
#[derive(serde::Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LogFilter {
    branches: Vec<String>,
    show_remotes: bool,
}

impl Default for LogFilter {
    fn default() -> Self {
        Self { branches: Vec::new(), show_remotes: true }
    }
}

/// 分支的完整名稱：一定以 refs/heads/ 或 refs/remotes/ 開頭（所以不會被當成 git 的選項），
/// 而且不含空白、控制字元與「..」（git 的分支名本來就不能有；有的話是別的東西）
fn is_branch_ref(name: &str) -> bool {
    (name.starts_with("refs/heads/") || name.starts_with("refs/remotes/")) && !name.contains("..") && !name.chars().any(|c| c.is_whitespace() || c.is_control())
}

/// `git log` 要走哪些起點、徽章要不要畫遠端分支。
/// 沒選分支：所有分支、標籤與 HEAD；選了分支：只走選的那幾個（跟 VS Code Git Graph 一樣）。
/// 不顯示遠端分支時，遠端分支不當起點，也不畫它們的徽章
fn log_rev_args(filter: &LogFilter) -> Result<Vec<String>, String> {
    if let Some(bad) = filter.branches.iter().find(|name| !is_branch_ref(name)) {
        return Err(format!("分支名稱不對：{bad}"));
    }
    let hidden: &[&str] = if filter.show_remotes { &[] } else { &["--decorate-refs-exclude=refs/remotes/"] };
    let chosen: Vec<&str> = filter.branches.iter().map(String::as_str).filter(|name| filter.show_remotes || !name.starts_with("refs/remotes/")).collect();
    let starts: Vec<&str> = match (chosen.is_empty(), filter.show_remotes) {
        (false, _) => chosen,
        (true, true) => vec!["--branches", "--remotes", "--tags", "HEAD"],
        (true, false) => vec!["--branches", "--tags", "HEAD"],
    };
    Ok(hidden.iter().chain(&starts).map(|arg| arg.to_string()).collect())
}

/// 每個 repo 最近一次「從頭讀」的 git log：repo → (筆數, refs_fingerprint, 輸出)；滿了就整個清掉
const MAX_CACHED_LOGS: usize = 16;
type CachedLog = (usize, String, String);
static LOG_CACHE: Mutex<Option<HashMap<PathBuf, CachedLog>>> = Mutex::new(None);

fn cached_log(root: &Path, count: usize, fingerprint: &str) -> Option<String> {
    let cache = LOG_CACHE.lock().ok()?;
    cache.as_ref()?.get(root).filter(|(saved_count, saved, _)| *saved_count == count && saved == fingerprint).map(|(_, _, text)| text.clone())
}

fn remember_log(root: &Path, entry: (usize, String, String)) {
    let Ok(mut cache) = LOG_CACHE.lock() else {
        return;
    };
    let logs = cache.get_or_insert_with(HashMap::new);
    if logs.len() >= MAX_CACHED_LOGS && !logs.contains_key(root) {
        logs.clear();
    }
    logs.insert(root.to_path_buf(), entry);
}

/// `git log` 的輸出（見 LOG_FORMAT）。從頭讀的那一種有快取：分支、標籤、HEAD 都沒動就沿用上次的，不必再開 git 走一遍歷史——
/// 幾萬個 commit 的 repo 走一遍要一秒上下，而 Graph 開著時工作區每有檔案變動、每隔一陣子都會來問。
/// 往下載入更多（skip > 0）是使用者捲動才會發生，不快取
fn read_log(root: &Path, range: LogRange, rev_args: &[String]) -> Result<String, String> {
    // 先算 fingerprint 再讀：中途分支動了，頂多是下次發現不一樣再讀一次。篩選條件也算進去：換了篩選就不是同一份輸出
    let fingerprint = if range.skip == 0 { refs_fingerprint(root).map(|refs| signature_of(&format!("{refs}\n{rev_args:?}"))) } else { None };
    if let Some(text) = fingerprint.as_deref().and_then(|saved| cached_log(root, range.count, saved)) {
        return Ok(text);
    }
    let text = run_log(root, range, rev_args)?;
    if let Some(fingerprint) = fingerprint {
        remember_log(root, (range.count, fingerprint, text.clone()));
    }
    Ok(text)
}

fn run_log(root: &Path, LogRange { skip, count }: LogRange, rev_args: &[String]) -> Result<String, String> {
    let skip_arg = format!("--skip={skip}");
    let max_arg = format!("--max-count={count}");
    let options = ["log", "--topo-order", "--decorate=full", &skip_arg, &max_arg, LOG_FORMAT];
    let args: Vec<&str> = options.into_iter().chain(rev_args.iter().map(String::as_str)).collect();
    let output = run_git(root, &args)?;
    // 還沒有任何 commit 的新 repo（HEAD 不存在）：當作空歷史，不算錯
    let is_empty_repo = output.code != Some(0) && (output.stderr.contains("does not have any commits") || output.stderr.contains("unknown revision"));
    if output.code != Some(0) && !is_empty_repo {
        return Err(if output.stderr.is_empty() { "git log 失敗".to_string() } else { output.stderr });
    }
    Ok(if is_empty_repo { String::new() } else { String::from_utf8_lossy(&output.stdout).into_owned() })
}

/// 回傳 { commits: [{ hash, parents, author, time, refs, subject }], rows, lanes, signature }：
/// 由新到舊（拓樸順序，父 commit 一定在子 commit 後面），包含分支、遠端分支、標籤與 HEAD（不含 stash）；
/// skip／limit 給前端分頁。rows 是圖譜線的排版（見 graph.rs），lanes 是排完之後各線等待的 commit——
/// 載入下一頁時由前端原樣帶回來，就能接著排。known 是上次的簽章，沒變就只回 { unchanged: true }。
/// filter 是 Graph 工具列的分支篩選（見 LogFilter）；沒給＝全部分支、包含遠端
#[tauri::command]
pub async fn git_log(dir: String, skip: usize, limit: usize, lanes: Option<graph::Lanes>, known: Option<String>, filter: Option<LogFilter>) -> Result<Value, String> {
    let root = repo_root(&dir)?;
    let rev_args = log_rev_args(&filter.unwrap_or_default())?;
    let text = read_log(&root, LogRange { skip, count: limit.clamp(1, MAX_LOG_COMMITS) }, &rev_args)?;
    let signature = signature_of(&text);
    // 沒變就不必排版、也不必把整批 commit 再傳一次
    if known.as_deref() == Some(signature.as_str()) {
        return Ok(json!({ "unchanged": true }));
    }
    let commits = parse_log(&text);
    let pairs: Vec<(String, Vec<String>)> = commits.iter().map(|c| (c.hash.clone(), c.parents.clone())).collect();
    let (rows, lanes_after) = graph::layout_graph(&pairs, lanes.unwrap_or_default());
    let width = rows.iter().map(|row| row.width).max().unwrap_or(1);
    Ok(json!({
        "commits": commits.iter().map(|c| json!({ "hash": c.hash, "parents": c.parents, "author": c.author, "time": c.time, "refs": c.refs, "subject": c.subject })).collect::<Vec<_>>(),
        "rows": rows.iter().map(|r| json!({ "index": r.index, "hasAbove": r.has_above, "merges": r.merges, "passing": r.passing, "links": r.links, "width": r.width })).collect::<Vec<_>>(),
        "lanes": lanes_after,
        "width": width,
        "signature": signature,
    }))
}

/// `git for-each-ref --format=%(refname)` 的輸出 → 分支的完整名稱；遠端的 HEAD 指標（refs/remotes/origin/HEAD）不是分支，不列
fn parse_branch_refs(output: &str) -> Vec<String> {
    output.lines().map(str::trim).filter(|name| !name.is_empty() && !name.ends_with("/HEAD")).map(String::from).collect()
}

/// Graph 工具列的分支選單：本機與遠端分支的完整名稱（refs/heads/…、refs/remotes/…），本機在前
#[tauri::command]
pub async fn git_branches(dir: String) -> Result<Vec<String>, String> {
    let root = repo_root(&dir)?;
    Ok(parse_branch_refs(&run_git_ok(&root, &["for-each-ref", "--format=%(refname)", "refs/heads", "refs/remotes"])?))
}

/// 從 `git show --raw -z --no-renames` 的輸出挑出每個檔案的（狀態, 路徑）：
/// 每個檔案是「:舊模式 新模式 舊 hash 新 hash 狀態」接一筆路徑，以 NUL 分隔；其他的項目（同一次輸出裡的 numstat）略過
fn parse_raw_status(output: &str) -> Vec<(String, String)> {
    let mut parts = output.split('\0').map(|part| part.trim_start_matches('\n'));
    std::iter::from_fn(|| {
        let header = parts.by_ref().find(|part| part.starts_with(':'))?;
        let path = parts.next()?;
        Some((header.rsplit(' ').next().unwrap_or_default().to_string(), path.to_string()))
    })
    .collect()
}

/// 合併 commit 只跟第一個父 commit 比（-m --first-parent），跟 VS Code Git Graph 的預設一樣
const SHOW_BASE: [&str; 5] = ["show", "--format=", "--no-color", "--no-renames", "-m"];

/// 完整的 commit 訊息（標題＋內文）；清單只帶標題，點開某個 commit 才讀
#[tauri::command]
pub async fn git_commit_message(dir: String, hash: String) -> Result<String, String> {
    if !is_commit_hash(&hash) {
        return Err(format!("commit 格式不對：{hash}"));
    }
    let root = repo_root(&dir)?;
    run_git_ok(&root, &["show", "-s", "--format=%B", &hash]).map(|message| message.trim().to_string())
}

/// numstat -z（--no-renames）：「新增\t刪除\t路徑\0」；二進位檔的數字是「-」，回 None（純計算）。
/// 不是這個樣子的項目（同一次輸出裡 --raw 的狀態與路徑）略過
fn parse_numstat(output: &str) -> std::collections::HashMap<String, (Option<u64>, Option<u64>)> {
    output
        .split('\0')
        .filter_map(|entry| {
            let mut fields = entry.trim_start_matches('\n').splitn(3, '\t');
            let added = fields.next()?.parse().ok();
            let removed = fields.next()?.parse().ok();
            let path = fields.next().filter(|path| !path.is_empty())?;
            Some((path.to_string(), (added, removed)))
        })
        .collect()
}

/// 這個 commit 改了哪些檔案：[{ status, path, added, removed }]（二進位檔的 added／removed 是 null）
#[tauri::command]
pub async fn git_commit_files(dir: String, hash: String) -> Result<Value, String> {
    if !is_commit_hash(&hash) {
        return Err(format!("commit 格式不對：{hash}"));
    }
    let root = repo_root(&dir)?;
    // 狀態（--raw）與行數（--numstat）一個 git 程序一起拿：輸出先是每個檔案的狀態，接著是每個檔案的行數
    let args: Vec<&str> = SHOW_BASE.iter().copied().chain(["--first-parent", "--raw", "--numstat", "-z", &hash]).collect();
    let output = run_git_ok(&root, &args)?;
    let stats = parse_numstat(&output);
    let files: Vec<Value> = parse_raw_status(&output)
        .into_iter()
        .map(|(status, path)| {
            let (added, removed) = stats.get(&path).copied().unwrap_or((None, None));
            json!({ "status": status, "path": path, "added": added, "removed": removed })
        })
        .collect();
    Ok(json!(files))
}

const INFO_FORMAT: &str = "--format=%an%x1f%ae%x1f%cn%x1f%ce%x1f%at%x1f%B";

/// 展開 commit 詳情用（純計算）：作者、提交者（名字＋email）、作者時間、完整訊息
fn parse_commit_info(output: &str) -> Option<Value> {
    let fields: Vec<&str> = output.splitn(6, LOG_FIELD_SEP).collect();
    let [author_name, author_email, committer_name, committer_email, time, message] = fields[..] else {
        return None;
    };
    Some(json!({
        "authorName": author_name,
        "authorEmail": author_email,
        "committerName": committer_name,
        "committerEmail": committer_email,
        "time": time.trim().parse::<i64>().unwrap_or(0),
        "message": message.trim(),
    }))
}

/// 圖譜點開 commit 時的詳情
#[tauri::command]
pub async fn git_commit_info(dir: String, hash: String) -> Result<Value, String> {
    if !is_commit_hash(&hash) {
        return Err(format!("commit 格式不對：{hash}"));
    }
    let root = repo_root(&dir)?;
    let output = run_git_ok(&root, &["show", "-s", INFO_FORMAT, &hash])?;
    parse_commit_info(&output).ok_or_else(|| "讀不懂 commit 資訊".to_string())
}

/// 還沒提交的行在 blame 裡的 hash
const UNCOMMITTED_HASH: &str = "0000000000000000000000000000000000000000";

/// git blame --porcelain → { commits: [{ hash, author, time, summary, isUncommitted }], lines: [commits 的索引] }（純計算）。
/// 每行先有一行「hash 原行號 新行號 [行數]」，同一個 commit 第一次出現時接著 author、summary…，最後是 Tab 開頭的內容
fn parse_blame(output: &str) -> Value {
    struct Entry {
        hash: String,
        author: String,
        time: i64,
        summary: String,
    }
    let mut commits: Vec<Entry> = Vec::new();
    let mut lines: Vec<usize> = Vec::new();
    let mut current: Option<usize> = None;
    for line in output.lines() {
        if line.starts_with('\t') {
            if let Some(index) = current {
                lines.push(index);
            }
            continue;
        }
        let (key, value) = line.split_once(' ').unwrap_or((line, ""));
        if key.len() == 40 && key.chars().all(|c| c.is_ascii_hexdigit()) {
            let index = commits.iter().position(|entry| entry.hash == key).unwrap_or_else(|| {
                commits.push(Entry { hash: key.to_string(), author: String::new(), time: 0, summary: String::new() });
                commits.len() - 1
            });
            current = Some(index);
            continue;
        }
        let Some(entry) = current.map(|index| &mut commits[index]) else { continue };
        match key {
            "author" => entry.author = value.to_string(),
            "author-time" => entry.time = value.parse().unwrap_or(0),
            "summary" => entry.summary = value.to_string(),
            _ => {}
        }
    }
    let commits: Vec<Value> = commits
        .iter()
        .map(|entry| {
            json!({
                "hash": entry.hash,
                "author": entry.author,
                "time": entry.time,
                "summary": entry.summary,
                "isUncommitted": entry.hash == UNCOMMITTED_HASH,
            })
        })
        .collect();
    json!({ "commits": commits, "lines": lines })
}

/// blame 的版本代號：暫存區
const INDEX_REV: &str = ":";

/// blame 要看的版本：HEAD、暫存區（":"），或 commit hash（可加一個 ^ 表示上一版）。擋掉其他字串，免得被當成 git 選項
fn is_safe_blame_rev(rev: &str) -> bool {
    let base = rev.strip_suffix('^').unwrap_or(rev);
    rev == INDEX_REV || base == "HEAD" || ((4..=64).contains(&base.len()) && base.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// 暫存區版本的 blame：把暫存區的內容從標準輸入餵給 `git blame --contents -`，從 HEAD 往回追（暫存但還沒提交的行算「尚未提交」）
fn blame_index(dir: &Path, path: &str) -> Result<String, String> {
    use std::io::Write;
    use std::process::Stdio;
    let staged = run_git(dir, &["show", &format!("{INDEX_REV}{path}")])?;
    if staged.code != Some(0) {
        return Err(if staged.stderr.is_empty() { "讀不到暫存區的內容".to_string() } else { staged.stderr });
    }
    let mut child = git_command(dir)
        .args(["blame", "--porcelain", "--contents", "-", "--", path])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("執行 git 失敗：{e}"))?;
    let mut stdin = child.stdin.take().ok_or("無法寫入 git")?;
    // 另開執行緒寫入：檔案大時 git 會邊讀邊輸出，同一條執行緒先寫完再讀會互相等住
    let writer = std::thread::spawn(move || stdin.write_all(&staged.stdout));
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    let _ = writer.join();
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(if stderr.is_empty() { "git blame 失敗".to_string() } else { stderr });
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// 檔案每一行最後是誰、哪個 commit 改的；path 相對於 dir。
/// rev 沒給＝工作區（含還沒提交的修改）；其他見 is_safe_blame_rev（diff 檢視的左右兩側用）。
/// 大檔案 blame 可能要一兩秒，放到 blocking 執行緒
#[tauri::command]
pub async fn git_blame(dir: String, path: String, rev: Option<String>) -> Result<Value, String> {
    if !is_safe_relative_path(&path) {
        return Err(format!("路徑不合法：{path}"));
    }
    if let Some(rev) = rev.as_deref().filter(|rev| !is_safe_blame_rev(rev)) {
        return Err(format!("版本不合法：{rev}"));
    }
    tauri::async_runtime::spawn_blocking(move || {
        let dir = Path::new(&dir);
        let output = match rev.as_deref() {
            None => run_git_ok(dir, &["blame", "--porcelain", "--", &path]),
            Some(INDEX_REV) => blame_index(dir, &path),
            Some(rev) => run_git_ok(dir, &["blame", "--porcelain", rev, "--", &path]),
        }?;
        Ok(parse_blame(&output))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod blame_tests {
    use super::{is_safe_blame_rev, parse_blame};

    #[test]
    fn blame_rev_accepts_only_known_shapes() {
        for rev in ["HEAD", "HEAD^", ":", "4c0e490", "4c0e490^", &"a".repeat(40)] {
            assert!(is_safe_blame_rev(rev), "{rev}");
        }
        for rev in ["", "--output=x", "abc", "4c0e490^^", "main", "4c0e490~1", ":src/a.rs"] {
            assert!(!is_safe_blame_rev(rev), "{rev}");
        }
    }

    #[test]
    fn blame_maps_each_line_to_its_commit() {
        let a = "a".repeat(40);
        let zero = "0".repeat(40);
        let output = format!(
            "{a} 1 1 2\nauthor Ann\nauthor-time 1700000000\nsummary feat: x\nfilename f.rs\n\tline one\n{a} 2 2\n\tline two\n{zero} 3 3 1\nauthor Not Committed Yet\nauthor-time 1800000000\nsummary Version of f.rs from f.rs\nfilename f.rs\n\tnew line\n"
        );
        let blame = parse_blame(&output);
        assert_eq!(blame["lines"], serde_json::json!([0, 0, 1]));
        assert_eq!(blame["commits"][0]["author"], "Ann");
        assert_eq!(blame["commits"][0]["summary"], "feat: x");
        assert_eq!(blame["commits"][0]["isUncommitted"], false);
        assert_eq!(blame["commits"][1]["isUncommitted"], true);
    }
}

#[cfg(test)]
mod commit_detail_tests {
    use super::{parse_commit_info, parse_numstat};

    #[test]
    fn numstat_counts_lines_and_marks_binary_files() {
        let stats = parse_numstat("3\t1\tsrc/a.rs\0-\t-\timg.png\0\n0\t5\tdocs/b c.md\0");
        assert_eq!(stats["src/a.rs"], (Some(3), Some(1)));
        assert_eq!(stats["img.png"], (None, None));
        assert_eq!(stats["docs/b c.md"], (Some(0), Some(5)));
    }

    #[test]
    fn commit_info_keeps_the_whole_message() {
        let info = parse_commit_info("Ann\x1fann@x.io\x1fBob\x1fbob@x.io\x1f1700000000\x1ffeat: a\n\nbody\x1fwith sep\n").unwrap();
        assert_eq!(info["authorEmail"], "ann@x.io");
        assert_eq!(info["committerName"], "Bob");
        assert_eq!(info["time"], 1700000000);
        assert_eq!(info["message"], "feat: a\n\nbody\x1fwith sep");
        assert!(parse_commit_info("broken").is_none());
    }
}

/// 讀 commit 裡單一檔案的 diff 原文（整個檔案當 context）
fn read_commit_diff(dir: &str, hash: &str, path: &str) -> Result<String, String> {
    if !is_commit_hash(hash) {
        return Err(format!("commit 格式不對：{hash}"));
    }
    if !is_safe_relative_path(path) {
        return Err(format!("路徑不合法：{path}"));
    }
    let root = repo_root(dir)?;
    let args: Vec<&str> = SHOW_BASE.iter().copied().chain(["--first-parent", FULL_FILE_CONTEXT, hash, "--", path]).collect();
    Ok(truncate_diff(run_git_ok(&root, &args)?))
}

/// 這個 commit 裡單一檔案的並排 diff（格式同 git_diff）
#[tauri::command]
pub async fn git_commit_diff(dir: String, hash: String, path: String, palette: String, known: Option<String>) -> Result<Value, String> {
    let diff = read_commit_diff(&dir, &hash, &path)?;
    Ok(diff_answer(DiffSource { diff: &diff, path: &path, palette: &palette }, known.as_deref()))
}

/// 展開 commit diff 裡某一段隱藏行
#[tauri::command]
pub async fn git_commit_diff_fold(dir: String, hash: String, path: String, palette: String, id: usize) -> Result<Value, String> {
    let diff = read_commit_diff(&dir, &hash, &path)?;
    Ok(fold_answer(DiffSource { diff: &diff, path: &path, palette: &palette }, id))
}

// ---- 檔案監看：有變動才通知前端，取代每隔幾秒輪詢 ----

/// 開始監看這個資料夾所在的 repo；變動安靜下來後向前端發出 `git-changed` 事件（內容是呼叫時給的 dir）。
/// 重複呼叫沒有副作用（前端隔一陣子會再叫一次，確認監看沒有失效）；失敗（系統不給監看、資料夾太多…）時前端維持原本的輪詢
#[tauri::command]
pub async fn git_watch(app: tauri::AppHandle, dir: String) -> Result<(), String> {
    use tauri::Emitter;
    let root = repo_root(&dir)?;
    // 同一個 repo 可能從不同資料夾（例如工作樹、子資料夾）被要求監看；監看本身只建一次，
    // 所以把每個資料夾都登記起來，變動時對每一個都發事件（前端是拿事件內容跟自己看的 dir 比對）
    if let Ok(mut all) = WATCH_DIRS.lock() {
        let dirs = all.entry(root.clone()).or_default();
        if !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    let emit_all = |app: &tauri::AppHandle, event: &str, dirs: &[String]| {
        dirs.iter().for_each(|dir| {
            let _ = app.emit(event, dir);
        });
    };
    let dirs_of = |root: &Path| WATCH_DIRS.lock().ok().and_then(|all| all.get(root).cloned()).unwrap_or_default();
    let forget_dirs = |root: &Path| WATCH_DIRS.lock().ok().and_then(|mut all| all.remove(root)).unwrap_or_default();
    let (change_app, change_root) = (app.clone(), root.clone());
    let (lost_app, lost_root) = (app.clone(), root.clone());
    let started = watch::start(watch::Watch {
        root: &root,
        on_change: move || emit_all(&change_app, "git-changed", &dirs_of(&change_root)),
        // repo 被刪掉或重建：內容也變了，請前端馬上重讀（重讀時會重新要求監看）
        on_lost: move || {
            let lost = forget_dirs(&lost_root);
            emit_all(&lost_app, "git-watch-lost", &lost);
            emit_all(&lost_app, "git-changed", &lost);
        },
    })?;
    // 監看數有上限：被擠掉的 repo 不再有事件，要告訴前端改回輪詢，不然它會一直以為有在監看
    if let Some(evicted) = started.evicted {
        emit_all(&app, "git-watch-lost", &forget_dirs(&evicted));
    }
    if started.is_renewed {
        emit_all(&app, "git-changed", &dirs_of(&root));
    }
    Ok(())
}

/// repo 根目錄 → 要求監看它的資料夾們
static WATCH_DIRS: std::sync::Mutex<std::collections::BTreeMap<std::path::PathBuf, Vec<String>>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

// ---- 寫入：只開這幾個固定動作（暫存、取消暫存、提交、捨棄），不提供任意 git 指令 ----

/// 一次最多帶幾個路徑給 git，免得很多檔案時超過 Windows 的命令列長度上限
const PATHS_PER_COMMAND: usize = 100;

fn checked_paths(paths: &[String]) -> Result<(), String> {
    match paths.iter().find(|path| !is_safe_relative_path(path)) {
        Some(path) => Err(format!("路徑不合法：{path}")),
        None => Ok(()),
    }
}

/// 對每一批路徑跑一次 `git <前綴> -- <路徑…>`
fn run_git_on_paths(root: &Path, prefix: &[&str], paths: &[String]) -> Result<(), String> {
    paths.chunks(PATHS_PER_COMMAND).try_for_each(|chunk| {
        let args: Vec<&str> = prefix.iter().copied().chain(["--"]).chain(chunk.iter().map(String::as_str)).collect();
        run_git_ok(root, &args).map(|_| ())
    })
}

// ---- 跟遠端同步與切換：pull、push、checkout ----

/// 連遠端的 git（pull、push）：不要讓 git 在背景等帳號密碼輸入（沒有終端機可以打，會一直卡著），要驗證就直接失敗、把原因帶回來
fn run_git_remote(root: &Path, args: &[&str]) -> Result<String, String> {
    let output = git_command(root).env("GIT_TERMINAL_PROMPT", "0").args(args).output().map_err(|e| format!("執行 git 失敗：{e}"))?;
    let text = [String::from_utf8_lossy(&output.stdout).trim().to_string(), String::from_utf8_lossy(&output.stderr).trim().to_string()]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    if output.status.success() {
        Ok(text)
    } else {
        Err(if text.is_empty() { "git 執行失敗".to_string() } else { text })
    }
}

/// 拉下遠端的更新（照使用者自己的 git 設定合併或 rebase）
#[tauri::command]
pub async fn git_pull(dir: String) -> Result<String, String> {
    let root = repo_root(&dir)?;
    tauri::async_runtime::spawn_blocking(move || run_git_remote(&root, &["pull", "--no-edit"])).await.map_err(|e| e.to_string())?
}

/// 從所有遠端抓下新的 commit 與分支，並清掉遠端已經刪掉的分支（--prune）；不動工作區與本機分支
#[tauri::command]
pub async fn git_fetch(dir: String) -> Result<String, String> {
    let root = repo_root(&dir)?;
    tauri::async_runtime::spawn_blocking(move || run_git_remote(&root, &["fetch", "--all", "--prune"])).await.map_err(|e| e.to_string())?
}

/// 推上遠端；這個分支還沒有對應的遠端分支時，推到 origin 的同名分支並設成上游
#[tauri::command]
pub async fn git_push(dir: String) -> Result<String, String> {
    let root = repo_root(&dir)?;
    tauri::async_runtime::spawn_blocking(move || {
        let has_upstream = run_git(&root, &["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"]).is_ok_and(|output| output.code == Some(0));
        if has_upstream {
            return run_git_remote(&root, &["push"]);
        }
        let branch = run_git_ok(&root, &["symbolic-ref", "--short", "HEAD"]).map_err(|_| "現在不在任何分支上（detached HEAD），沒有東西可以推".to_string())?;
        run_git_remote(&root, &["push", "-u", "origin", branch.trim()])
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 切換到某個分支或 commit。target 只收分支名、遠端分支（origin/x）、標籤或 commit hash 會用到的字元，
/// 而且不能以 - 開頭（免得被當成 git 的參數）
fn is_safe_ref(target: &str) -> bool {
    !target.is_empty()
        && !target.starts_with('-')
        && !target.contains("..")
        && target.chars().all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c))
}

/// 遠端分支（origin/feature）切過去時，建立同名的本機分支並追蹤它；本機已經有同名分支就直接切過去
fn checkout_args(target: &str, remotes: &[String], local_branches: &[String]) -> Vec<String> {
    let remote_branch = remotes.iter().find_map(|remote| target.strip_prefix(&format!("{remote}/")));
    match remote_branch {
        Some(branch) if !local_branches.iter().any(|local| local == branch) => vec!["checkout".into(), "--track".into(), target.into()],
        Some(branch) => vec!["checkout".into(), branch.into()],
        None => vec!["checkout".into(), target.into()],
    }
}

#[tauri::command]
pub async fn git_checkout(dir: String, target: String) -> Result<String, String> {
    if !is_safe_ref(&target) {
        return Err(format!("不能切換到「{target}」"));
    }
    let root = repo_root(&dir)?;
    let lines = |args: &[&str]| run_git_ok(&root, args).map(|text| text.lines().map(str::to_string).collect::<Vec<_>>()).unwrap_or_default();
    let args = checkout_args(&target, &lines(&["remote"]), &lines(&["branch", "--format=%(refname:short)"]));
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let output = run_git(&root, &args)?;
    // git checkout 的成功訊息也印在標準錯誤（Switched to branch…）
    if output.code == Some(0) {
        return Ok(output.stderr);
    }
    Err(if output.stderr.is_empty() { "切換失敗".to_string() } else { output.stderr })
}

/// 本機分支改名（git branch -m）；遠端分支不動，它的追蹤設定 git 會跟著搬到新名字
#[tauri::command]
pub async fn git_rename_branch(dir: String, from: String, to: String) -> Result<(), String> {
    if !is_safe_ref(&from) || !is_safe_ref(&to) {
        return Err(format!("分支名稱只能用英數字和 / . _ -，也不能以 - 開頭：{to}"));
    }
    let root = repo_root(&dir)?;
    let is_local = run_git(&root, &["show-ref", "--verify", "--quiet", &format!("refs/heads/{from}")]).is_ok_and(|output| output.code == Some(0));
    if !is_local {
        return Err(format!("「{from}」不是本機分支，不能改名"));
    }
    let output = run_git(&root, &["branch", "-m", &from, &to])?;
    if output.code == Some(0) {
        return Ok(());
    }
    if output.stderr.contains("already exists") {
        return Err(format!("已經有叫「{to}」的分支了，換個名字"));
    }
    Err(if output.stderr.is_empty() { "改名失敗".to_string() } else { output.stderr.trim().to_string() })
}

/// 加進暫存區（含新檔案與刪除）
#[tauri::command]
pub async fn git_stage(dir: String, paths: Vec<String>) -> Result<(), String> {
    checked_paths(&paths)?;
    run_git_on_paths(&repo_root(&dir)?, &["add", "-A"], &paths)
}

/// 從暫存區移出；檔案內容不變。還沒有任何 commit 時沒有 HEAD 可以還原，改成直接從索引移除
#[tauri::command]
pub async fn git_unstage(dir: String, paths: Vec<String>) -> Result<(), String> {
    checked_paths(&paths)?;
    let root = repo_root(&dir)?;
    let has_head = run_git(&root, &["rev-parse", "--verify", "-q", "HEAD"])?.code == Some(0);
    let prefix: &[&str] = if has_head { &["restore", "--staged"] } else { &["rm", "--cached", "-r", "-q", "--ignore-unmatch"] };
    run_git_on_paths(&root, prefix, &paths)
}

/// 提交暫存區。訊息不能是空的；沒有暫存的內容 git 自己會拒絕。專案的 pre-commit 等 hook 照常執行，失敗時把 git 的訊息帶回去
#[tauri::command]
pub async fn git_commit(dir: String, message: String) -> Result<String, String> {
    if message.trim().is_empty() {
        return Err("提交訊息不能是空的".to_string());
    }
    let root = repo_root(&dir)?;
    let output = run_git(&root, &["commit", "-m", &message])?;
    if output.code == Some(0) {
        return Ok(String::from_utf8_lossy(&output.stdout).lines().next().unwrap_or("").to_string());
    }
    // git commit 把大部分失敗原因印在標準輸出（例如「nothing to commit」），標準錯誤常是空的
    let detail = [String::from_utf8_lossy(&output.stdout).trim().to_string(), output.stderr].join("\n");
    Err(detail.trim().to_string())
}

/// 捨棄前的備份最多留幾份
const MAX_DISCARD_BACKUPS: usize = 30;
/// 同一毫秒內連續捨棄好幾個檔案時，靠這個序號避免備份檔重名
static BACKUP_COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn discard_backup_dir() -> Result<PathBuf, String> {
    crate::platform::app_dir().map(|dir| dir.join("discarded-changes")).ok_or_else(|| "找不到小程式資料夾".to_string())
}

/// 備份檔名只收英數、「-」「_」「.」並以 .patch 結尾，擋掉路徑字元
fn is_backup_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 80
        && id.ends_with(".patch")
        && !id.contains("..")
        && id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// 只留最新的 max 份（檔名開頭是時間，排序後前面的最舊）
fn prune_backups(dir: &Path, max: usize) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut names: Vec<String> = entries.flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| is_backup_id(n)).collect();
    names.sort();
    let excess = names.len().saturating_sub(max);
    names.iter().take(excess).for_each(|name| {
        let _ = std::fs::remove_file(dir.join(name));
    });
}

/// 把「這個檔案工作區對暫存區的差異」（即將被捨棄的內容）存成 patch，回傳備份檔名；沒有差異回 None
fn save_discard_backup(root: &Path, path: &str, backup_dir: &Path) -> Result<Option<String>, String> {
    let output = run_git(root, &["diff", "--binary", "--no-color", "--", path])?;
    if output.code != Some(0) || output.stdout.is_empty() {
        return Ok(None);
    }
    std::fs::create_dir_all(backup_dir).map_err(|e| format!("無法建立備份資料夾：{e}"))?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let id = format!("{stamp}-{}.patch", BACKUP_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    std::fs::write(backup_dir.join(&id), &output.stdout).map_err(|e| format!("無法寫入備份：{e}"))?;
    prune_backups(backup_dir, MAX_DISCARD_BACKUPS);
    Ok(Some(id))
}

/// 已追蹤的檔案：先備份再還原成暫存區（沒暫存過就是 HEAD）的內容。備份失敗就不捨棄，免得變更真的找不回來
fn discard_tracked(root: &Path, path: &str, backup_dir: &Path) -> Result<Option<String>, String> {
    let backup = save_discard_backup(root, path, backup_dir)?;
    run_git_on_paths(root, &["restore", "--worktree"], &[path.to_string()])?;
    Ok(backup)
}

/// 捨棄工作區的變更：已追蹤的檔案先存 patch 備份再還原；未追蹤的新檔案移到資源回收筒（不是永久刪除）。
/// 回傳 { backup }：備份檔名（可交給 git_restore_discarded 復原），沒有備份時是 null。呼叫前由前端二次確認
#[tauri::command]
pub async fn git_discard(dir: String, path: String, kind: String) -> Result<Value, String> {
    if !is_safe_relative_path(&path) {
        return Err(format!("路徑不合法：{path}"));
    }
    let root = repo_root(&dir)?;
    match kind.as_str() {
        "tracked" => Ok(json!({ "backup": discard_tracked(&root, &path, &discard_backup_dir()?)? })),
        "untracked" => {
            trash::delete(root.join(&path)).map_err(|e| format!("移到資源回收筒失敗：{e}"))?;
            Ok(json!({ "backup": null }))
        }
        other => Err(format!("不認得的捨棄種類：{other}")),
    }
}

/// 把捨棄前的備份套回去；檔案之後又被改過導致套不上時，git 會回錯誤，備份仍保留
fn restore_backup(root: &Path, id: &str, backup_dir: &Path) -> Result<(), String> {
    if !is_backup_id(id) {
        return Err(format!("備份編號格式不對：{id}"));
    }
    let patch = backup_dir.join(id);
    let patch_arg = patch.to_string_lossy().into_owned();
    run_git_ok(root, &["apply", "--whitespace=nowarn", &patch_arg]).map_err(|e| format!("無法復原（檔案之後又被改過？）：{e}"))?;
    let _ = std::fs::remove_file(patch);
    Ok(())
}

/// 復原剛捨棄的變更
#[tauri::command]
pub async fn git_restore_discarded(dir: String, backup: String) -> Result<(), String> {
    restore_backup(&repo_root(&dir)?, &backup, &discard_backup_dir()?)
}

// ---- 在 VS Code 開啟 ----

/// 路徑編成 URL 用的：保留英數與 - _ . ~ / :，其餘（中文、空白…）逐位元組轉成 %XX
fn percent_encode_path(path: &str) -> String {
    path.bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' | b':' => (byte as char).to_string(),
            other => format!("%{other:02X}"),
        })
        .collect()
}

/// vscode://file/<路徑>（Insiders 是 vscode-insiders）；Windows 的磁碟機路徑變成 C:/…，Mac／Linux 去掉開頭的 /
fn editor_url(scheme: &str, path: &Path) -> String {
    let normalized = path.to_string_lossy().replace('\\', "/");
    format!("{scheme}://file/{}", percent_encode_path(normalized.trim_start_matches('/')))
}

/// 請作業系統用預設程式開啟網址
pub(crate) fn open_url(url: &str) -> Result<(), String> {
    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt;
        // rundll32 不經 shell，網址裡有 & 之類的字元也安全
        let mut command = Command::new("rundll32");
        command.args(["url.dll,FileProtocolHandler", url]).creation_flags(CREATE_NO_WINDOW);
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = Command::new("open");
        command.arg(url);
        command
    };
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let mut command = {
        let mut command = Command::new("xdg-open");
        command.arg(url);
        command
    };
    command.spawn().map(|_| ()).map_err(|e| format!("無法開啟：{e}"))
}

/// editor：'vscode' 或 'vscode-insiders'；path 是 repo 內的相對路徑，檔案要存在
#[tauri::command]
pub async fn git_open_in_editor(dir: String, path: String, editor: String) -> Result<(), String> {
    if !matches!(editor.as_str(), "vscode" | "vscode-insiders") {
        return Err(format!("不認得的編輯器：{editor}"));
    }
    if !is_safe_relative_path(&path) {
        return Err(format!("路徑不合法：{path}"));
    }
    let full = repo_root(&dir)?.join(&path);
    if !full.exists() {
        return Err(format!("檔案不存在（可能已被刪除）：{path}"));
    }
    open_url(&editor_url(&editor, &full))
}

// ---- 請 Claude 產生提交訊息 ----

/// 送給 Claude 的 diff 上限；超過就截斷（訊息只需要看出做了什麼，不需要整份）
const MAX_PROMPT_DIFF_BYTES: usize = 60_000;
/// 等 Claude 回答最久多久
const CLAUDE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);
const CLAUDE_POLL: std::time::Duration = std::time::Duration::from_millis(100);
/// 參考最近幾則 commit 的標題，讓新訊息的語言與風格跟專案一致
const RECENT_SUBJECTS: &str = "-n10";
/// -p：印出回答就結束；不存對話（不會出現在「最近」清單）；不載入 skill。
/// 沒有開放工具，Claude 只能根據我們給的文字回答，不會動到專案
const CLAUDE_ARGS: [&str; 5] = ["-p", "--no-session-persistence", "--disable-slash-commands", "--model", "haiku"];

/// 沒有超過上限就原樣回傳；超過就在字元邊界截斷
fn cut_at_char_boundary(text: &str, max_bytes: usize) -> &str {
    if text.len() <= max_bytes {
        return text;
    }
    let cut = (0..=max_bytes).rev().find(|&i| text.is_char_boundary(i)).unwrap_or(0);
    &text[..cut]
}

fn build_commit_prompt(recent_subjects: &str, diff_stat: &str, diff: &str) -> String {
    format!(
        "你是資深工程師。根據下面「已暫存」的 git 變更，寫一則 commit 訊息。\n\
         規則：\n\
         - 第一行是摘要，用繁體中文，50 字以內，說明「做了什麼」，結尾不加句號\n\
         - 變更很多或需要交代原因時，空一行後用「- 」條列 2～4 點重點；小變更只要第一行\n\
         - 只輸出訊息本身：不要前言、不要 markdown 程式碼框、不要引號\n\
         - 風格參考這個專案最近的 commit 標題：\n{recent_subjects}\n\n\
         ===== 變更統計 =====\n{diff_stat}\n\n===== 變更內容 =====\n{diff}\n"
    )
}

/// Claude 有時會把答案包在 ``` 裡或前後多空行；去掉再回傳
fn clean_commit_message(output: &str) -> String {
    let text = output.trim();
    let unfenced = text
        .strip_prefix("```")
        .and_then(|rest| rest.split_once('\n').map(|(_, body)| body))
        .and_then(|body| body.trim_end().strip_suffix("```"))
        .unwrap_or(text);
    unfenced.trim().to_string()
}

#[cfg(windows)]
fn claude_command() -> Command {
    // claude 在 Windows 是 npm 的 .cmd，要經 cmd 才找得到
    use std::os::windows::process::CommandExt;
    let mut command = Command::new("cmd");
    command.args(["/C", "claude"]).creation_flags(CREATE_NO_WINDOW);
    command
}

#[cfg(not(windows))]
fn claude_command() -> Command {
    // 從 Finder 開的 App 沒有使用者的 PATH（nvm、homebrew…），借登入 shell 的 PATH 來找 claude
    let shell = std::env::var("SHELL").unwrap_or_else(|_| "/bin/zsh".to_string());
    let mut command = Command::new(shell);
    command.args(["-lc", "claude \"$@\"", "claude"]);
    command
}

/// 結束 claude：Windows 上實際跑的是 `cmd /C claude`，只殺 cmd 的話 claude 會殘留，所以連子程序一起結束
fn kill_tree(child: &mut std::process::Child) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill").args(["/T", "/F", "/PID", &child.id().to_string()]).creation_flags(CREATE_NO_WINDOW).output();
    }
    let _ = child.kill();
}

/// 把 prompt 從標準輸入交給 `claude -p`，等它回答；逾時就結束它
fn ask_claude(prompt: &str) -> Result<String, String> {
    use std::io::{Read, Write};
    let mut child = claude_command()
        .args(CLAUDE_ARGS)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("無法執行 claude：{e}（請確認已安裝 Claude Code）"))?;
    let mut stdin = child.stdin.take().ok_or("無法開啟 claude 的輸入")?;
    stdin.write_all(prompt.as_bytes()).map_err(|e| format!("無法把變更交給 claude：{e}"))?;
    // 關掉輸入，claude 才知道內容送完了
    drop(stdin);
    // 輸出邊跑邊讀：等結束才讀的話，輸出超過管道緩衝 claude 會卡在寫入、白等到逾時
    let read_all = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut text = String::new();
            if let Some(mut pipe) = pipe {
                let _ = pipe.read_to_string(&mut text);
            }
            text
        })
    };
    let stdout_reader = read_all(child.stdout.take().map(|out| Box::new(out) as Box<dyn Read + Send>));
    let stderr_reader = read_all(child.stderr.take().map(|err| Box::new(err) as Box<dyn Read + Send>));
    let started = std::time::Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        if started.elapsed() > CLAUDE_TIMEOUT {
            kill_tree(&mut child);
            return Err(format!("claude 超過 {} 秒沒有回應，已取消", CLAUDE_TIMEOUT.as_secs()));
        }
        std::thread::sleep(CLAUDE_POLL);
    };
    let stdout = stdout_reader.join().unwrap_or_default();
    let stderr = stderr_reader.join().unwrap_or_default();
    if !status.success() {
        let detail = if stderr.trim().is_empty() { stdout } else { stderr };
        return Err(format!("claude 執行失敗：{}", detail.trim()));
    }
    Ok(stdout)
}

/// 讀已暫存的變更，請 Claude 寫一則提交訊息；只回傳文字，不會自動提交
#[tauri::command]
pub async fn git_generate_message(dir: String) -> Result<String, String> {
    let root = repo_root(&dir)?;
    let stat = run_git_ok(&root, &["diff", "--cached", "--no-color", "--stat"])?;
    if stat.trim().is_empty() {
        return Err("沒有已暫存的變更，先暫存要提交的檔案".to_string());
    }
    let diff = run_git_ok(&root, &["diff", "--cached", "--no-color"])?;
    // 新 repo 還沒有 commit 時 git log 會失敗，當作沒有可參考的風格
    let recent = run_git_ok(&root, &["log", RECENT_SUBJECTS, "--format=%s"]).unwrap_or_default();
    let prompt = build_commit_prompt(recent.trim(), stat.trim(), cut_at_char_boundary(&diff, MAX_PROMPT_DIFF_BYTES));
    let message = clean_commit_message(&ask_claude(&prompt)?);
    if message.is_empty() {
        return Err("claude 沒有產生訊息，請再試一次".to_string());
    }
    Ok(message)
}

#[cfg(test)]
mod tests {
    use super::{
        build_commit_prompt, clean_commit_message, cut_at_char_boundary, editor_url, is_backup_id, is_commit_hash,
        Path, answer_with_signature, is_safe_relative_path, parse_log, parse_numstat, parse_raw_status, signature_of, truncate_diff, Commit,
        MAX_DIFF_BYTES,
    };

    #[test]
    fn parses_log_records_with_merge_parents_and_refs() {
        let output = "aaa111\u{1f}bbb222 ccc333\u{1f}阿明\u{1f}1700000000\u{1f}HEAD -> main, tag: v1\u{1f}合併：加功能\u{1e}\n\
                      bbb222\u{1f}\u{1f}Alice\u{1f}1690000000\u{1f}\u{1f}第一個 commit\u{1e}\n";
        assert_eq!(
            parse_log(output),
            vec![
                Commit {
                    hash: "aaa111".into(),
                    parents: vec!["bbb222".into(), "ccc333".into()],
                    author: "阿明".into(),
                    time: 1_700_000_000,
                    refs: vec!["HEAD -> main".into(), "tag: v1".into()],
                    subject: "合併：加功能".into(),
                },
                Commit {
                    hash: "bbb222".into(),
                    parents: vec![],
                    author: "Alice".into(),
                    time: 1_690_000_000,
                    refs: vec![],
                    subject: "第一個 commit".into(),
                },
            ]
        );
    }

    #[test]
    fn empty_log_has_no_commits() {
        assert!(parse_log("").is_empty());
    }

    /// git show --raw --numstat -z 的輸出：狀態與行數都從同一份讀
    #[test]
    fn parses_status_and_line_counts_from_one_output() {
        let output = ":100644 100644 bcd9812 5aa4719 M\0src/a b.rs\0:000000 100644 0000000 1234567 A\0說明.md\0:100644 000000 1234567 0000000 D\0img.png\x003\t1\tsrc/a b.rs\x0010\t0\t說明.md\0-\t-\timg.png\0";
        assert_eq!(
            parse_raw_status(output),
            vec![("M".to_string(), "src/a b.rs".to_string()), ("A".to_string(), "說明.md".to_string()), ("D".to_string(), "img.png".to_string())]
        );
        let stats = parse_numstat(output);
        assert_eq!(stats.len(), 3);
        assert_eq!((stats["src/a b.rs"], stats["說明.md"], stats["img.png"]), ((Some(3), Some(1)), (Some(10), Some(0)), (None, None)));
        assert!(parse_raw_status("").is_empty());
    }

    #[test]
    fn cleans_fenced_and_padded_claude_output() {
        assert_eq!(clean_commit_message("\n  新增 Git 面板  \n"), "新增 Git 面板");
        assert_eq!(clean_commit_message("```\n新增面板\n\n- 重點\n```"), "新增面板\n\n- 重點");
        assert_eq!(clean_commit_message("```text\n只有一行\n```\n"), "只有一行");
        assert_eq!(clean_commit_message("   "), "");
    }

    #[test]
    fn prompt_contains_diff_and_recent_style() {
        let prompt = build_commit_prompt("feat: 舊的標題", " a.rs | 2 +-", "+新增一行");
        assert!(prompt.contains("feat: 舊的標題") && prompt.contains("a.rs | 2 +-") && prompt.contains("+新增一行"));
    }

    #[test]
    fn cut_never_splits_a_character() {
        assert_eq!(cut_at_char_boundary("中文字", 4), "中");
        assert_eq!(cut_at_char_boundary("abc", 10), "abc");
    }

    #[test]
    fn editor_url_encodes_chinese_and_spaces() {
        assert_eq!(
            editor_url("vscode", Path::new("C:\\Users\\阿明\\my project\\a.rs")),
            "vscode://file/C:/Users/%E9%98%BF%E6%98%8E/my%20project/a.rs"
        );
        assert_eq!(editor_url("vscode-insiders", Path::new("/Users/me/a.rs")), "vscode-insiders://file/Users/me/a.rs");
    }

    #[test]
    fn backup_ids_reject_path_characters() {
        assert!(is_backup_id("1733800000000-3.patch"));
        assert!(!is_backup_id("../x.patch"));
        assert!(!is_backup_id("a/b.patch"));
        assert!(!is_backup_id("x.txt"));
        assert!(!is_backup_id(""));
    }

    #[test]
    fn accepts_only_hex_commit_hashes() {
        assert!(is_commit_hash("9d87439"));
        assert!(is_commit_hash("9d874399d957b3df6ab427af13df705977ceaa87"));
        assert!(!is_commit_hash("abc"));
        assert!(!is_commit_hash("--output=/tmp/x"));
        assert!(!is_commit_hash("HEAD"));
    }

    #[test]
    fn signature_is_stable_and_detects_change() {
        assert_eq!(signature_of("abc"), signature_of("abc"));
        assert_ne!(signature_of("abc"), signature_of("abd"));
    }

    #[test]
    fn unchanged_answer_skips_the_payload() {
        let value = serde_json::json!({ "x": 1 });
        let signature = signature_of("x");
        assert_eq!(answer_with_signature(value.clone(), signature.clone(), Some(&signature)), serde_json::json!({ "unchanged": true }));
        let fresh = answer_with_signature(value, signature.clone(), Some("old"));
        assert_eq!((fresh["x"].clone(), fresh["signature"].clone()), (1.into(), signature.into()));
    }

    #[test]
    fn accepts_only_repo_relative_paths() {
        assert!(is_safe_relative_path("src/main.rs"));
        assert!(is_safe_relative_path("說明.md"));
        assert!(!is_safe_relative_path(""));
        assert!(!is_safe_relative_path("../secret"));
        assert!(!is_safe_relative_path("a/../../b"));
        assert!(!is_safe_relative_path("/etc/passwd"));
    }

    #[test]
    fn truncates_long_diff_on_char_boundary() {
        let long = "中".repeat(MAX_DIFF_BYTES);
        let result = truncate_diff(long);
        assert!(result.contains("內容太長"));
        assert!(result.len() < MAX_DIFF_BYTES + 200);
    }
}

/// 真的建一個暫時的 git repo 跑一遍：暫存、取消暫存、提交、捨棄
#[cfg(test)]
mod write_tests {
    use super::{git_commit, git_discard, git_stage, git_status, git_unstage};
    use tauri::async_runtime::block_on;

    fn git(dir: &std::path::Path, args: &[&str]) {
        assert!(super::git_command(dir).args(args).status().unwrap().success(), "git {args:?} 失敗");
    }

    fn change_letters(dir: &str) -> Vec<(String, String, String)> {
        let status = block_on(git_status(dir.to_string(), None)).unwrap();
        status["changes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| (c["path"].as_str().unwrap().into(), c["index"].as_str().unwrap().into(), c["worktree"].as_str().unwrap().into()))
            .collect()
    }

    /// diff 快取：檔案、暫存、commit 有變就要拿到新的 diff，不能沿用舊的
    #[test]
    fn cached_diff_follows_edits_staging_and_commits() {
        let dir = std::env::temp_dir().join(format!("pa-diff-cache-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q"]);
        git(&dir, &["config", "user.email", "t@example.com"]);
        git(&dir, &["config", "user.name", "tester"]);
        let d = dir.to_string_lossy().to_string();
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();
        git(&dir, &["add", "a.txt"]);
        git(&dir, &["commit", "-q", "-m", "init"]);

        std::fs::write(dir.join("a.txt"), "one\ntwo\n").unwrap();
        let first = super::read_diff(&d, "a.txt", "unstaged").unwrap();
        assert!(first.contains("+two"));
        assert_eq!(super::read_diff(&d, "a.txt", "unstaged").unwrap(), first, "沒變時拿快取，內容一樣");

        // 檔案又改了（大小也變）：要是新的
        std::fs::write(dir.join("a.txt"), "one\ntwo\nthree\n").unwrap();
        assert!(super::read_diff(&d, "a.txt", "unstaged").unwrap().contains("+three"));

        // 暫存之後：工作區對暫存區沒差異了，暫存區對 HEAD 有
        git(&dir, &["add", "a.txt"]);
        assert!(!super::read_diff(&d, "a.txt", "unstaged").unwrap().contains("+three"));
        assert!(super::read_diff(&d, "a.txt", "staged").unwrap().contains("+three"));

        // commit 之後（HEAD 換了）：暫存區對 HEAD 也沒差異了
        git(&dir, &["commit", "-q", "-m", "more"]);
        assert!(!super::read_diff(&d, "a.txt", "staged").unwrap().contains("+three"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn stage_unstage_commit_and_discard() {
        let dir = std::env::temp_dir().join(format!("pa-git-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q"]);
        git(&dir, &["config", "user.email", "t@example.com"]);
        git(&dir, &["config", "user.name", "tester"]);
        let d = dir.to_string_lossy().to_string();
        std::fs::write(dir.join("說明.md"), "one\n").unwrap();
        std::fs::write(dir.join("b.txt"), "b\n").unwrap();

        // 還沒有 commit 時：暫存、取消暫存
        block_on(git_stage(d.clone(), vec!["說明.md".into()])).unwrap();
        assert!(change_letters(&d).contains(&("說明.md".into(), "A".into(), " ".into())));
        block_on(git_unstage(d.clone(), vec!["說明.md".into()])).unwrap();
        assert!(change_letters(&d).contains(&("說明.md".into(), "?".into(), "?".into())));

        // 空訊息被擋；正常提交
        block_on(git_stage(d.clone(), vec!["說明.md".into(), "b.txt".into()])).unwrap();
        assert!(block_on(git_commit(d.clone(), "  ".into())).is_err());
        block_on(git_commit(d.clone(), "第一次提交".into())).unwrap();
        assert!(change_letters(&d).is_empty());

        // 有 commit 之後：修改→暫存→取消暫存→捨棄
        std::fs::write(dir.join("b.txt"), "changed\n").unwrap();
        block_on(git_stage(d.clone(), vec!["b.txt".into()])).unwrap();
        assert!(change_letters(&d).contains(&("b.txt".into(), "M".into(), " ".into())));
        block_on(git_unstage(d.clone(), vec!["b.txt".into()])).unwrap();
        assert!(change_letters(&d).contains(&("b.txt".into(), " ".into(), "M".into())));
        block_on(git_discard(d.clone(), "b.txt".into(), "tracked".into())).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("b.txt")).unwrap(), "b\n");

        // stash：暫放一個變更後筆數是 1，status 回報得出來
        let stashes = |dir: &str| block_on(git_status(dir.to_string(), None)).unwrap()["stashes"].as_u64().unwrap();
        assert_eq!(stashes(&d), 0);
        std::fs::write(dir.join("b.txt"), "stash me\n").unwrap();
        git(&dir, &["stash", "-q"]);
        assert_eq!(stashes(&d), 1);

        // 路徑不能跳出 repo；沒有東西可提交會回錯誤
        assert!(block_on(git_stage(d.clone(), vec!["../x".into()])).is_err());
        assert!(block_on(git_commit(d.clone(), "沒東西".into())).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// 會真的呼叫本機的 `claude -p`（要登入、會用到額度），所以預設不跑：`cargo test -- --ignored claude`
#[cfg(test)]
mod claude_tests {
    use super::{git_generate_message, git_stage};
    use tauri::async_runtime::block_on;

    #[test]
    #[ignore]
    fn generates_a_commit_message_with_real_claude() {
        let dir = std::env::temp_dir().join(format!("pa-claude-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let run = |args: &[&str]| assert!(super::git_command(&dir).args(args).status().unwrap().success());
        run(&["init", "-q"]);
        std::fs::write(dir.join("hello.rs"), "fn main() {\n    println!(\"hi\");\n}\n").unwrap();
        let d = dir.to_string_lossy().to_string();
        // 沒暫存時要回錯誤
        assert!(block_on(git_generate_message(d.clone())).is_err());
        block_on(git_stage(d.clone(), vec!["hello.rs".into()])).unwrap();
        let message = block_on(git_generate_message(d)).unwrap();
        println!("產生的訊息：\n{message}");
        assert!(!message.trim().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// 捨棄前備份與復原：用暫時的備份資料夾，不動到真實的 app 資料夾
#[cfg(test)]
mod discard_tests {
    use super::{discard_tracked, prune_backups, restore_backup, run_git_ok};

    fn git(dir: &std::path::Path, args: &[&str]) {
        assert!(super::git_command(dir).args(args).status().unwrap().success(), "git {args:?} 失敗");
    }

    #[test]
    fn discard_makes_a_backup_that_restores_the_changes() {
        let base = std::env::temp_dir().join(format!("pa-discard-test-{}", std::process::id()));
        let repo = base.join("repo");
        let backups = base.join("backups");
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q"]);
        git(&repo, &["config", "user.email", "t@example.com"]);
        git(&repo, &["config", "user.name", "tester"]);
        std::fs::write(repo.join("說明.md"), "原本\n").unwrap();
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-qm", "first"]);

        std::fs::write(repo.join("說明.md"), "原本\n我改了很多\n").unwrap();
        let id = discard_tracked(&repo, "說明.md", &backups).unwrap().expect("有差異就要有備份");
        assert_eq!(std::fs::read_to_string(repo.join("說明.md")).unwrap(), "原本\n");
        assert!(backups.join(&id).exists());

        restore_backup(&repo, &id, &backups).unwrap();
        assert_eq!(std::fs::read_to_string(repo.join("說明.md")).unwrap(), "原本\n我改了很多\n");
        assert!(!backups.join(&id).exists(), "復原後備份就刪掉");
        assert!(run_git_ok(&repo, &["status", "--porcelain"]).unwrap().contains("說明.md"));

        // 沒有差異就沒有備份；不合法的備份編號被擋
        git(&repo, &["checkout", "--", "說明.md"]);
        assert_eq!(discard_tracked(&repo, "說明.md", &backups).unwrap(), None);
        assert!(restore_backup(&repo, "../evil.patch", &backups).is_err());

        // 只留最新的幾份
        std::fs::create_dir_all(&backups).unwrap();
        (0..5).for_each(|n| std::fs::write(backups.join(format!("100{n}-0.patch")), "x").unwrap());
        prune_backups(&backups, 2);
        let mut left: Vec<String> = std::fs::read_dir(&backups).unwrap().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        left.sort();
        assert_eq!(left, vec!["1003-0.patch", "1004-0.patch"]);
        let _ = std::fs::remove_dir_all(&base);
    }
}

#[cfg(test)]
mod sync_tests {
    use super::{checkout_args, is_safe_ref};

    #[test]
    fn checkout_refs_are_restricted() {
        assert!(is_safe_ref("main") && is_safe_ref("origin/feature/a-b_c.1") && is_safe_ref("1a2b3c4"));
        assert!(!is_safe_ref("-b") && !is_safe_ref("a..b") && !is_safe_ref("a b") && !is_safe_ref("x;rm") && !is_safe_ref(""));
    }

    #[test]
    fn remote_branches_become_tracking_branches() {
        let remotes = vec!["origin".to_string()];
        let none: Vec<String> = Vec::new();
        assert_eq!(checkout_args("origin/feat", &remotes, &none), ["checkout", "--track", "origin/feat"]);
        assert_eq!(checkout_args("origin/feat", &remotes, &["feat".to_string()]), ["checkout", "feat"]);
        assert_eq!(checkout_args("main", &remotes, &none), ["checkout", "main"]);
        assert_eq!(checkout_args("1a2b3c4", &remotes, &none), ["checkout", "1a2b3c4"]);
    }

    #[test]
    fn log_rev_args_follow_the_toolbar_filter() {
        use super::{log_rev_args, LogFilter};
        let filter = |branches: &[&str], show_remotes: bool| LogFilter { branches: branches.iter().map(|name| name.to_string()).collect(), show_remotes };
        // 沒選分支：全部；關掉遠端就不走遠端分支、也不畫它們的徽章
        assert_eq!(log_rev_args(&LogFilter::default()).unwrap(), ["--branches", "--remotes", "--tags", "HEAD"]);
        assert_eq!(log_rev_args(&filter(&[], false)).unwrap(), ["--decorate-refs-exclude=refs/remotes/", "--branches", "--tags", "HEAD"]);
        // 選了分支：只走選的那幾個
        assert_eq!(log_rev_args(&filter(&["refs/heads/main", "refs/remotes/origin/dev"], true)).unwrap(), ["refs/heads/main", "refs/remotes/origin/dev"]);
        assert_eq!(log_rev_args(&filter(&["refs/heads/功能/登入", "refs/remotes/origin/dev"], false)).unwrap(), ["--decorate-refs-exclude=refs/remotes/", "refs/heads/功能/登入"]);
        // 選的都是遠端分支、又關掉遠端：退回全部本機分支，不要變成沒有起點（git 會改用 HEAD）
        assert_eq!(log_rev_args(&filter(&["refs/remotes/origin/dev"], false)).unwrap(), ["--decorate-refs-exclude=refs/remotes/", "--branches", "--tags", "HEAD"]);
        // 不是分支完整名稱的（可能被當成 git 的選項或範圍）一律不收
        for bad in ["--output=x", "main", "refs/tags/v1", "refs/heads/a..b", "refs/heads/a b"] {
            assert!(log_rev_args(&filter(&[bad], true)).is_err(), "{bad} 不該通過");
        }
    }

    #[test]
    fn branch_refs_skip_the_remote_head_pointer() {
        let output = "refs/heads/main\nrefs/heads/feature/a\nrefs/remotes/origin/HEAD\nrefs/remotes/origin/main\n\n";
        assert_eq!(super::parse_branch_refs(output), ["refs/heads/main", "refs/heads/feature/a", "refs/remotes/origin/main"]);
    }
}

#[cfg(test)]
mod cache_tests {
    use super::{diff_answer, git_log, is_outside_any_repo, refs_fingerprint, repo_root, DiffSource};
    use std::path::Path;
    use tauri::async_runtime::block_on;

    fn git(dir: &Path, args: &[&str]) {
        assert!(super::git_command(dir).args(args).status().unwrap().success(), "git {args:?} 失敗");
    }

    fn fresh_dir(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("pa-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn unchanged_diff_is_answered_without_rebuilding_the_view() {
        let diff = "diff --git a/f.rs b/f.rs\n--- a/f.rs\n+++ b/f.rs\n@@ -1,2 +1,2 @@\n fn a() {}\n-fn b() {}\n+fn c() {}\n";
        let answer = |palette: &'static str, known: Option<&str>| diff_answer(DiffSource { diff, path: "f.rs", palette }, known);
        let first = answer("dark", None);
        assert_eq!(first["kind"], "rows");
        let signature = first["signature"].as_str().unwrap();
        assert_eq!(answer("dark", Some(signature)), serde_json::json!({ "unchanged": true }));
        // 換配色要拿到新的顏色
        let light = answer("light", Some(signature));
        assert_eq!(light["kind"], "rows");
        assert_ne!(light["signature"], first["signature"]);
    }

    #[test]
    fn folders_without_a_git_entry_above_are_not_repos() {
        let base = fresh_dir("outside-test");
        std::fs::create_dir_all(base.join("repo/.git")).unwrap();
        std::fs::create_dir_all(base.join("repo/src/deep")).unwrap();
        // worktree／submodule：.git 是檔案
        std::fs::create_dir_all(base.join("linked/sub")).unwrap();
        std::fs::write(base.join("linked/.git"), "gitdir: elsewhere").unwrap();
        assert!(!is_outside_any_repo(&base.join("repo")));
        assert!(!is_outside_any_repo(&base.join("repo/src/deep")));
        assert!(!is_outside_any_repo(&base.join("linked/sub")));
        let missing = if cfg!(windows) { "Z:/definitely/not/here" } else { "/definitely/not/here" };
        assert!(is_outside_any_repo(Path::new(missing)));
        assert!(repo_root(missing).unwrap_err().contains("不是 git 專案"));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn refs_fingerprint_follows_head_branches_and_tags() {
        let base = fresh_dir("refs-fingerprint-test");
        let git_dir = base.join(".git");
        std::fs::create_dir_all(git_dir.join("refs/heads/feature")).unwrap();
        std::fs::create_dir_all(git_dir.join("refs/tags")).unwrap();
        std::fs::write(git_dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(git_dir.join("refs/heads/main"), "1111\n").unwrap();
        let start = refs_fingerprint(&base).unwrap();
        assert_eq!(refs_fingerprint(&base).unwrap(), start, "沒動就一樣");
        // 工作區的檔案不影響
        std::fs::write(base.join("file.txt"), "x").unwrap();
        assert_eq!(refs_fingerprint(&base).unwrap(), start);

        std::fs::write(git_dir.join("refs/heads/main"), "2222\n").unwrap();
        let committed = refs_fingerprint(&base).unwrap();
        assert_ne!(committed, start, "分支往前要不一樣");
        std::fs::write(git_dir.join("refs/heads/feature/x"), "2222\n").unwrap();
        let branched = refs_fingerprint(&base).unwrap();
        assert_ne!(branched, committed, "新分支（在子資料夾裡）要不一樣");
        std::fs::write(git_dir.join("refs/tags/v1"), "2222\n").unwrap();
        let tagged = refs_fingerprint(&base).unwrap();
        assert_ne!(tagged, branched, "新標籤要不一樣");
        std::fs::write(git_dir.join("HEAD"), "2222\n").unwrap();
        assert_ne!(refs_fingerprint(&base).unwrap(), tagged, "HEAD 換了要不一樣");

        // .git 是檔案（worktree）：不快取
        let linked = base.join("linked");
        std::fs::create_dir_all(&linked).unwrap();
        std::fs::write(linked.join(".git"), "gitdir: elsewhere").unwrap();
        assert!(refs_fingerprint(&linked).is_none());
        let _ = std::fs::remove_dir_all(&base);
    }

    /// 分支篩選：只選一個分支就只有它的 commit；分支清單列得出本機分支；換了篩選不會拿到上一種篩選的快取
    #[test]
    fn log_filter_limits_commits_to_the_chosen_branches() {
        let dir = fresh_dir("log-filter-test");
        git(&dir, &["init", "-q", "-b", "main"]);
        git(&dir, &["config", "user.email", "t@example.com"]);
        git(&dir, &["config", "user.name", "tester"]);
        let commit = |name: &str| {
            std::fs::write(dir.join("f.txt"), name).unwrap();
            git(&dir, &["add", "."]);
            git(&dir, &["commit", "-q", "-m", name]);
        };
        commit("on main");
        git(&dir, &["checkout", "-q", "-b", "side"]);
        commit("on side");
        git(&dir, &["checkout", "-q", "main"]);
        let path = dir.to_string_lossy().into_owned();
        let subjects = |branches: &[&str]| {
            let filter = super::LogFilter { branches: branches.iter().map(|name| name.to_string()).collect(), show_remotes: true };
            let value = block_on(git_log(path.clone(), 0, 50, None, None, Some(filter))).unwrap();
            value["commits"].as_array().unwrap().iter().map(|commit| commit["subject"].as_str().unwrap().to_string()).collect::<Vec<_>>()
        };
        assert_eq!(subjects(&[]), ["on side", "on main"]);
        assert_eq!(subjects(&["refs/heads/main"]), ["on main"]);
        assert_eq!(subjects(&["refs/heads/side"]), ["on side", "on main"]);
        assert_eq!(subjects(&[]), ["on side", "on main"]);
        assert_eq!(block_on(super::git_branches(path)).unwrap(), ["refs/heads/main", "refs/heads/side"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// git log 的快取：新 commit、新分支、新標籤都要讀到；沒變時帶簽章只回 unchanged
    #[test]
    fn cached_log_follows_commits_branches_and_tags() {
        let dir = fresh_dir("log-cache-test");
        git(&dir, &["init", "-q"]);
        git(&dir, &["config", "user.email", "t@example.com"]);
        git(&dir, &["config", "user.name", "tester"]);
        let path = dir.to_string_lossy().into_owned();
        let log = |known: Option<String>| block_on(git_log(path.clone(), 0, 50, None, known, None)).unwrap();
        let subjects = |value: &serde_json::Value| value["commits"].as_array().unwrap().iter().map(|commit| commit["subject"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        let commit = |name: &str| {
            std::fs::write(dir.join("f.txt"), name).unwrap();
            git(&dir, &["add", "-A"]);
            git(&dir, &["commit", "-q", "-m", name]);
        };

        assert!(subjects(&log(None)).is_empty(), "還沒有 commit");
        commit("one");
        let first = log(None);
        assert_eq!(subjects(&first), ["one"]);
        let signature = first["signature"].as_str().unwrap().to_string();
        assert_eq!(log(Some(signature.clone()))["unchanged"], true);

        commit("two");
        let second = log(Some(signature));
        assert_eq!(subjects(&second), ["two", "one"], "新 commit 要讀到");
        git(&dir, &["tag", "v1"]);
        let tagged = log(second["signature"].as_str().map(String::from));
        assert!(tagged["commits"][0]["refs"].to_string().contains("refs/tags/v1"), "新標籤要讀到：{tagged}");
        git(&dir, &["branch", "side", "HEAD~1"]);
        let branched = log(tagged["signature"].as_str().map(String::from));
        assert!(branched["commits"][1]["refs"].to_string().contains("refs/heads/side"), "新分支要讀到：{branched}");
        // 收進 packed-refs 之後再動也要讀到
        git(&dir, &["pack-refs", "--all"]);
        commit("three");
        assert_eq!(subjects(&log(branched["signature"].as_str().map(String::from))), ["three", "two", "one"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
