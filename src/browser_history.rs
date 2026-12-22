//! 內建瀏覽器的瀏覽紀錄與「最近關閉的分頁」（工具列的 🕘、Ctrl+H、Ctrl+Shift+T，見 dist/browser-window.html）。
//! 所有組（使用者自己的、每個 Claude 的）的分頁都記，標上是誰的分頁。
//! 瀏覽紀錄存在 app 資料夾的 browser-history.json（最多 MAX_HISTORY 筆）；網頁一直換頁時不能每次都寫檔，所以變動後等 SAVE_DELAY 才寫一次。
//! 最近關閉的分頁只放記憶體（跟 Chrome 一樣，主要是關錯了馬上要找回來）。
//! 不想留紀錄的網站可以排除（面板每筆的 🚫）：那個網站與它的子網域之後都不記，已經記的一併清掉；名單存在 EXCLUDED_FILE。
//! 開發版用自己的檔（檔名多 -dev）：兩個版本同時開著時各寫各的，不會互相蓋掉。
//! 下面的純計算（record_visit、retitle、push_closed、matching、host_of、is_excluded…）不碰系統，有單元測試；碰系統的只有讀寫檔與讀現在時間。

use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

const HISTORY_FILE: &str = if cfg!(debug_assertions) { "browser-history-dev.json" } else { "browser-history.json" };
const EXCLUDED_FILE: &str = if cfg!(debug_assertions) { "browser-history-excluded-dev.json" } else { "browser-history-excluded.json" };
const MAX_HISTORY: usize = 1000;
const MAX_CLOSED: usize = 25;
// 面板一次列出的瀏覽紀錄筆數（搜尋時也一樣）：DOM 不要一次塞上千筆
const LIST_LIMIT: usize = 200;
// 標題常在載入完成之後才到：只往回找這麼多筆同網址的來補標題，找不到就算了
const RETITLE_LOOKBACK: usize = 10;
const SAVE_DELAY: Duration = Duration::from_secs(3);

/// 瀏覽紀錄或關掉的分頁裡的一筆。owner 是誰的分頁（空字串＝使用者自己的），at 是 Unix 毫秒
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Visit {
    pub url: String,
    pub title: String,
    pub owner: String,
    pub at: u64,
}

// 新的在前面
static HISTORY: Mutex<Option<Vec<Visit>>> = Mutex::new(None);
static CLOSED: Mutex<Vec<Visit>> = Mutex::new(Vec::new());
static SAVE_PENDING: AtomicBool = AtomicBool::new(false);
// 不記錄的網站（主機名稱，小寫）
static EXCLUDED: Mutex<Option<Vec<String>>> = Mutex::new(None);

// ---- 純計算 ----

/// 只記一般網頁（about:blank、data: 之類不記）
pub fn is_recordable(url: &str) -> bool {
    url.starts_with("http://") || url.starts_with("https://")
}

/// 記一筆造訪：最新一筆是同一個網址就只更新時間（重新整理、同頁的 pushState 不會洗版），標題沒給就留原本的
fn record_visit(history: &[Visit], visit: Visit) -> Vec<Visit> {
    let rest = match history.first() {
        Some(latest) if latest.url == visit.url => &history[1..],
        _ => history,
    };
    let title = match (visit.title.is_empty(), history.first()) {
        (true, Some(latest)) if latest.url == visit.url => latest.title.clone(),
        _ => visit.title.clone(),
    };
    std::iter::once(Visit { title, ..visit }).chain(rest.iter().cloned()).take(MAX_HISTORY).collect()
}

/// 網頁標題到了：補到最近幾筆裡同網址的那一筆（沒有就不動，回傳 None 表示沒變）
fn retitle(history: &[Visit], url: &str, title: &str) -> Option<Vec<Visit>> {
    let position = history.iter().take(RETITLE_LOOKBACK).position(|visit| visit.url == url)?;
    if title.is_empty() || history[position].title == title {
        return None;
    }
    Some(history.iter().enumerate().map(|(index, visit)| if index == position { Visit { title: title.to_string(), ..visit.clone() } } else { visit.clone() }).collect())
}

/// 把關掉的分頁放到最前面（tabs 依原本的順序，最後一個會排在最前面，像 Chrome 一樣先重開最後關的）
fn push_closed(closed: &[Visit], tabs: &[Visit]) -> Vec<Visit> {
    tabs.iter().rev().filter(|tab| is_recordable(&tab.url)).chain(closed.iter()).take(MAX_CLOSED).cloned().collect()
}

