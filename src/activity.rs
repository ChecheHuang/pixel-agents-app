//! 收件匣的「最近做了什麼」「用量」兩個分頁：最近 7 天有動過的對話，各自的標題、資料夾、最後一則回覆與估算用量。
//! 資料來自 Claude Code 的對話紀錄（~/.claude/projects/*/<sessionId>.jsonl）裡每則回覆附的 token 數。
//! Claude 沒有提供「每段對話佔了額度幾 %」，所以用量是估算：依價格比例加權（見 WEIGHT_*），只用來比誰用得多。
//! 成本：只在使用者打開那兩個分頁時掃；只讀修改時間在 7 天內的檔，每個檔的結果依「修改時間＋大小」快取，
//! 沒變的檔不重讀；快取也存成檔（CACHE_FILE），重開工坊不用全部重讀。要讀的檔分給幾條執行緒一起讀。
//! 逐行讀，先用字串比對挑出要的行才解析 JSON（紀錄裡有很多很大的無關行）。
//! 純計算（summarize、weighted_tokens、hour_of、recent_tokens、overview_of）不碰系統，有單元測試。

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const WINDOW_HOURS: u64 = 7 * 24;
const MS_PER_HOUR: u64 = 3_600_000;
/// 最後一則回覆只留開頭這麼多字（清單預覽用）
const REPLY_MAX_CHARS: usize = 400;
/// 最多回這麼多段對話（依最後活動時間，新的優先）
const MAX_SESSIONS: usize = 300;
/// 同時讀檔的執行緒數（第一次要讀上百 MB，一條一條讀太慢）
const READ_THREADS: usize = 4;
const CACHE_FILE: &str = if cfg!(debug_assertions) { "activity-cache-dev.json" } else { "activity-cache.json" };
// 各種 token 相對於「一般輸入」的價格比例：快取寫入 1.25、快取讀取 0.1、輸出 5
const WEIGHT_CACHE_WRITE: f64 = 1.25;
const WEIGHT_CACHE_READ: f64 = 0.1;
const WEIGHT_OUTPUT: f64 = 5.0;

/// 一個對話紀錄檔算出來的東西（跟「現在幾點」無關，所以可以快取）
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct FileSummary {
    title: Option<String>,
    cwd: Option<String>,
    last_reply: Option<String>,
    /// 每個小時（1970 起算的第幾個小時）的估算用量
    hourly: BTreeMap<u64, f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionActivity {
    session_id: String,
    title: Option<String>,
    cwd: Option<String>,
    last_reply: Option<String>,
    last_active_ms: u64,
    /// 最近 7 天的估算用量
    tokens: u64,
}

#[derive(Serialize, Deserialize)]
struct Cached {
    modified_ms: u64,
    length: u64,
    summary: FileSummary,
}

static CACHE: Mutex<Option<HashMap<PathBuf, Cached>>> = Mutex::new(None);

// ---- 純計算 ----

/// 一則回覆的估算用量
fn weighted_tokens(usage: &Value) -> f64 {
    let count = |key: &str| usage[key].as_f64().unwrap_or(0.0);
    count("input_tokens") + count("cache_creation_input_tokens") * WEIGHT_CACHE_WRITE + count("cache_read_input_tokens") * WEIGHT_CACHE_READ + count("output_tokens") * WEIGHT_OUTPUT
}

/// 1970-01-01 到這一天過了幾天（西曆；Howard Hinnant 的 days_from_civil）
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let year_of_era = y.rem_euclid(400);
    let day_of_year = (153 * (if month > 2 { month - 3 } else { month + 9 }) + 2) / 5 + day - 1;
    era * 146_097 + year_of_era * 365 + year_of_era / 4 - year_of_era / 100 + day_of_year - 719_468
}

/// 紀錄裡的時間（UTC，例如 2026-12-21T23:45:59.485Z）是 1970 起算的第幾個小時；格式不對回 None
fn hour_of(timestamp: &str) -> Option<u64> {
    let number = |range: std::ops::Range<usize>| timestamp.get(range)?.parse::<i64>().ok();
    let (year, month, day, hour) = (number(0..4)?, number(5..7)?, number(8..10)?, number(11..13)?);
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || !(0..24).contains(&hour) {
        return None;
    }
    u64::try_from(days_from_civil(year, month, day) * 24 + hour).ok()
}

