//! `~/.pixel-agents/*.json` 的原子寫入與「別人改了」的監看：`jsonFileWatcher.ts`。
//!
//! **不照搬 TS 的輪詢**：TS 是 `fs.watch`＋每 `JSON_FILE_POLL_INTERVAL_MS`（2 秒）`statSync` 一次，因為 Node 的
//! fs.watch 在 Windows／macOS 不可靠、檔案不存在時掛不上。Rust 版用 notify 監看**所在資料夾**（非遞迴），
//! 只處理檔名相符的事件；這樣檔案還不存在、或被 rename 取代（我們自己與另一個 server 都是寫暫存檔再 rename）
//! 也收得到，閒置時零成本。
//!
//! 「是我們自己寫的」：[`write_json_atomic`] 寫完後通知同一路徑的所有監看器記下新的修改時間，之後修改時間
//! 沒有更新的事件就忽略（TS 的 ownWriteMarks）。這張表是程序層級的共用狀態，用 `Mutex` 包住。
//! 一次寫入 notify 會送好幾個事件：先等 [`DEBOUNCE_MS`] 把同一波事件收齊，再比對修改時間，只回報一次；
//! JSON 讀不懂（寫到一半的手動編輯）記 log 並跳過。
//!
//! 跟 TS 的小差別：TS 只在「修改時間變新」時回報（`mtime <= lastMtime` 就略過）；這裡是「修改時間跟上次不同」
//! 就回報，所以從備份還原（修改時間變舊）也收得到。自己的寫入照樣不會回報（記號就是那次寫入的修改時間）。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime};

use notify::{RecursiveMode, Watcher};
use serde_json::Value;

use crate::core::world::{RuntimeHandle, World};

/// 同一次寫入（寫暫存檔＋rename）notify 會送好幾個事件；等這麼久沒有新事件才去看檔案。
pub const DEBOUNCE_MS: u64 = 100;

/// 暫存檔的副檔名。
const TMP_SUFFIX: &str = ".tmp";

/// 寫暫存檔（`<檔名>.<pid>.<序號>.tmp`）再 rename，必要時建立資料夾；2 格縮排（跟 Node 的 `JSON.stringify(v, null, 2)` 相同）。
/// 失敗時不標記「自己寫的」（不然會吞掉下一次真正的外部修改）。
pub fn write_json_atomic(path: &Path, value: &Value) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = to_js_json(&js_key_order(value));
    let tmp = tmp_path_for(path);
    std::fs::write(&tmp, text)?;
    if let Err(error) = std::fs::rename(&tmp, path) {
        // 檔名每次不同，留著不會被下一次蓋掉；清不掉就算了，回報原本的錯誤
        let _ = std::fs::remove_file(&tmp);
        return Err(error);
    }
    mark_own_write(path);
    Ok(())
}

/// `JSON.stringify(value, null, 2)` 的輸出。serde_json 的 pretty 也是 2 格縮排、`": "` 分隔，空物件／空陣列寫成
/// `{}`／`[]`，跟 Node 一樣。數字：從 JSON 讀進來的整數保持整數；呼叫端自己產生的 f64 要先用 [`js_number`] 轉。
pub fn to_js_json(value: &Value) -> String {
    // Value 只有字串 key 的物件，序列化不會失敗；真的失敗是 serde_json 的 bug，寫成 "null" 也不能接受，所以 expect。
    serde_json::to_string_pretty(value).expect("serde_json::Value 一定能序列化")
}

/// JS 的數字寫法：整數值的 f64 寫成整數（`42` 而不是 `42.0`），其他照原樣；NaN／無限大照 JSON.stringify 寫 null。
pub fn js_number(number: f64) -> Value {
    const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;
    if !number.is_finite() {
        return Value::Null;
    }
    if number.fract() == 0.0 && number.abs() <= MAX_SAFE_INTEGER {
        // 上面已確認是安全範圍內的整數，轉 i64 不會失真。
        return Value::from(number as i64);
    }
    serde_json::Number::from_f64(number).map(Value::Number).unwrap_or(Value::Null)
}

