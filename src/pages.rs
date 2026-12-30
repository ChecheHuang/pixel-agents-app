//! Claude 用 answer-me-with-html skill 產生的 HTML 頁面：列出與讀取，給「頁面」檢視顯示。
//! 新頁面寫在各專案自己的 `<專案資料夾>/.answers`（claude-settings.json 的 env 設 AM_PAGES_DIR=.answers，見 main.rs；
//! 專案資料夾寫不進去時 am 退回下面那個）；以前的頁面在 `<app 資料夾>/answer-me-with-html/pages`（AM_HOME 指到這裡）。
//! 只認這些資料夾裡的 .html，其他路徑一律拒絕。專案的 .answers 只認「小程式看過的專案資料夾」（開過 agent 的），
//! 記在 `<app 資料夾>/answer-me-with-html/project-folders.json`，agent 關掉後那個專案的頁面還找得到。

//! 頁面是在哪個專案資料夾產生的：記在 `pages/.projects/<頁面檔名>.txt`（不寫進 HTML，分享、下載時不會帶出本機路徑）。
//! 新頁面由 skill（am.mjs 的 recordProject）產生時寫；以前的頁面由 pages_find_projects 到 Claude Code 的對話紀錄裡找。

use serde_json::{json, Value};
use std::{
    collections::{HashMap, HashSet},
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// skill 的資料夾名稱（AM_HOME 指到 <app 資料夾>/這個名字）
pub const AM_HOME_DIR: &str = "answer-me-with-html";
const PAGES_DIR: &str = "pages";
/// 清單最多列幾個沒釘選的（最新的在前面）；釘選的不算在內，一律列出
const MAX_LISTED: usize = 300;
/// 使用者對頁面做的記號（釘選、自己取的名字）存在 <app 資料夾>/answer-me-with-html/ 底下的這個檔案
const MARKS_FILE: &str = "page-marks.json";
/// 自己取的名字最長幾個字
const MAX_CUSTOM_NAME_CHARS: usize = 80;
const MAX_PAGE_BYTES: u64 = 8 * 1024 * 1024;
/// 從檔案開頭找 <title> 的範圍
const TITLE_SCAN_BYTES: usize = 8192;
/// 頁面的專案資料夾記錄放在 pages 底下的這個資料夾（跟 am.mjs 的 recordProject 一致）
const PROJECTS_DIR: &str = ".projects";
/// 對話紀錄裡找不到的頁面，產生超過這麼久才記成「不知道」：剛產生的頁面，Claude 可能還沒把那一段寫進紀錄
const UNKNOWN_AFTER: Duration = Duration::from_secs(10 * 60);

/// 專案資料夾裡放頁面的資料夾名稱（跟 main.rs 給 am 的 AM_PAGES_DIR 一致）
pub const PROJECT_PAGES_DIR: &str = ".answers";
const PROJECT_FOLDERS_FILE: &str = "project-folders.json";
/// 最多記幾個專案資料夾（最近看到的在前面）
const MAX_PROJECT_FOLDERS: usize = 50;

pub fn am_home(app_dir: &Path) -> PathBuf {
    app_dir.join(AM_HOME_DIR)
}

fn pages_root() -> Result<PathBuf, String> {
    crate::platform::app_dir()
        .map(|dir| am_home(&dir).join(PAGES_DIR))
        .ok_or_else(|| "找不到小程式資料夾".to_string())
}

/// 從 HTML 開頭抓 <title>；沒有就回空字串
fn title_of(html: &str) -> String {
    let head: String = html.chars().take(TITLE_SCAN_BYTES).collect();
    let lower = head.to_ascii_lowercase();
    let Some(start) = lower.find("<title").and_then(|at| lower[at..].find('>').map(|end| at + end + 1)) else {
        return String::new();
    };
    let Some(end) = lower[start..].find("</title>") else {
        return String::new();
    };
    head[start..start + end].trim().to_string()
}

/// path 必須是 root 底下的 .html；回傳正規化後的路徑。擋掉「..」與繞出去的符號連結
fn resolve_page(root: &Path, path: &str) -> Result<PathBuf, String> {
    let root = root.canonicalize().map_err(|_| "還沒有任何頁面".to_string())?;
    let page = Path::new(path).canonicalize().map_err(|_| "找不到這個頁面".to_string())?;
    let is_html = page.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("html"));
    if !page.starts_with(&root) || !is_html {
        return Err("只能開 Claude 在小程式裡產生的頁面".to_string());
    }
    Ok(page)
}

/// 專案資料夾的頁面資料夾（<專案>/.answers）；還不存在就是 None
fn answers_dir_of(folder: &str) -> Option<PathBuf> {
    Some(Path::new(folder).join(PROJECT_PAGES_DIR)).filter(|dir| dir.is_dir())
}

/// 新看到的專案資料夾併進已記住的：新的在前、去掉重複、不超過上限。純計算
fn merge_folders(known: &[String], seen: &[String]) -> Vec<String> {
    let mut unique = HashSet::new();
    seen.iter().chain(known).filter(|folder| !folder.trim().is_empty() && unique.insert(folder.as_str())).take(MAX_PROJECT_FOLDERS).cloned().collect()
}

fn project_folders_file() -> Option<PathBuf> {
    crate::platform::app_dir().map(|dir| am_home(&dir).join(PROJECT_FOLDERS_FILE))
}

/// 記住的專案資料夾；None＝還沒從檔案載入
static PROJECT_FOLDERS: Mutex<Option<Vec<String>>> = Mutex::new(None);