/// 標題或網址含有 query 的（不分大小寫）；query 空白就全部，最多 limit 筆
fn matching<'a>(visits: &'a [Visit], query: &str, limit: usize) -> Vec<&'a Visit> {
    let needle = query.trim().to_lowercase();
    visits
        .iter()
        .filter(|visit| needle.is_empty() || visit.title.to_lowercase().contains(&needle) || visit.url.to_lowercase().contains(&needle))
        .take(limit)
        .collect()
}

/// 拿掉網址與時間都對得上的那一筆（面板的單筆 ✕；用網址＋時間認，面板開著時清單又多了新的也不會刪錯）
fn without(visits: &[Visit], url: &str, at: u64) -> Vec<Visit> {
    visits.iter().filter(|visit| !(visit.url == url && visit.at == at)).cloned().collect()
}

/// 網址的主機名稱（小寫）；不是一般網址就沒有
fn host_of(url: &str) -> Option<String> {
    tauri::Url::parse(url).ok()?.host_str().map(str::to_lowercase)
}

/// 這個網址的網站有沒有被排除：主機名稱一樣，或是被排除網站的子網域（排除 example.com 也排除 www.example.com）
fn is_excluded(excluded: &[String], url: &str) -> bool {
    host_of(url).is_some_and(|host| excluded.iter().any(|site| host == *site || host.ends_with(&format!(".{site}"))))
}

/// 拿掉被排除網站的紀錄
fn without_excluded(visits: &[Visit], excluded: &[String]) -> Vec<Visit> {
    visits.iter().filter(|visit| !is_excluded(excluded, &visit.url)).cloned().collect()
}

/// 名單加一個網站（已經有就不重複），照字母排好
fn with_site(excluded: &[String], site: &str) -> Vec<String> {
    let mut next: Vec<String> = excluded.iter().filter(|existing| existing.as_str() != site).cloned().chain(std::iter::once(site.to_string())).collect();
    next.sort();
    next
}

// ---- 碰系統的部分 ----

fn load_excluded() -> Vec<String> {
    crate::platform::app_dir()
        .and_then(|dir| std::fs::read_to_string(dir.join(EXCLUDED_FILE)).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// 目前不記錄的網站（第一次用到才讀檔）
fn excluded_sites() -> Vec<String> {
    EXCLUDED.lock().map(|mut excluded| excluded.get_or_insert_with(load_excluded).clone()).unwrap_or_default()
}

/// 換掉名單並存檔（很少發生，直接寫）
fn save_excluded(sites: Vec<String>) -> Result<(), String> {
    let dir = crate::platform::app_dir().ok_or("找不到小程式資料夾")?;
    let text = serde_json::to_string(&sites).map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(dir.join(EXCLUDED_FILE), text)).map_err(|e| format!("名單存不了：{e}"))?;
    *EXCLUDED.lock().map_err(|e| e.to_string())? = Some(sites);
    Ok(())
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_millis() as u64)
}