/// JS 物件的 key 順序：像陣列索引的 key（`"0"`、`"12"`，非負整數、沒有前導零）依數字由小到大排在最前面，
/// 其他 key 照加入順序。Node 寫出的每個物件都是這個順序（例如座位表 `{"2":..,"10":..}`），Rust 照做才會一樣。
pub fn js_key_order(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut indexed: Vec<(u32, &String, &Value)> =
                map.iter().filter_map(|(k, v)| array_index_key(k).map(|i| (i, k, v))).collect();
            indexed.sort_by_key(|(i, _, _)| *i);
            let others = map.iter().filter(|(k, _)| array_index_key(k).is_none());
            Value::Object(
                indexed
                    .into_iter()
                    .map(|(_, k, v)| (k, v))
                    .chain(others)
                    .map(|(k, v)| (k.clone(), js_key_order(v)))
                    .collect(),
            )
        }
        Value::Array(list) => Value::Array(list.iter().map(js_key_order).collect()),
        other => other.clone(),
    }
}

/// JS 的陣列索引：0 到 2^32-2 的正規十進位寫法。
fn array_index_key(key: &str) -> Option<u32> {
    let is_canonical = key == "0" || (!key.starts_with('0') && !key.is_empty() && key.bytes().all(|b| b.is_ascii_digit()));
    key.parse::<u32>().ok().filter(|i| is_canonical && *i != u32::MAX)
}

/// 每次寫入各用各的暫存檔：正式版與開發版各有自己的 server，共用檔名時一邊會把另一邊的暫存檔 rename 走。
fn tmp_path_for(path: &Path) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let mut name = path.as_os_str().to_owned();
    name.push(format!(".{}.{}{TMP_SUFFIX}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    PathBuf::from(name)
}

/// 讀並解析一個 JSON 檔；不存在是 `Ok(None)`。
pub fn read_json_file(path: &Path) -> std::io::Result<Option<Value>> {
    match std::fs::read_to_string(path) {
        Ok(text) => serde_json::from_str(strip_bom(&text))
            .map(Some)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidData, error)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

/// 手動用記事本存的檔可能帶 UTF-8 BOM；Node 的 JSON.parse 遇到 BOM 會失敗，這裡寬鬆一點直接去掉。
fn strip_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

// ── 自己寫入的記號 ──────────────────────────────────────────

/// 一個監看器記得的「上次看過的修改時間」（自己寫入時也更新它）。
type LastSeen = Arc<Mutex<Option<SystemTime>>>;

struct Mark {
    id: u64,
    last_seen: LastSeen,
}

fn marks() -> &'static Mutex<HashMap<PathBuf, Vec<Mark>>> {
    static MARKS: OnceLock<Mutex<HashMap<PathBuf, Vec<Mark>>>> = OnceLock::new();
    MARKS.get_or_init(|| Mutex::new(HashMap::new()))
}

fn next_mark_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

fn modified_time(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).and_then(|meta| meta.modified()).ok()
}

/// 鎖被毒化（持有鎖的執行緒 panic）時照樣拿來用：裡面只有修改時間與清單，不會處於半套狀態。
fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn mark_own_write(path: &Path) {
    let registry = lock(marks());
    let Some(watchers) = registry.get(path) else { return };
    let mtime = modified_time(path);
    watchers.iter().for_each(|mark| *lock(&mark.last_seen) = mtime);
}

fn register_mark(path: &Path, last_seen: LastSeen) -> u64 {
    let id = next_mark_id();
    lock(marks()).entry(path.to_path_buf()).or_default().push(Mark { id, last_seen });
    id
}

fn unregister_mark(path: &Path, id: u64) {
    let mut registry = lock(marks());
    let Some(watchers) = registry.get_mut(path) else { return };
    watchers.retain(|mark| mark.id != id);
    if watchers.is_empty() {
        registry.remove(path);
    }
}

// ── 監看 ────────────────────────────────────────────────────

/// 外部修改時在 World 執行緒上執行（拿到解析好的 JSON；驗證是呼叫端的事）。
pub type OnExternalChange = Box<dyn Fn(&mut World, Value) + Send + Sync>;

type SharedOnChange = Arc<dyn Fn(&mut World, Value) + Send + Sync>;

pub struct WatchJsonFile {
    pub path: PathBuf,
    /// 只用於 log（`layout`、`character profiles`……）。
    pub label: &'static str,
    pub runtime: RuntimeHandle,
    pub on_change: OnExternalChange,
}

/// drop 就停止監看。
pub struct JsonFileWatcher {
    path: PathBuf,
    mark_id: u64,
    /// drop 它會關掉 notify 的執行緒，連帶讓事件 channel 斷開，我們的檢查執行緒也就結束。
    _watcher: notify::RecommendedWatcher,
}

impl Drop for JsonFileWatcher {
    fn drop(&mut self) {
        unregister_mark(&self.path, self.mark_id);
    }
}