fn project_folders() -> Vec<String> {
    let Ok(mut cached) = PROJECT_FOLDERS.lock() else { return Vec::new() };
    cached
        .get_or_insert_with(|| {
            // 檔案不存在（第一次）或壞了：當作還沒記過
            let stored = project_folders_file().and_then(|file| std::fs::read_to_string(file).ok());
            stored.and_then(|text| serde_json::from_str::<Vec<String>>(&text).ok()).unwrap_or_default()
        })
        .clone()
}

/// 把這次看到的專案資料夾（有 .answers 的才算）記起來；有新增回 true
fn remember_project_folders(seen: &[String]) -> bool {
    let with_pages: Vec<String> = seen.iter().filter(|folder| answers_dir_of(folder).is_some()).cloned().collect();
    let known = project_folders();
    let merged = merge_folders(&known, &with_pages);
    if merged == known {
        return false;
    }
    if let Some(file) = project_folders_file() {
        // 存不下去只是下次開小程式要等 agent 開著才找得到這個專案的頁面
        if let Ok(text) = serde_json::to_string(&merged) {
            let _ = std::fs::write(file, text);
        }
    }
    if let Ok(mut cached) = PROJECT_FOLDERS.lock() {
        *cached = Some(merged);
    }
    true
}

/// 認得的頁面資料夾：舊的 AppData 那個，加上各專案的 .answers
fn page_roots() -> Result<Vec<PathBuf>, String> {
    let mut roots = vec![pages_root()?];
    roots.extend(project_folders().iter().filter_map(|folder| answers_dir_of(folder)));
    Ok(roots)
}

/// path 在哪個頁面資料夾裡：回傳（那個資料夾，正規化後的頁面路徑）
fn resolve_in(roots: &[PathBuf], path: &str) -> Result<(PathBuf, PathBuf), String> {
    roots
        .iter()
        .find_map(|root| resolve_page(root, path).ok().map(|page| (root.clone(), page)))
        .ok_or_else(|| "找不到這個頁面，或它不在小程式認得的頁面資料夾裡".to_string())
}

/// 給分享頁面（tunnels.rs）用：確認 path 是小程式產生的頁面，回傳正規化後的路徑
pub fn resolve(path: &str) -> Result<PathBuf, String> {
    resolve_in(&page_roots()?, path).map(|(_, page)| page)
}

fn modified_ms(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

/// 讀檔案開頭一小段（找 <title> 用）；讀不到回空字串。截在 UTF-8 字元邊界，不會因為切斷中文而變成亂碼
fn read_head(path: &Path) -> String {
    use std::io::Read;
    let mut buffer = Vec::with_capacity(TITLE_SCAN_BYTES);
    let _ = std::fs::File::open(path).and_then(|file| file.take(TITLE_SCAN_BYTES as u64).read_to_end(&mut buffer));
    String::from_utf8_lossy(&buffer).into_owned()
}

/// 使用者對一個頁面做的記號：釘選（排最上面、不受數量上限、批次清理不刪）與自己取的名字（空字串＝用頁面原本的標題）
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct Mark {
    #[serde(default)]
    pinned: bool,
    #[serde(default)]
    name: String,
}

/// 頁面路徑（mark_key 整理過的）→ 記號
type Marks = HashMap<String, Mark>;

/// 記號用的索引：同一個檔案的路徑寫法可能不同（斜線方向、磁碟代號大小寫，看 agent 回報的資料夾怎麼寫），
/// 統一成正斜線、小寫再比（純計算）
fn mark_key(path: &str) -> String {
    path.replace('\\', "/").to_lowercase()
}

fn mark_of<'marks>(marks: &'marks Marks, path: &str) -> Option<&'marks Mark> {
    marks.get(&mark_key(path))
}

/// 改掉一個頁面的記號；改完跟沒做記號一樣（沒釘選、沒取名）就整筆拿掉。pinned／name 是 None 的維持原樣（純計算）
fn with_mark(marks: &Marks, path: &str, pinned: Option<bool>, name: Option<&str>) -> Marks {
    let key = mark_key(path);
    let current = marks.get(&key).cloned().unwrap_or_default();
    let next = Mark {
        pinned: pinned.unwrap_or(current.pinned),
        name: name.map_or(current.name, |name| name.trim().chars().take(MAX_CUSTOM_NAME_CHARS).collect()),
    };
    let mut updated = marks.clone();
    if next == Mark::default() {
        updated.remove(&key);
    } else {
        updated.insert(key, next);
    }
    updated
}

fn marks_file() -> Option<PathBuf> {
    crate::platform::app_dir().map(|dir| am_home(&dir).join(MARKS_FILE))
}

/// 檔案不存在（還沒做過記號）或壞了：當作沒有記號
fn read_marks() -> Marks {
    marks_file().and_then(|file| std::fs::read_to_string(file).ok()).and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

fn write_marks(marks: &Marks) -> Result<(), String> {
    let file = marks_file().ok_or("找不到小程式資料夾")?;
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder).map_err(|e| format!("無法建立資料夾：{e}"))?;
    }
    let text = serde_json::to_string(marks).map_err(|e| e.to_string())?;
    std::fs::write(file, text).map_err(|e| format!("記號存不進去：{e}"))
}

/// 一個資料夾裡的頁面檔：(修改時間, 路徑)，只列檔名，不打開
fn page_files(root: &Path) -> Vec<(u64, PathBuf)> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("html")))
        .map(|path| (modified_ms(&path), path))
        .collect()
}