fn load() -> Vec<Visit> {
    crate::platform::app_dir()
        .and_then(|dir| std::fs::read_to_string(dir.join(HISTORY_FILE)).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// 第一次用到才讀檔
fn with_history<T>(f: impl FnOnce(&mut Vec<Visit>) -> T) -> Option<T> {
    HISTORY.lock().ok().map(|mut history| f(history.get_or_insert_with(load)))
}

/// 變動後等一下才寫檔：這段時間內再有變動就併在同一次寫入
fn schedule_save() {
    if SAVE_PENDING.swap(true, Ordering::SeqCst) {
        return;
    }
    std::thread::spawn(|| {
        std::thread::sleep(SAVE_DELAY);
        SAVE_PENDING.store(false, Ordering::SeqCst);
        let Some(text) = with_history(|history| serde_json::to_string(history)).and_then(Result::ok) else { return };
        let Some(dir) = crate::platform::app_dir() else { return };
        // 先寫暫存檔再換名，寫到一半當掉也不會把舊紀錄弄壞
        let temp = dir.join(format!("{HISTORY_FILE}.tmp"));
        let saved = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(&temp, text)).and_then(|()| std::fs::rename(&temp, dir.join(HISTORY_FILE)));
        if let Err(error) = saved {
            eprintln!("瀏覽紀錄存不了：{error}");
        }
    });
}

/// 網頁載入完成：記一筆
pub fn note_visit(url: &str, title: &str, owner: &str) {
    if !is_recordable(url) || is_excluded(&excluded_sites(), url) {
        return;
    }
    let visit = Visit { url: url.to_string(), title: title.to_string(), owner: owner.to_string(), at: now_ms() };
    with_history(|history| *history = record_visit(history, visit));
    schedule_save();
}

/// 網頁標題變了：補進剛記的那一筆
pub fn note_title(url: &str, title: &str) {
    let changed = with_history(|history| retitle(history, url, title).map(|next| *history = next)).flatten();
    if changed.is_some() {
        schedule_save();
    }
}

/// 分頁被關掉（使用者按 ✕、session 結束整組收掉）：記進最近關閉的分頁
pub fn note_closed(tabs: &[Visit]) {
    let tabs = without_excluded(tabs, &excluded_sites());
    if let Ok(mut closed) = CLOSED.lock() {
        *closed = push_closed(&closed, &tabs);
    }
}

/// 一筆關掉的分頁（at 用現在時間）
pub fn closed_tab(url: String, title: String, owner: String) -> Visit {
    Visit { url, title, owner, at: now_ms() }
}

/// 拿走最近關閉的第 index 筆（預設最新那筆），要重開它
pub fn take_closed(index: Option<usize>) -> Option<Visit> {
    let mut closed = CLOSED.lock().ok()?;
    let index = index.unwrap_or(0);
    (index < closed.len()).then(|| closed.remove(index))
}

/// 面板裡單筆的 ✕：kind 是 "history"（瀏覽紀錄）或 "closed"（最近關閉的分頁）
#[tauri::command]
pub async fn browser_history_remove(kind: String, url: String, at: u64) -> Result<(), String> {
    match kind.as_str() {
        "history" => {
            with_history(|history| *history = without(history, &url, at));
            schedule_save();
        }
        "closed" => {
            if let Ok(mut closed) = CLOSED.lock() {
                *closed = without(&closed, &url, at);
            }
        }
        other => return Err(format!("不認得的清單：{other}")),
    }
    Ok(())
}

/// 面板每筆的 🚫：這個網站之後都不記，已經記的（瀏覽紀錄與最近關閉的分頁）也清掉。回傳被排除的主機名稱
#[tauri::command]
pub async fn browser_history_exclude(url: String) -> Result<String, String> {
    let site = host_of(&url).ok_or("這個網址沒有網站名稱")?;
    let sites = with_site(&excluded_sites(), &site);
    save_excluded(sites.clone())?;
    with_history(|history| *history = without_excluded(history, &sites));
    if let Ok(mut closed) = CLOSED.lock() {
        *closed = without_excluded(&closed, &sites);
    }
    schedule_save();
    Ok(site)
}

/// 面板「不記錄的網站」裡的 ✕：恢復記錄這個網站（之前清掉的紀錄不會回來）
#[tauri::command]
pub async fn browser_history_include(site: String) -> Result<(), String> {
    save_excluded(excluded_sites().into_iter().filter(|existing| *existing != site).collect())
}

/// 面板的「清除瀏覽紀錄」：瀏覽紀錄與最近關閉的分頁都清掉
#[tauri::command]
pub async fn browser_history_clear() {
    with_history(Vec::clear);
    if let Ok(mut closed) = CLOSED.lock() {
        closed.clear();
    }
    schedule_save();
}

/// 工具列 🕘 面板要的資料：最近關閉的分頁與瀏覽紀錄（都依 query 篩選）
#[tauri::command]
pub async fn browser_history_list(query: Option<String>) -> Value {
    let query = query.unwrap_or_default();
    // 帶上在完整清單裡的位置：篩選過後重開（browser_reopen_closed）才不會拿錯
    let closed: Vec<Value> = CLOSED
        .lock()
        .map(|closed| {
            let shown = matching(&closed, &query, MAX_CLOSED);
            closed.iter().enumerate().filter(|(_, visit)| shown.contains(visit)).map(|(index, visit)| json!({ "index": index, "visit": visit })).collect()
        })
        .unwrap_or_default();
    let history: Vec<Visit> = tauri::async_runtime::spawn_blocking(move || with_history(|history| matching(history, &query, LIST_LIMIT).into_iter().cloned().collect()).unwrap_or_default())
        .await
        .unwrap_or_default();
    json!({ "closed": closed, "history": history, "excluded": excluded_sites() })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn visit(url: &str, title: &str, at: u64) -> Visit {
        Visit { url: url.to_string(), title: title.to_string(), owner: String::new(), at }
    }

    #[test]
    fn record_visit_puts_newest_first() {
        let history = record_visit(&[visit("https://a/", "A", 1)], visit("https://b/", "B", 2));
        assert_eq!(history.iter().map(|v| v.url.as_str()).collect::<Vec<_>>(), ["https://b/", "https://a/"]);
    }

    #[test]
    fn record_visit_merges_same_url_and_keeps_title() {
        let history = record_visit(&[visit("https://a/", "A", 1)], visit("https://a/", "", 5));
        assert_eq!(history, vec![visit("https://a/", "A", 5)]);
    }

    #[test]
    fn record_visit_caps_length() {
        let full: Vec<Visit> = (0..MAX_HISTORY as u64).map(|i| visit(&format!("https://{i}/"), "", i)).collect();
        let history = record_visit(&full, visit("https://new/", "", 9999));
        assert_eq!(history.len(), MAX_HISTORY);
        assert_eq!(history[0].url, "https://new/");
    }

    #[test]
    fn retitle_fills_recent_entry_only() {
        let history = vec![visit("https://b/", "", 2), visit("https://a/", "", 1)];
        let next = retitle(&history, "https://a/", "A").unwrap();
        assert_eq!(next[1].title, "A");
        assert_eq!(retitle(&next, "https://a/", "A"), None);
        assert_eq!(retitle(&history, "https://zzz/", "Z"), None);
    }

    #[test]
    fn push_closed_reopens_last_closed_first_and_skips_blank() {
        let closed = push_closed(&[visit("https://old/", "", 0)], &[visit("https://a/", "", 1), visit("about:blank", "", 1), visit("https://b/", "", 1)]);
        assert_eq!(closed.iter().map(|v| v.url.as_str()).collect::<Vec<_>>(), ["https://b/", "https://a/", "https://old/"]);
    }

    #[test]
    fn without_removes_only_exact_entry() {
        let visits = vec![visit("https://a/", "", 1), visit("https://a/", "", 2)];
        assert_eq!(without(&visits, "https://a/", 2), vec![visit("https://a/", "", 1)]);
    }

    #[test]
    fn matching_is_case_insensitive_on_title_and_url() {
        let visits = vec![visit("https://github.com/", "GitHub", 1), visit("https://google.com/", "Google", 2)];
        assert_eq!(matching(&visits, "github", 10).len(), 1);
        assert_eq!(matching(&visits, "GOOGLE.com", 10).len(), 1);
        assert_eq!(matching(&visits, "  ", 1).len(), 1);
    }

    #[test]
    fn excluded_site_covers_subdomains_but_not_lookalikes() {
        let excluded = vec!["example.com".to_string()];
        assert!(is_excluded(&excluded, "https://example.com/a"));
        assert!(is_excluded(&excluded, "https://WWW.Example.com:8443/b?c=1"));
        assert!(!is_excluded(&excluded, "https://notexample.com/"));
        assert!(!is_excluded(&excluded, "https://example.com.evil.test/"));
        assert!(!is_excluded(&excluded, "about:blank"));
        assert!(!is_excluded(&[], "https://example.com/"));
    }

    #[test]
    fn without_excluded_drops_only_that_site() {
        let visits = vec![visit("https://a.test/1", "", 1), visit("https://sub.b.test/", "", 2), visit("https://c.test/", "", 3)];
        let kept = without_excluded(&visits, &["b.test".to_string()]);
        assert_eq!(kept.iter().map(|v| v.url.as_str()).collect::<Vec<_>>(), ["https://a.test/1", "https://c.test/"]);
    }

    #[test]
    fn with_site_is_sorted_and_has_no_duplicates() {
        let sites = with_site(&["b.test".to_string()], "a.test");
        assert_eq!(sites, ["a.test", "b.test"]);
        assert_eq!(with_site(&sites, "b.test"), ["a.test", "b.test"]);
    }
}