/// 檔名比對：Windows 的檔名不分大小寫。
fn same_file_name(a: &std::ffi::OsStr, b: &std::ffi::OsStr) -> bool {
    if cfg!(windows) {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    } else {
        a == b
    }
}

pub fn watch_json_file(request: WatchJsonFile) -> notify::Result<JsonFileWatcher> {
    let WatchJsonFile { path, label, runtime, on_change } = request;
    let dir = path
        .parent()
        .map(Path::to_path_buf)
        .ok_or_else(|| notify::Error::generic("監看的檔案沒有所在資料夾"))?;
    let file_name = path
        .file_name()
        .map(std::ffi::OsStr::to_owned)
        .ok_or_else(|| notify::Error::generic("監看的路徑沒有檔名"))?;
    // 資料夾不存在就掛不上監看；~/.pixel-agents 本來就會被 server 建立，先建好無妨。
    std::fs::create_dir_all(&dir).map_err(notify::Error::io)?;

    let last_seen: LastSeen = Arc::new(Mutex::new(modified_time(&path)));
    let mark_id = register_mark(&path, Arc::clone(&last_seen));

    let (tx, rx) = mpsc::channel::<()>();
    let watched_name = file_name.clone();
    let watcher_result = notify::recommended_watcher(move |event: notify::Result<notify::Event>| match event {
        Ok(event) => {
            let touches_file = event
                .paths
                .iter()
                .filter_map(|p| p.file_name())
                .any(|name| same_file_name(name, &watched_name));
            if touches_file {
                // 檢查執行緒已經結束（監看器正在 drop）時送不出去，沒關係。
                let _ = tx.send(());
            }
        }
        Err(error) => eprintln!("[Pixel Agents] 監看 {label} 出錯：{error}"),
    });
    let mut watcher = match watcher_result {
        Ok(watcher) => watcher,
        Err(error) => {
            unregister_mark(&path, mark_id);
            return Err(error);
        }
    };
    if let Err(error) = watcher.watch(&dir, RecursiveMode::NonRecursive) {
        unregister_mark(&path, mark_id);
        return Err(error);
    }

    let check = ChangeCheck { path: path.clone(), label, runtime, on_change: Arc::from(on_change), last_seen };
    let spawned = std::thread::Builder::new()
        .name(format!("pixel-agents-watch-{label}"))
        .spawn(move || run_check_loop(&rx, &check));
    if let Err(error) = spawned {
        unregister_mark(&path, mark_id);
        return Err(notify::Error::io(error));
    }
    Ok(JsonFileWatcher { path, mark_id, _watcher: watcher })
}

struct ChangeCheck {
    path: PathBuf,
    label: &'static str,
    runtime: RuntimeHandle,
    on_change: SharedOnChange,
    last_seen: LastSeen,
}

/// 等事件 → 收齊同一波 → 看一次檔案。channel 斷開（監看器 drop）就結束。閒置時阻塞在 recv，不吃 CPU。
fn run_check_loop(rx: &mpsc::Receiver<()>, check: &ChangeCheck) {
    while rx.recv().is_ok() {
        let debounce = Duration::from_millis(DEBOUNCE_MS);
        loop {
            match rx.recv_timeout(debounce) {
                Ok(()) => continue,
                Err(mpsc::RecvTimeoutError::Timeout) => break,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            }
        }
        if !check_for_change(check) {
            return;
        }
    }
}