/// 清單要列哪些、照什麼順序：釘選的在最前面而且全列，其餘最新的在前、最多 max 個（純計算）。「以前的對話」（chats.rs）也用這個規則。
/// 每筆是 (修改時間, 是不是釘選, 內容)
pub(crate) fn ordered<T>(mut entries: Vec<(u64, bool, T)>, max: usize) -> Vec<T> {
    entries.sort_by_key(|(modified, is_pinned, _)| (std::cmp::Reverse(*is_pinned), std::cmp::Reverse(*modified)));
    let pinned = entries.iter().filter(|(_, is_pinned, _)| *is_pinned).count();
    entries.into_iter().take(pinned + max).map(|(_, _, entry)| entry).collect()
}

/// 讀過的頁面標題：路徑 →（修改時間, 標題）。清單可以到幾百個，檔案沒動就不必每次重讀開頭
static TITLES: Mutex<Option<HashMap<PathBuf, (u64, String)>>> = Mutex::new(None);

/// 頁面原本的標題（<title>）；沒有就是空字串
fn original_title(path: &Path, modified: u64) -> String {
    let cached = TITLES.lock().ok().and_then(|cache| cache.as_ref()?.get(path).filter(|(saved, _)| *saved == modified).map(|(_, title)| title.clone()));
    if let Some(title) = cached {
        return title;
    }
    // 只讀開頭找 <title>：頁面動輒上百 KB
    let title = title_of(&read_head(path));
    if let Ok(mut cache) = TITLES.lock() {
        cache.get_or_insert_with(HashMap::new).insert(path.to_path_buf(), (modified, title.clone()));
    }
    title
}

/// 清單的一筆
fn page_entry(root: &Path, path: &Path, modified: u64, mark: Option<&Mark>) -> Value {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let original = Some(original_title(path, modified)).filter(|t| !t.is_empty()).unwrap_or_else(|| name.clone());
    let custom = mark.map(|mark| mark.name.as_str()).filter(|custom| !custom.is_empty());
    let project = read_project(root, &name);
    json!({
        "path": path.to_string_lossy(),
        "name": name,
        "title": custom.unwrap_or(&original),
        "isRenamed": custom.is_some(),
        "isPinned": mark.is_some_and(|mark| mark.pinned),
        "modified": modified,
        "project": project.as_deref().filter(|p| !p.is_empty()),
        "isProjectChecked": project.is_some(),
    })
}

/// 各個頁面資料夾的頁面合在一起：釘選的在最前面，其餘最新的在前、最多 MAX_LISTED 個。
/// 先只看修改時間決定要列哪些，再讀它們的標題：資料夾裡頁面多時不用每個都打開
fn list_with(roots: &[PathBuf], marks: &Marks) -> Vec<Value> {
    let files: Vec<(u64, bool, (&PathBuf, PathBuf))> = roots
        .iter()
        .flat_map(|root| page_files(root).into_iter().map(move |(modified, path)| (modified, root, path)))
        .map(|(modified, root, path)| (modified, mark_of(marks, &path.to_string_lossy()).is_some_and(|mark| mark.pinned), (root, path)))
        .collect();
    let modified_of: HashMap<PathBuf, u64> = files.iter().map(|(modified, _, (_, path))| (path.clone(), *modified)).collect();
    ordered(files, MAX_LISTED)
        .into_iter()
        .map(|(root, path)| page_entry(root, &path, modified_of.get(&path).copied().unwrap_or(0), mark_of(marks, &path.to_string_lossy())))
        .collect()
}

fn project_record(root: &Path, page_name: &str) -> PathBuf {
    root.join(PROJECTS_DIR).join(format!("{page_name}.txt"))
}

/// 頁面的專案資料夾：None＝還沒查過；Some("")＝查過但不知道
fn read_project(root: &Path, page_name: &str) -> Option<String> {
    std::fs::read_to_string(project_record(root, page_name)).ok().map(|text| text.trim().to_string())
}

/// 對話紀錄裡某一行提到頁面的時間與當時的工作資料夾
#[derive(Clone, Debug, PartialEq)]
struct Mention {
    timestamp: String,
    cwd: String,
}

/// 一行對話紀錄提到了哪幾個頁面（names 的索引）與這行的時間、工作資料夾；先用字串比對篩掉，提到了才解析 JSON
fn mentions_in_line(line: &str, names: &[String]) -> Vec<(usize, Mention)> {
    let hits: Vec<usize> = names.iter().enumerate().filter(|(_, name)| line.contains(name.as_str())).map(|(index, _)| index).collect();
    if hits.is_empty() {
        return Vec::new();
    }
    let Ok(entry) = serde_json::from_str::<Value>(line) else {
        return Vec::new();
    };
    let (Some(timestamp), Some(cwd)) = (entry["timestamp"].as_str(), entry["cwd"].as_str()) else {
        return Vec::new();
    };
    hits.into_iter().map(|index| (index, Mention { timestamp: timestamp.to_string(), cwd: cwd.to_string() })).collect()
}

/// 每個頁面最早被提到的那一行：產生頁面時 am 會印出它的路徑，之後別的 session 列清單、開來看都比它晚
fn earliest_mentions(lines: impl Iterator<Item = String>, names: &[String]) -> HashMap<usize, Mention> {
    lines.flat_map(|line| mentions_in_line(&line, names)).fold(HashMap::new(), |mut earliest, (index, mention)| {
        let is_earlier = earliest.get(&index).is_none_or(|known: &Mention| mention.timestamp < known.timestamp);
        if is_earlier {
            earliest.insert(index, mention);
        }
        earliest
    })
}