fn clipped(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        return text.to_owned();
    }
    text.chars().take(max_chars).chain(std::iter::once('…')).collect()
}

/// 這一行值不值得解析：紀錄裡有很多很大、跟這裡無關的行，先用字串比對跳過
fn is_relevant(line: &str) -> bool {
    line.contains("\"type\":\"assistant\"") || line.contains("\"type\":\"ai-title\"") || line.contains("\"type\":\"custom-title\"")
}

/// 讀完一個對話紀錄（每行一個 JSON）算出摘要。
/// 同一則回覆會分成好幾行寫（每個內容區塊一行），usage 都一樣，所以依 message.id 只算一次；解析失敗的行略過
fn summarize(lines: impl Iterator<Item = String>) -> FileSummary {
    let mut summary = FileSummary::default();
    let mut counted: HashSet<String> = HashSet::new();
    for entry in lines.filter(|line| is_relevant(line)).filter_map(|line| serde_json::from_str::<Value>(&line).ok()) {
        if summary.cwd.is_none() {
            summary.cwd = entry["cwd"].as_str().map(str::to_owned);
        }
        match entry["type"].as_str() {
            Some("ai-title") => summary.title = entry["aiTitle"].as_str().map(str::to_owned).or(summary.title),
            Some("custom-title") => summary.title = entry["customTitle"].as_str().map(str::to_owned).or(summary.title),
            Some("assistant") => {
                let message = &entry["message"];
                let is_new = message["id"].as_str().is_none_or(|id| counted.insert(id.to_owned()));
                if let (true, Some(hour)) = (is_new, entry["timestamp"].as_str().and_then(hour_of)) {
                    *summary.hourly.entry(hour).or_default() += weighted_tokens(&message["usage"]);
                }
                if entry["isSidechain"] != true {
                    summary.last_reply = crate::transcript::text_of(&entry).map(|text| clipped(&text, REPLY_MAX_CHARS)).or(summary.last_reply);
                }
            }
            _ => {}
        }
    }
    summary
}

/// 最近 WINDOW_HOURS 小時內的估算用量
fn recent_tokens(hourly: &BTreeMap<u64, f64>, now_hour: u64) -> u64 {
    hourly.range(now_hour.saturating_sub(WINDOW_HOURS - 1)..).map(|(_, tokens)| tokens).sum::<f64>().round() as u64
}

/// 把各檔的摘要整理成清單：最後活動時間新的在前，最多 MAX_SESSIONS 筆
fn overview_of(files: Vec<(String, u64, FileSummary)>, now_hour: u64) -> Vec<SessionActivity> {
    let mut sessions: Vec<SessionActivity> = files
        .into_iter()
        .map(|(session_id, last_active_ms, summary)| SessionActivity {
            session_id,
            tokens: recent_tokens(&summary.hourly, now_hour),
            title: summary.title,
            cwd: summary.cwd,
            last_reply: summary.last_reply,
            last_active_ms,
        })
        .collect();
    sessions.sort_by_key(|session| std::cmp::Reverse(session.last_active_ms));
    sessions.truncate(MAX_SESSIONS);
    sessions
}

// ---- 碰系統的部分 ----

fn ms_of(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map(|elapsed| elapsed.as_millis() as u64).unwrap_or(0)
}

/// 最近 7 天有動過的對話紀錄檔：(路徑, 修改時間, 大小)
fn recent_transcripts(now: SystemTime) -> Vec<(PathBuf, u64, u64)> {
    let since = ms_of(now - Duration::from_secs(WINDOW_HOURS * 3600));
    let Some(projects) = crate::transcript::projects_dir() else { return Vec::new() };
    let Ok(folders) = std::fs::read_dir(projects) else { return Vec::new() };
    folders
        .flatten()
        .filter_map(|folder| std::fs::read_dir(folder.path()).ok())
        .flat_map(|files| files.flatten())
        .filter(|file| file.path().extension().is_some_and(|extension| extension == "jsonl"))
        .filter_map(|file| {
            let metadata = file.metadata().ok()?;
            let modified_ms = ms_of(metadata.modified().ok()?);
            (modified_ms >= since).then(|| (file.path(), modified_ms, metadata.len()))
        })
        .collect()
}