/// 回傳 false 代表 World 已經結束，不必再看了。
fn check_for_change(check: &ChangeCheck) -> bool {
    let Some(mtime) = modified_time(&check.path) else { return true };
    {
        let mut last = lock(&check.last_seen);
        if *last == Some(mtime) {
            return true;
        }
        // 先記下：讀不懂的半成品不重試，等下一次修改（跟 TS 一樣）。
        *last = Some(mtime);
    }
    let value = match read_json_file(&check.path) {
        Ok(Some(value)) => value,
        Ok(None) => return true,
        Err(error) => {
            eprintln!("[Pixel Agents] 讀 {} 檔失敗：{error}", check.label);
            return true;
        }
    };
    eprintln!("[Pixel Agents] 偵測到外部修改：{}", check.label);
    let on_change = Arc::clone(&check.on_change);
    check.runtime.exec(move |world| on_change(world, value)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::world::test_support::test_world;
    use serde_json::json;
    use std::time::Instant;

    const WAIT_LIMIT: Duration = Duration::from_secs(5);
    /// 自己的寫入要等多久確認「沒有回報」：遠大於 DEBOUNCE_MS。
    const QUIET_WAIT: Duration = Duration::from_millis(600);

    struct Fixture {
        _dir: tempfile::TempDir,
        file: PathBuf,
        world: World,
        seen: Arc<Mutex<Vec<Value>>>,
    }

    #[test]
    fn concurrent_writers_to_the_same_file_all_succeed() {
        // 正式版與開發版各有自己的 server，會同時寫 ~/.pixel-agents 底下的同一個檔
        let dir = tempfile::tempdir().expect("暫存資料夾");
        let file = dir.path().join("shared.json");
        let failures: Vec<String> = std::thread::scope(|scope| {
            let writers: Vec<_> = (0..4)
                .map(|writer| {
                    let file = &file;
                    scope.spawn(move || {
                        (0..200).filter_map(|round| write_json_atomic(file, &json!({ "writer": writer, "round": round })).err().map(|error| error.to_string())).collect::<Vec<_>>()
                    })
                })
                .collect();
            writers.into_iter().flat_map(|writer| writer.join().expect("寫入執行緒沒有 panic")).collect()
        });
        assert!(failures.is_empty(), "{} 次寫入失敗，例如 {:?}", failures.len(), failures.first());
        assert_eq!(std::fs::read_dir(dir.path()).expect("列得出來").count(), 1, "暫存檔沒有留下");
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().expect("暫存資料夾");
        let file = dir.path().join("data.json");
        std::fs::write(&file, r#"{"n":0}"#).expect("寫得進去");
        Fixture { _dir: dir, file, world: test_world(), seen: Arc::new(Mutex::new(Vec::new())) }
    }

    fn watch(fixture: &Fixture, seen: &Arc<Mutex<Vec<Value>>>) -> JsonFileWatcher {
        let seen = Arc::clone(seen);
        watch_json_file(WatchJsonFile {
            path: fixture.file.clone(),
            label: "test",
            runtime: fixture.world.handle(),
            on_change: Box::new(move |_, value| lock(&seen).push(value)),
        })
        .expect("掛得上監看")
    }

    /// 一直跑 World 的佇列直到收到 `expected` 筆或逾時。
    fn wait_for(world: &mut World, seen: &Arc<Mutex<Vec<Value>>>, expected: usize) {
        let start = Instant::now();
        while start.elapsed() < WAIT_LIMIT {
            world.run_queued_jobs();
            if lock(seen).len() >= expected {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn settle(world: &mut World) {
        std::thread::sleep(QUIET_WAIT);
        world.run_queued_jobs();
    }

    /// 修改時間的解析度可能比兩次寫入的間隔粗：等一下再寫，確保修改時間真的不同。
    fn pause_for_mtime() {
        std::thread::sleep(Duration::from_millis(50));
    }

    #[test]
    fn reports_an_external_change_once() {
        let mut fx = fixture();
        let seen = Arc::clone(&fx.seen);
        let _watcher = watch(&fx, &seen);
        pause_for_mtime();
        std::fs::write(&fx.file, r#"{"n":1}"#).expect("寫得進去");
        wait_for(&mut fx.world, &seen, 1);
        settle(&mut fx.world);
        assert_eq!(*lock(&seen), vec![json!({ "n": 1 })]);
    }

    #[test]
    fn a_file_replaced_by_rename_from_another_process_is_reported() {
        let mut fx = fixture();
        let seen = Arc::clone(&fx.seen);
        let _watcher = watch(&fx, &seen);
        pause_for_mtime();
        let tmp = fx.file.with_extension("other-tmp");
        std::fs::write(&tmp, r#"{"n":5}"#).expect("寫得進去");
        std::fs::rename(&tmp, &fx.file).expect("rename 得過去");
        wait_for(&mut fx.world, &seen, 1);
        assert_eq!(*lock(&seen), vec![json!({ "n": 5 })]);
    }

    #[test]
    fn a_file_created_after_the_watch_started_is_reported() {
        let mut fx = fixture();
        std::fs::remove_file(&fx.file).expect("刪得掉");
        let seen = Arc::clone(&fx.seen);
        let _watcher = watch(&fx, &seen);
        std::fs::write(&fx.file, r#"{"n":7}"#).expect("寫得進去");
        wait_for(&mut fx.world, &seen, 1);
        assert_eq!(*lock(&seen), vec![json!({ "n": 7 })]);
    }

    #[test]
    fn our_own_write_is_not_reported_to_any_watcher_of_the_path() {
        let mut fx = fixture();
        let seen = Arc::clone(&fx.seen);
        let second = Arc::new(Mutex::new(Vec::new()));
        let _first = watch(&fx, &seen);
        let _other = watch(&fx, &second);
        pause_for_mtime();
        write_json_atomic(&fx.file, &json!({ "n": 1 })).expect("寫得進去");
        settle(&mut fx.world);
        assert!(lock(&seen).is_empty());
        assert!(lock(&second).is_empty());
        assert_eq!(read_json_file(&fx.file).expect("讀得到"), Some(json!({ "n": 1 })));
    }

    #[test]
    fn a_failed_write_marks_nothing_so_the_next_external_change_is_reported() {
        let mut fx = fixture();
        let seen = Arc::clone(&fx.seen);
        let _watcher = watch(&fx, &seen);
        // 檔案當成資料夾：建不了資料夾，寫入失敗。
        assert!(write_json_atomic(&fx.file.join("not-a-dir.json"), &json!({ "n": 1 })).is_err());
        pause_for_mtime();
        std::fs::write(&fx.file, r#"{"n":2}"#).expect("寫得進去");
        wait_for(&mut fx.world, &seen, 1);
        assert_eq!(*lock(&seen), vec![json!({ "n": 2 })]);
    }

    #[test]
    fn malformed_json_is_skipped_and_the_fix_is_reported() {
        let mut fx = fixture();
        let seen = Arc::clone(&fx.seen);
        let _watcher = watch(&fx, &seen);
        pause_for_mtime();
        std::fs::write(&fx.file, "{ half").expect("寫得進去");
        settle(&mut fx.world);
        assert!(lock(&seen).is_empty());
        pause_for_mtime();
        std::fs::write(&fx.file, r#"{"n":3}"#).expect("寫得進去");
        wait_for(&mut fx.world, &seen, 1);
        assert_eq!(*lock(&seen), vec![json!({ "n": 3 })]);
    }

    #[test]
    fn a_dropped_watcher_stops_reporting_and_takes_no_marks() {
        let mut fx = fixture();
        let seen = Arc::clone(&fx.seen);
        let watcher = watch(&fx, &seen);
        drop(watcher);
        assert!(!lock(marks()).contains_key(&fx.file));
        write_json_atomic(&fx.file, &json!({ "n": 3 })).expect("寫得進去");
        std::fs::write(&fx.file, r#"{"n":4}"#).expect("寫得進去");
        settle(&mut fx.world);
        assert!(lock(&seen).is_empty());
    }

    #[test]
    fn writes_like_json_stringify_with_two_space_indent() {
        let value = json!({ "a": [1, 2], "b": {}, "c": [], "d": "中文" });
        assert_eq!(to_js_json(&value), "{\n  \"a\": [\n    1,\n    2\n  ],\n  \"b\": {},\n  \"c\": [],\n  \"d\": \"中文\"\n}");
    }

    #[test]
    fn objects_are_written_in_js_key_order() {
        let value: Value = serde_json::from_str(r#"{"b":1,"10":2,"a":{"3":0,"1":0},"2":3,"01":4}"#).expect("合法 JSON");
        assert_eq!(serde_json::to_string(&js_key_order(&value)).expect("可序列化"), r#"{"2":3,"10":2,"b":1,"a":{"1":0,"3":0},"01":4}"#);
    }

    #[test]
    fn js_number_writes_whole_floats_as_integers() {
        assert_eq!(to_js_json(&js_number(42.0)), "42");
        assert_eq!(to_js_json(&js_number(-3.0)), "-3");
        assert_eq!(to_js_json(&js_number(12.5)), "12.5");
        assert_eq!(js_number(f64::NAN), Value::Null);
    }

    #[test]
    fn write_creates_the_directory_and_leaves_no_temp_file() {
        let dir = tempfile::tempdir().expect("暫存資料夾");
        let file = dir.path().join("nested").join("x.json");
        write_json_atomic(&file, &json!([1])).expect("寫得進去");
        assert_eq!(std::fs::read_to_string(&file).expect("讀得到"), "[\n  1\n]");
        assert_eq!(std::fs::read_dir(file.parent().expect("有上層")).expect("列得出來").count(), 1);
    }

    #[test]
    fn read_tolerates_a_bom_and_reports_absence_as_none() {
        let dir = tempfile::tempdir().expect("暫存資料夾");
        let file = dir.path().join("bom.json");
        std::fs::write(&file, "\u{feff}{\"a\":1}").expect("寫得進去");
        assert_eq!(read_json_file(&file).expect("讀得到"), Some(json!({ "a": 1 })));
        assert_eq!(read_json_file(&dir.path().join("none.json")).expect("沒有不是錯"), None);
    }
}