/// ~/.claude/projects/<專案>/*.jsonl 裡最後修改時間不早於 since_ms 的（更早的紀錄不可能提到之後才產生的頁面）
fn transcripts_since(projects: &Path, since_ms: u64) -> Vec<PathBuf> {
    let Ok(folders) = std::fs::read_dir(projects) else {
        return Vec::new();
    };
    folders
        .filter_map(Result::ok)
        .filter_map(|folder| std::fs::read_dir(folder.path()).ok())
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "jsonl") && modified_ms(path) >= since_ms)
        .collect()
}

fn lines_of(path: &Path) -> impl Iterator<Item = String> {
    std::fs::File::open(path).into_iter().flat_map(|file| BufReader::new(file).lines().map_while(Result::ok))
}

/// 還沒記錄專案資料夾的頁面，到對話紀錄裡找是哪個專案產生的並記下來；回傳這次記了幾個
fn find_and_record(root: &Path, projects: &Path, now_ms: u64) -> usize {
    let Ok(entries) = std::fs::read_dir(root) else {
        return 0;
    };
    let unchecked: Vec<(String, u64)> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("html")))
        .filter_map(|path| Some((path.file_name()?.to_string_lossy().into_owned(), modified_ms(&path))))
        .filter(|(name, _)| read_project(root, name).is_none())
        .collect();
    let Some(since_ms) = unchecked.iter().map(|(_, modified)| *modified).min() else {
        return 0;
    };
    let names: Vec<String> = unchecked.iter().map(|(name, _)| name.clone()).collect();
    let lines = transcripts_since(projects, since_ms).into_iter().flat_map(|path| lines_of(&path));
    let found = earliest_mentions(lines, &names);
    let is_old = |modified: u64| now_ms.saturating_sub(modified) > UNKNOWN_AFTER.as_millis() as u64;
    let _ = std::fs::create_dir_all(root.join(PROJECTS_DIR));
    unchecked
        .iter()
        .enumerate()
        .filter_map(|(index, (name, modified))| match found.get(&index) {
            Some(mention) => Some((name, mention.cwd.as_str())),
            None if is_old(*modified) => Some((name, "")),
            None => None,
        })
        .filter(|(name, cwd)| std::fs::write(project_record(root, name), cwd).is_ok())
        .count()
}

/// 「☰ 全部頁面」看到還沒記錄專案資料夾的頁面時呼叫：到 Claude Code 的對話紀錄裡找（紀錄可能有好幾百 MB，在背景執行緒跑）
#[tauri::command]
pub async fn pages_find_projects() -> Result<usize, String> {
    let root = pages_root()?;
    let projects = crate::chats::projects_dir().ok_or_else(|| "找不到 Claude Code 的對話紀錄資料夾".to_string())?;
    let now_ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_millis() as u64);
    tauri::async_runtime::spawn_blocking(move || find_and_record(&root, &projects, now_ms)).await.map_err(|e| e.to_string())
}

/// 監看頁面資料夾：有檔案新增、被改、被刪，等安靜下來後通知主畫面（page-view.js 的 __paPagesChanged）馬上重讀，
/// 不必每 2 秒列一次資料夾。監看建立失敗就算了，前端還有一個很慢的輪詢當保底
pub fn start_watch(app: tauri::AppHandle) {
    use notify::{recommended_watcher, RecursiveMode, Watcher};
    use tauri::Manager;
    const QUIET_PERIOD: std::time::Duration = std::time::Duration::from_millis(300);

    let Ok(root) = pages_root() else {
        return;
    };
    if std::fs::create_dir_all(&root).is_err() {
        return;
    }
    let (sender, receiver) = std::sync::mpsc::channel::<()>();
    let Ok(mut watcher) = recommended_watcher(move |event: notify::Result<notify::Event>| {
        if event.is_ok() {
            let _ = sender.send(());
        }
    }) else {
        return;
    };
    if watcher.watch(&root, RecursiveMode::NonRecursive).is_err() {
        return;
    }
    let mut watched = HashSet::from([root.clone()]);
    watch_new_roots(&mut watcher, &mut watched, &page_roots().unwrap_or_default());
    // 專案的 .answers 之後才記起來（pages_list），要能再加監看：watcher 放進全域，不搬進通知的執行緒
    if let Ok(mut slot) = PAGE_WATCHER.lock() {
        *slot = Some(PageWatcher { watcher, watched });
    }
    std::thread::spawn(move || {
        while receiver.recv().is_ok() {
            while receiver.recv_timeout(QUIET_PERIOD).is_ok() {}
            if let Some(main) = app.get_webview(crate::MAIN_WINDOW) {
                let _ = main.eval("window.__paPagesChanged?.()");
            }
        }
    });
}

/// 正在監看的頁面資料夾：watcher 放掉就停止監看，所以收在這裡
struct PageWatcher {
    watcher: notify::RecommendedWatcher,
    watched: HashSet<PathBuf>,
}

static PAGE_WATCHER: Mutex<Option<PageWatcher>> = Mutex::new(None);