fn read_summary(path: &Path) -> FileSummary {
    match std::fs::File::open(path) {
        // 讀到一半壞掉的行（不是 UTF-8 等）就到那裡為止
        Ok(file) => summarize(BufReader::new(file).lines().map_while(Result::ok)),
        Err(_) => FileSummary::default(),
    }
}

fn load_cache() -> HashMap<PathBuf, Cached> {
    crate::platform::app_dir()
        .and_then(|dir| std::fs::read_to_string(dir.join(CACHE_FILE)).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

/// 存不了只是下次重開要重讀，不影響這次的結果
fn save_cache(cache: &HashMap<PathBuf, Cached>) {
    let Some(dir) = crate::platform::app_dir() else { return };
    if let Ok(text) = serde_json::to_string(cache) {
        let _ = std::fs::create_dir_all(&dir).and_then(|()| std::fs::write(dir.join(CACHE_FILE), text));
    }
}

/// 把要讀的檔分給幾條執行緒一起讀
fn read_all(stale: Vec<(PathBuf, u64, u64)>) -> Vec<(PathBuf, Cached)> {
    let chunk_size = stale.len().div_ceil(READ_THREADS).max(1);
    std::thread::scope(|scope| {
        let workers: Vec<_> = stale
            .chunks(chunk_size)
            .map(|chunk| scope.spawn(move || chunk.iter().map(|(path, modified_ms, length)| (path.clone(), Cached { modified_ms: *modified_ms, length: *length, summary: read_summary(path) })).collect::<Vec<_>>()))
            .collect();
        workers.into_iter().flat_map(|worker| worker.join().unwrap_or_default()).collect()
    })
}

/// 掃一次：沒變的檔用快取，變了的重讀；不在 7 天內的從快取拿掉
fn scan() -> Vec<SessionActivity> {
    let now = SystemTime::now();
    let found = recent_transcripts(now);
    // 記憶體裡沒有（剛開工坊）就讀存檔的快取
    let mut previous = CACHE.lock().ok().and_then(|mut cache| cache.take()).unwrap_or_else(load_cache);
    let (fresh, stale): (Vec<_>, Vec<_>) = found.into_iter().partition(|(path, modified_ms, length)| previous.get(path).is_some_and(|cached| cached.modified_ms == *modified_ms && cached.length == *length));
    let has_changes = !stale.is_empty();
    let next: HashMap<PathBuf, Cached> = fresh.into_iter().filter_map(|(path, ..)| previous.remove(&path).map(|cached| (path, cached))).chain(read_all(stale)).collect();
    if has_changes {
        save_cache(&next);
    }
    let files = next
        .iter()
        .filter_map(|(path, cached)| Some((path.file_stem()?.to_str()?.to_owned(), cached.modified_ms, cached.summary.clone())))
        .collect();
    if let Ok(mut cache) = CACHE.lock() {
        *cache = Some(next);
    }
    overview_of(files, ms_of(now) / MS_PER_HOUR)
}

/// 收件匣「最近做了什麼」「用量」：最近 7 天有動過的對話。頁面只在打開那兩個分頁時問，不定時輪詢
#[tauri::command]
pub async fn activity_overview() -> Result<Vec<SessionActivity>, String> {
    tauri::async_runtime::spawn_blocking(scan).await.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn assistant(id: &str, timestamp: &str, output: u64, text: &str) -> String {
        json!({ "type": "assistant", "timestamp": timestamp, "cwd": "C:\\work\\demo", "message": { "id": id, "usage": { "input_tokens": 10, "cache_creation_input_tokens": 100, "cache_read_input_tokens": 1000, "output_tokens": output }, "content": [{ "type": "text", "text": text }] } }).to_string()
    }

    #[test]
    fn hour_of_matches_known_instants() {
        assert_eq!(hour_of("1970-01-01T00:59:59.000Z"), Some(0));
        assert_eq!(hour_of("1970-01-02T03:00:00Z"), Some(27));
        // 2026-12-21T23:45:59Z = 1797896759 秒
        assert_eq!(hour_of("2026-12-21T23:45:59.485Z"), Some(1_797_896_759 / 3600));
        assert_eq!(hour_of("2024-02-29T12:00:00Z"), Some(1_709_208_000 / 3600));
        assert_eq!(hour_of("not a time"), None);
        assert_eq!(hour_of("2026-13-01T00:00:00Z"), None);
    }

    #[test]
    fn weighted_tokens_follows_price_ratios() {
        let usage = json!({ "input_tokens": 10, "cache_creation_input_tokens": 100, "cache_read_input_tokens": 1000, "output_tokens": 20 });
        assert_eq!(weighted_tokens(&usage), 10.0 + 125.0 + 100.0 + 100.0);
        assert_eq!(weighted_tokens(&json!(null)), 0.0);
    }

    #[test]
    fn summarize_counts_each_message_once_and_keeps_latest_title_and_reply() {
        let lines = vec![
            json!({ "type": "ai-title", "aiTitle": "舊標題" }).to_string(),
            assistant("m1", "2026-12-21T01:00:00Z", 20, "第一則"),
            // 同一則回覆的第二個區塊：usage 一樣，不能重複算
            assistant("m1", "2026-12-21T01:00:01Z", 20, "第一則的第二塊"),
            "{ 這行壞掉了".to_string(),
            json!({ "type": "api-request-blob", "data": "很大的無關資料" }).to_string(),
            assistant("m2", "2026-12-21T02:30:00Z", 40, "最後一則"),
            json!({ "type": "assistant", "isSidechain": true, "timestamp": "2026-12-21T02:40:00Z", "message": { "id": "m3", "usage": { "output_tokens": 2 }, "content": [{ "type": "text", "text": "子代理說的" }] } }).to_string(),
            json!({ "type": "ai-title", "aiTitle": "新標題" }).to_string(),
        ];
        let summary = summarize(lines.into_iter());
        assert_eq!(summary.title.as_deref(), Some("新標題"));
        assert_eq!(summary.cwd.as_deref(), Some("C:\\work\\demo"));
        assert_eq!(summary.last_reply.as_deref(), Some("最後一則"));
        let first = hour_of("2026-12-21T01:00:00Z").unwrap();
        // m1 算一次（335）；m2（435）與子代理 m3（10）在下一個小時
        assert_eq!(summary.hourly, BTreeMap::from([(first, 335.0), (first + 1, 445.0)]));
    }

    #[test]
    fn summarize_clips_long_reply() {
        let summary = summarize(std::iter::once(assistant("m1", "2026-12-21T01:00:00Z", 1, &"字".repeat(REPLY_MAX_CHARS + 50))));
        assert_eq!(summary.last_reply.unwrap().chars().count(), REPLY_MAX_CHARS + 1);
    }

    #[test]
    fn recent_tokens_only_counts_the_window() {
        let now_hour = 10_000;
        let hourly = BTreeMap::from([(now_hour - WINDOW_HOURS, 1000.0), (now_hour - WINDOW_HOURS + 1, 10.0), (now_hour, 5.4)]);
        assert_eq!(recent_tokens(&hourly, now_hour), 15);
        assert_eq!(recent_tokens(&BTreeMap::new(), now_hour), 0);
    }

    #[test]
    fn overview_sorts_newest_first() {
        let summary = |tokens: f64| FileSummary { hourly: BTreeMap::from([(100, tokens)]), ..FileSummary::default() };
        let sessions = overview_of(vec![("old".into(), 1, summary(5.0)), ("new".into(), 9, summary(7.0))], 100);
        assert_eq!(sessions.iter().map(|s| (s.session_id.as_str(), s.tokens)).collect::<Vec<_>>(), [("new", 7), ("old", 5)]);
    }
}