/// 還沒監看的資料夾加進監看；加不進去（資料夾剛被刪）就下次再試
fn watch_new_roots(watcher: &mut notify::RecommendedWatcher, watched: &mut HashSet<PathBuf>, roots: &[PathBuf]) {
    use notify::{RecursiveMode, Watcher};
    let missing: Vec<&PathBuf> = roots.iter().filter(|root| !watched.contains(*root)).collect();
    for root in missing {
        if watcher.watch(root, RecursiveMode::NonRecursive).is_ok() {
            watched.insert(root.clone());
        }
    }
}

/// 最近產生的頁面（最新的在前面），含各專案的 .answers；資料夾還不存在就回空清單。
/// folders 是小程式裡開著的 agent 的專案資料夾（前端給）：有 .answers 的會被記起來，之後 agent 關掉也找得到。
/// async：讀檔不佔主執行緒（同步的 command 會在主執行緒跑，畫面會卡一下）
#[tauri::command]
pub async fn pages_list(folders: Vec<String>) -> Result<Vec<Value>, String> {
    tauri::async_runtime::spawn_blocking(move || pages_list_now(folders)).await.map_err(|e| e.to_string())?
}

/// pages_list 的本體：會讀檔或查系統，所以在背景執行緒跑，不佔住其他指令共用的執行緒
fn pages_list_now(folders: Vec<String>) -> Result<Vec<Value>, String> {
    remember_project_folders(&folders);
    let roots = page_roots()?;
    // 還沒監看的（新記起來的、或 am 剛建好的 .answers）補上監看，之後頁面一出現就會通知，不必等慢輪詢
    if let Ok(mut slot) = PAGE_WATCHER.lock() {
        if let Some(PageWatcher { watcher, watched }) = slot.as_mut() {
            watch_new_roots(watcher, watched, &roots);
        }
    }
    Ok(list_with(&roots, &read_marks()))
}

/// 讀一個頁面。known 是上次拿到的簽章：檔案沒變就只回 unchanged，前端每隔幾秒問一次也不花什麼
#[tauri::command]
pub async fn page_read(path: String, known: Option<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || page_read_now(path, known)).await.map_err(|e| e.to_string())?
}

/// page_read 的本體：會讀檔或查系統，所以在背景執行緒跑，不佔住其他指令共用的執行緒
fn page_read_now(path: String, known: Option<String>) -> Result<Value, String> {
    let (_, page) = resolve_in(&page_roots()?, &path)?;
    let size = std::fs::metadata(&page).map_err(|e| e.to_string())?.len();
    if size > MAX_PAGE_BYTES {
        return Err(format!("頁面太大（{} MB），不顯示", size / 1024 / 1024));
    }
    let signature = format!("{size}-{}", modified_ms(&page));
    if known.as_deref() == Some(signature.as_str()) {
        return Ok(json!({ "unchanged": true }));
    }
    let html = std::fs::read_to_string(&page).map_err(|e| e.to_string())?;
    let title = title_of(&html);
    Ok(json!({ "signature": signature, "title": title, "html": html }))
}

/// 把 PNG（請求的原始 bytes）放進系統剪貼簿。頁面裡按「複製成圖片」後由外層呼叫；
/// 用原生剪貼簿，不受網頁「文件要有焦點、要有使用者操作」的限制（點在 iframe 裡，外層頁面沒有焦點）
#[tauri::command]
pub async fn copy_image_to_clipboard(request: tauri::ipc::Request<'_>) -> Result<(), String> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("沒有收到圖片資料".into());
    };
    if bytes.len() > MAX_DOWNLOAD_BYTES {
        return Err("圖片太大".into());
    }
    let rgba = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .map_err(|e| format!("不是有效的 PNG：{e}"))?
        .to_rgba8();
    let (width, height) = rgba.dimensions();
    arboard::Clipboard::new()
        .and_then(|mut clipboard| {
            clipboard.set_image(arboard::ImageData { width: width as usize, height: height as usize, bytes: std::borrow::Cow::Owned(rgba.into_raw()) })
        })
        .map_err(|e| format!("無法寫入剪貼簿：{e}"))
}

/// 頁面內框選截圖用的 html-to-image（MIT）；頁面面板啟動時向這裡要一次，放進每個頁面的 iframe 裡
#[tauri::command]
pub fn html_to_image_source() -> &'static str {
    include_str!("vendor/html-to-image.min.js")
}

/// 頁面「下載」的檔案最大多少（base64 解開後）
const MAX_DOWNLOAD_BYTES: usize = 64 * 1024 * 1024;
const DEFAULT_DOWNLOAD_NAME: &str = "download";

/// 頁面給的檔名只取最後一段、換掉檔案系統不能用的字元；空的就用預設名稱
fn safe_file_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = last
        .chars()
        .map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        DEFAULT_DOWNLOAD_NAME.to_string()
    } else {
        trimmed.to_string()
    }
}

/// 頁面裡的「下載 HTML／下載 PNG」：頁面在沙箱 iframe 裡不能自己下載，改由外層送來內容（base64），
/// 這裡叫出「另存新檔」視窗讓使用者選位置再寫入。取消回 None，成功回存檔路徑
#[tauri::command]
pub async fn save_page_download(name: String, data: String) -> Result<Option<String>, String> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| format!("內容不是有效的 base64：{e}"))?;
    if bytes.len() > MAX_DOWNLOAD_BYTES {
        return Err(format!("檔案太大（{} MB），不儲存", bytes.len() / 1024 / 1024));
    }
    let picked = rfd::AsyncFileDialog::new().set_title("儲存檔案").set_file_name(safe_file_name(&name)).save_file().await;
    let Some(file) = picked else {
        return Ok(None);
    };
    std::fs::write(file.path(), bytes).map_err(|e| format!("儲存失敗：{e}"))?;
    Ok(Some(file.path().to_string_lossy().into_owned()))
}

/// 把一個頁面移到資源回收筒（刪錯了還拿得回來）；只動頁面資料夾裡的 .html
fn trash_page(roots: &[PathBuf], path: &str) -> Result<(), String> {
    let (root, page) = resolve_in(roots, path)?;
    trash::delete(&page).map_err(|e| format!("移到資源回收筒失敗：{e}"))?;
    // 專案資料夾的記錄跟著刪（只是小檔案，不必進回收筒；刪不掉也不影響）
    if let Some(name) = page.file_name() {
        let _ = std::fs::remove_file(project_record(&root, &name.to_string_lossy()));
    }
    Ok(())
}

/// 刪掉的頁面的記號一起拿掉（存不進去只是留下沒用的記號，不影響）
fn forget_marks(paths: &[String]) {
    let marks = read_marks();
    let gone: HashSet<String> = paths.iter().map(|path| mark_key(path.as_str())).collect();
    let kept: Marks = marks.iter().filter(|(key, _)| !gone.contains(*key)).map(|(key, mark)| (key.clone(), mark.clone())).collect();
    if kept.len() != marks.len() {
        let _ = write_marks(&kept);
    }
}

/// 右鍵「刪除」：移到資源回收筒
#[tauri::command]
pub async fn page_delete(path: String) -> Result<(), String> {
    trash_page(&page_roots()?, &path)?;
    forget_marks(&[path]);
    Ok(())
}

/// 批次清理：把這些頁面都移到資源回收筒。釘選的不刪（前端不會送來，這裡再擋一次）。
/// 回傳 { deleted: [刪掉的路徑], failed: [{ path, error }] }：一個失敗不擋其他的
#[tauri::command]
pub async fn pages_delete(paths: Vec<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let roots = page_roots()?;
        let marks = read_marks();
        let results: Vec<(String, Result<(), String>)> = paths
            .into_iter()
            .map(|path| {
                let is_pinned = mark_of(&marks, &path).is_some_and(|mark| mark.pinned);
                let result = if is_pinned { Err("釘選的頁面不清理".to_string()) } else { trash_page(&roots, &path) };
                (path, result)
            })
            .collect();
        let deleted: Vec<String> = results.iter().filter(|(_, result)| result.is_ok()).map(|(path, _)| path.clone()).collect();
        let failed: Vec<Value> = results.iter().filter_map(|(path, result)| result.as_ref().err().map(|error| json!({ "path": path, "error": error }))).collect();
        forget_marks(&deleted);
        Ok(json!({ "deleted": deleted, "failed": failed }))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 釘選／取消釘選、取名字（name 是空字串＝改回頁面原本的標題）；pinned、name 沒給的維持原樣
#[tauri::command]
pub async fn page_set_mark(path: String, pinned: Option<bool>, name: Option<String>) -> Result<(), String> {
    resolve_in(&page_roots()?, &path)?;
    write_marks(&with_mark(&read_marks(), &path, pinned, name.as_deref()))
}

/// 右鍵「在資料夾中顯示」：開檔案總管（Mac 是 Finder）並選到這個檔案
#[tauri::command]
pub async fn page_reveal(path: String) -> Result<(), String> {
    reveal_in_folder(&resolve_in(&page_roots()?, &path)?.1)
}

/// 開檔案總管（Mac 是 Finder）並選到這個檔案
pub(crate) fn open_folder(dir: &Path) -> Result<(), String> {
    // 只開資料夾：傳檔案進來 explorer 會直接執行它
    if !dir.is_dir() {
        return Err("找不到這個資料夾".to_string());
    }
    let program = if cfg!(windows) { "explorer" } else if cfg!(target_os = "macos") { "open" } else { "xdg-open" };
    // explorer 不認正斜線
    let target = if cfg!(windows) { dir.to_string_lossy().replace('/', "\\").into() } else { dir.as_os_str().to_owned() };
    std::process::Command::new(program).arg(target).spawn().map(drop).map_err(|e| format!("打不開資料夾：{e}"))
}

pub(crate) fn reveal_in_folder(page: &Path) -> Result<(), String> {
    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt;
        let mut command = std::process::Command::new("explorer");
        // explorer 的 /select 要整段寫在同一個參數裡，路徑也要用反斜線（canonicalize 會帶 \? 前綴，拿掉）
        command.raw_arg(format!("/select,\"{}\"", page.to_string_lossy().trim_start_matches(r"\\?\")));
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = std::process::Command::new("open");
        command.arg("-R").arg(page);
        command
    };
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let mut command = {
        let mut command = std::process::Command::new("xdg-open");
        command.arg(page.parent().unwrap_or(page));
        command
    };
    command.spawn().map(|_| ()).map_err(|e| format!("無法開啟：{e}"))
}

/// 用預設瀏覽器開這個頁面（頁面在沙箱裡不能列印成 PDF，請瀏覽器代勞）；只開頁面資料夾裡的 .html
#[tauri::command]
pub async fn page_open_external(path: String) -> Result<(), String> {
    resolve_in(&page_roots()?, &path)?;
    // 用呼叫端給的原路徑（canonicalize 後的 Windows 路徑帶 \? 前綴，系統開啟指令不一定認得）
    crate::git::open_url(&path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("pa-pages-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn download_name_is_sanitized() {
        assert_eq!(safe_file_name("報告.html"), "報告.html");
        assert_eq!(safe_file_name("..\\..\\evil/../a:b?.png"), "a_b_.png");
        assert_eq!(safe_file_name("  "), "download");
        assert_eq!(safe_file_name("..."), "download");
        assert_eq!(safe_file_name("C:\\Users\\x\\y.html"), "y.html");
    }

    #[test]
    fn title_is_read_from_head() {
        assert_eq!(title_of("<html><head><TITLE> 測試 頁面 </TITLE></head>"), "測試 頁面");
        assert_eq!(title_of("<html><head><title lang=\"zh\">A</title>"), "A");
    }

    #[test]
    fn title_missing_is_empty() {
        assert_eq!(title_of("<p>沒有標題</p>"), "");
        assert_eq!(title_of("<title>沒有結尾"), "");
    }

    #[test]
    fn only_html_inside_root_is_allowed() {
        let root = temp_root("resolve");
        let inside = root.join("a.html");
        std::fs::write(&inside, "<title>x</title>").unwrap();
        let text = root.join("a.txt");
        std::fs::write(&text, "x").unwrap();
        let outside_root = temp_root("resolve-outside");
        let outside = outside_root.join("b.html");
        std::fs::write(&outside, "x").unwrap();

        assert!(resolve_page(&root, inside.to_str().unwrap()).is_ok());
        assert!(resolve_page(&root, text.to_str().unwrap()).is_err(), "不是 .html");
        assert!(resolve_page(&root, outside.to_str().unwrap()).is_err(), "在資料夾外面");
        let dotdot = root.join("..").join(outside_root.file_name().unwrap()).join("b.html");
        assert!(resolve_page(&root, dotdot.to_str().unwrap()).is_err(), "用 .. 繞出去");
        assert!(resolve_page(&root, root.join("missing.html").to_str().unwrap()).is_err());
    }

    #[test]
    fn project_pages_are_allowed_only_inside_known_roots() {
        let legacy = temp_root("roots-legacy");
        let project = temp_root("roots-project").join(PROJECT_PAGES_DIR);
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(legacy.join("old.html"), "<title>舊</title>").unwrap();
        std::fs::write(project.join("new.html"), "<title>新</title>").unwrap();
        let stranger = temp_root("roots-stranger");
        std::fs::write(stranger.join("x.html"), "x").unwrap();
        let roots = vec![legacy.clone(), project.clone()];

        let (root, page) = resolve_in(&roots, project.join("new.html").to_str().unwrap()).unwrap();
        assert_eq!(root, project);
        assert!(page.ends_with("new.html"));
        assert!(resolve_in(&roots, legacy.join("old.html").to_str().unwrap()).is_ok());
        assert!(resolve_in(&roots, stranger.join("x.html").to_str().unwrap()).is_err(), "不認得的資料夾");
        // 專案根目錄裡其他地方的 .html 不算（只認 .answers）
        let project_root = project.parent().unwrap();
        std::fs::write(project_root.join("README.html"), "x").unwrap();
        assert!(resolve_in(&roots, project_root.join("README.html").to_str().unwrap()).is_err());
    }

    #[test]
    fn lists_pages_of_every_root_newest_first() {
        let legacy = temp_root("all-legacy");
        let project = temp_root("all-project");
        std::fs::write(legacy.join("old.html"), "<title>舊</title>").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(project.join("new.html"), "<title>新</title>").unwrap();
        let titles: Vec<String> = list_with(&[legacy, project], &Marks::default()).iter().map(|page| page["title"].as_str().unwrap().to_string()).collect();
        assert_eq!(titles, vec!["新", "舊"]);
    }

    #[test]
    fn pinned_pages_come_first_and_do_not_count_toward_the_limit() {
        let entries = vec![(5, false, "new"), (1, true, "old pinned"), (4, false, "mid"), (3, true, "pinned"), (2, false, "cut")];
        assert_eq!(ordered(entries, 2), vec!["pinned", "old pinned", "new", "mid"]);
        assert!(ordered(Vec::<(u64, bool, &str)>::new(), 2).is_empty());
    }

    #[test]
    fn marks_change_only_what_was_given_and_empty_marks_are_dropped() {
        let pinned = with_mark(&Marks::default(), "a.html", Some(true), None);
        assert_eq!(pinned["a.html"], Mark { pinned: true, name: String::new() });
        let other_spelling = with_mark(&Marks::default(), "C:\\Work\\.answers\\A.html", Some(true), None);
        assert!(mark_of(&other_spelling, "c:/work/.answers/a.html").is_some_and(|mark| mark.pinned), "斜線與大小寫不同也認得");
        let named = with_mark(&pinned, "a.html", None, Some("  架構圖  "));
        assert_eq!(named["a.html"], Mark { pinned: true, name: "架構圖".into() });
        let unpinned = with_mark(&named, "a.html", Some(false), None);
        assert_eq!(unpinned["a.html"], Mark { pinned: false, name: "架構圖".into() });
        assert!(with_mark(&unpinned, "a.html", None, Some("")).is_empty(), "沒釘選也沒取名：整筆拿掉");
        let long: String = "字".repeat(MAX_CUSTOM_NAME_CHARS + 10);
        assert_eq!(with_mark(&Marks::default(), "b.html", None, Some(&long))["b.html"].name.chars().count(), MAX_CUSTOM_NAME_CHARS);
    }

    #[test]
    fn list_puts_pinned_first_and_shows_the_custom_name() {
        let root = temp_root("marks");
        std::fs::write(root.join("old.html"), "<title>舊的</title>").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(root.join("new.html"), "<title>新的</title>").unwrap();
        let old = root.join("old.html").to_string_lossy().into_owned();
        let marks = with_mark(&with_mark(&Marks::default(), &old, Some(true), None), &old, None, Some("我的圖"));
        let pages = list_with(&[root], &marks);
        assert_eq!(pages[0]["title"], "我的圖");
        assert_eq!((pages[0]["isPinned"].as_bool(), pages[0]["isRenamed"].as_bool()), (Some(true), Some(true)));
        assert_eq!((pages[1]["title"].as_str(), pages[1]["isPinned"].as_bool()), (Some("新的"), Some(false)));
    }

    #[test]
    fn remembers_folders_newest_first_without_duplicates() {
        let known = vec!["C:\\a".to_string(), "C:\\b".to_string()];
        assert_eq!(merge_folders(&known, &["C:\\c".to_string(), "C:\\a".to_string()]), vec!["C:\\c", "C:\\a", "C:\\b"]);
        assert_eq!(merge_folders(&known, &[]), known);
        let many: Vec<String> = (0..MAX_PROJECT_FOLDERS + 5).map(|n| format!("C:\\p{n}")).collect();
        assert_eq!(merge_folders(&[], &many).len(), MAX_PROJECT_FOLDERS);
        assert!(merge_folders(&[], &["  ".to_string()]).is_empty());
    }

    #[test]
    fn list_is_newest_first_and_uses_title() {
        let root = temp_root("list");
        std::fs::write(root.join("old.html"), "<title>舊的</title>").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(root.join("new.html"), "<p>沒有標題</p>").unwrap();
        std::fs::write(root.join("ignore.txt"), "x").unwrap();

        let pages = list_with(std::slice::from_ref(&root), &Marks::default());
        let titles: Vec<&str> = pages.iter().map(|p| p["title"].as_str().unwrap()).collect();
        assert_eq!(titles, vec!["new.html", "舊的"]);
    }

    #[test]
    fn list_shows_recorded_project() {
        let root = temp_root("project");
        std::fs::write(root.join("a.html"), "<title>A</title>").unwrap();
        std::fs::write(root.join("b.html"), "<title>B</title>").unwrap();
        std::fs::write(root.join("c.html"), "<title>C</title>").unwrap();
        std::fs::create_dir_all(root.join(PROJECTS_DIR)).unwrap();
        std::fs::write(project_record(&root, "a.html"), "C:\\work\\demo-webapp\n").unwrap();
        std::fs::write(project_record(&root, "b.html"), "").unwrap();

        let pages = list_with(std::slice::from_ref(&root), &Marks::default());
        let of = |name: &str| pages.iter().find(|p| p["name"] == name).unwrap().clone();
        assert_eq!(of("a.html")["project"], "C:\\work\\demo-webapp");
        assert_eq!(of("a.html")["isProjectChecked"], true);
        assert!(of("b.html")["project"].is_null(), "查過但不知道");
        assert_eq!(of("b.html")["isProjectChecked"], true);
        assert_eq!(of("c.html")["isProjectChecked"], false, "還沒查過");
    }

    #[test]
    fn earliest_mention_wins() {
        let names = vec!["a-1.html".to_string(), "b-2.html".to_string()];
        let line = |time: &str, cwd: &str, text: &str| json!({ "timestamp": time, "cwd": cwd, "message": text }).to_string();
        let lines = vec![
            line("2026-12-12T08:00:00.000Z", "C:\\later", "看一下 a-1.html"),
            line("2026-12-12T07:00:00.000Z", "C:\\maker", "✓ C:\\pages\\a-1.html"),
            line("2026-12-12T06:00:00.000Z", "C:\\other", "沒提到頁面"),
            "不是 JSON 但提到 b-2.html".to_string(),
        ];
        let found = earliest_mentions(lines.into_iter(), &names);
        assert_eq!(found.get(&0).map(|m| m.cwd.as_str()), Some("C:\\maker"));
        assert!(!found.contains_key(&1));
    }

    #[test]
    fn find_and_record_writes_found_and_old_unknown_only() {
        let root = temp_root("find-pages");
        let projects = temp_root("find-transcripts");
        std::fs::write(root.join("found.html"), "x").unwrap();
        std::fs::write(root.join("missing.html"), "x").unwrap();
        std::fs::create_dir_all(projects.join("C--work-app")).unwrap();
        let entry = json!({ "timestamp": "2026-12-12T07:00:00.000Z", "cwd": "C:\\work\\app", "message": "✓ found.html" });
        std::fs::write(projects.join("C--work-app").join("s.jsonl"), format!("{entry}\n")).unwrap();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64;

        // 剛產生的頁面找不到：先不記，之後再查
        assert_eq!(find_and_record(&root, &projects, now), 1);
        assert_eq!(read_project(&root, "found.html").as_deref(), Some("C:\\work\\app"));
        assert_eq!(read_project(&root, "missing.html"), None);
        // 很久以前的頁面找不到：記成「不知道」，不再每次都去翻紀錄
        let later = now + UNKNOWN_AFTER.as_millis() as u64 + 1;
        assert_eq!(find_and_record(&root, &projects, later), 1);
        assert_eq!(read_project(&root, "missing.html").as_deref(), Some(""));
        assert_eq!(find_and_record(&root, &projects, later), 0);
    }
}
