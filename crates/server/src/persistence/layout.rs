//! 辦公室版面：`layoutPersistence.ts`。`~/.pixel-agents/layout.json`；版本（`layoutRevision`）比內建預設舊就重設。
//!
//! 監看：Node 的獨立 server 不監看 layout.json（只有 VS Code 擴充有），**http 區塊照 Node 也沒有接上**
//! [`watch_layout_file`]（2026-12-22 確認）。函式留著：之後要讓兩個工坊同時開時一邊改版面另一邊跟著更新，
//! 在 `http::start` 跟角色設定檔的監看放在一起就好；自己寫的不會被當成外部修改。

use serde_json::Value;

use crate::core::constants::LAYOUT_REVISION_KEY;
use crate::core::messages::ServerMessage;
use crate::core::paths::AppPaths;
use crate::core::world::{RuntimeHandle, World};

use super::json_file::{read_json_file, watch_json_file, write_json_atomic, JsonFileWatcher, WatchJsonFile};

#[derive(Debug, Clone, PartialEq)]
pub struct LayoutLoad {
    pub layout: Value,
    pub was_reset: bool,
}

/// 讀不到、壞掉都是 None（壞掉要記 log）。跟 TS 一樣不檢查是不是物件（`JSON.parse` 的結果直接用）。
pub fn read_layout_from_file(paths: &AppPaths) -> Option<Value> {
    match read_json_file(&paths.layout_file()) {
        Ok(layout) => layout,
        Err(error) => {
            eprintln!("[Pixel Agents] 讀版面檔失敗：{error}");
            None
        }
    }
}

pub fn write_layout_to_file(paths: &AppPaths, layout: &Value) -> std::io::Result<()> {
    write_json_atomic(&paths.layout_file(), layout)
}

/// 寫入失敗只記 log（TS 的 writeLayoutToFile 也是吞掉丟錯、記 log）：畫面照樣用這份版面。
fn write_or_log(paths: &AppPaths, layout: &Value) {
    if let Err(error) = write_layout_to_file(paths, layout) {
        eprintln!("[Pixel Agents] 寫版面檔失敗：{error}");
    }
}

/// `layout[LAYOUT_REVISION_KEY] ?? 0`（不是數字的當 0 比較：JS 的 `undefined > n` 永遠 false，`"3" > 2` 會轉數字，這裡只認數字）。
fn revision_of(layout: Option<&Value>) -> f64 {
    layout.and_then(|l| l.get(LAYOUT_REVISION_KEY)).and_then(Value::as_f64).unwrap_or(0.0)
}

/// JSON 的「有值」：`null`、`false`、`0`、`""` 在 JS 都是 falsy，TS 的 `if (fromFile)` 會當成沒有檔。
fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// 讀檔；沒有檔或比預設舊就寫入預設（assets 區塊的 `AssetCache::default_layout`）。
pub fn load_layout(paths: &AppPaths, default_layout: Option<&Value>) -> Option<LayoutLoad> {
    let from_file = read_layout_from_file(paths).filter(is_truthy);
    if let Some(saved) = from_file {
        let file_revision = revision_of(Some(&saved));
        let default_revision = revision_of(default_layout);
        if let Some(default) = default_layout.filter(|_| default_revision > file_revision) {
            println!("[Pixel Agents] 版面版本過舊（{file_revision} < {default_revision}），換成內建預設");
            write_or_log(paths, default);
            return Some(LayoutLoad { layout: default.clone(), was_reset: true });
        }
        return Some(LayoutLoad { layout: saved, was_reset: false });
    }
    let default = default_layout?;
    write_or_log(paths, default);
    Some(LayoutLoad { layout: default.clone(), was_reset: false })
}

/// 別的程序改了版面：廣播 `layoutLoaded`（在 World 上）。
pub fn watch_layout_file(paths: &AppPaths, runtime: RuntimeHandle) -> notify::Result<JsonFileWatcher> {
    watch_json_file(WatchJsonFile {
        path: paths.layout_file(),
        label: "layout",
        runtime,
        on_change: Box::new(|world: &mut World, layout: Value| {
            world.store.broadcast(ServerMessage::LayoutLoaded { layout: Some(layout), was_reset: None });
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::store::test_support::{received, subscribe};
    use crate::core::store::Access;
    use crate::core::world::test_support::test_world;
    use crate::persistence::config::test_support::temp_paths;
    use serde_json::json;
    use std::time::{Duration, Instant};

    #[test]
    fn a_missing_file_takes_the_default_and_writes_it() {
        let (_home, paths) = temp_paths();
        assert_eq!(load_layout(&paths, None), None);
        let default = json!({ "version": 1, "layoutRevision": 2, "tiles": [0, 1] });
        assert_eq!(load_layout(&paths, Some(&default)), Some(LayoutLoad { layout: default.clone(), was_reset: false }));
        assert_eq!(read_layout_from_file(&paths), Some(default));
    }

    #[test]
    fn a_saved_layout_wins_unless_the_default_is_newer() {
        let (_home, paths) = temp_paths();
        let saved = json!({ "version": 1, "layoutRevision": 2, "mine": true });
        write_layout_to_file(&paths, &saved).expect("寫得進去");
        let same = json!({ "layoutRevision": 2 });
        assert_eq!(load_layout(&paths, Some(&same)).map(|l| l.layout), Some(saved.clone()));
        let newer = json!({ "layoutRevision": 3 });
        assert_eq!(load_layout(&paths, Some(&newer)), Some(LayoutLoad { layout: newer.clone(), was_reset: true }));
        assert_eq!(read_layout_from_file(&paths), Some(newer));
    }

    #[test]
    fn a_saved_layout_without_a_revision_counts_as_zero() {
        let (_home, paths) = temp_paths();
        write_layout_to_file(&paths, &json!({ "old": true })).expect("寫得進去");
        assert!(load_layout(&paths, Some(&json!({ "layoutRevision": 1 }))).is_some_and(|l| l.was_reset));
        write_layout_to_file(&paths, &json!({ "old": true })).expect("寫得進去");
        assert!(load_layout(&paths, Some(&json!({}))).is_some_and(|l| !l.was_reset));
    }

    #[test]
    fn a_malformed_file_is_like_no_file() {
        let (_home, paths) = temp_paths();
        std::fs::create_dir_all(paths.pixel_agents_dir()).expect("建得了資料夾");
        std::fs::write(paths.layout_file(), "{ broken").expect("寫得進去");
        assert_eq!(read_layout_from_file(&paths), None);
        assert_eq!(load_layout(&paths, None), None);
    }

    #[test]
    fn an_external_edit_is_broadcast_and_an_own_write_is_not() {
        let mut world = test_world();
        let (_home, paths) = temp_paths();
        let mut rx = subscribe(&world.store, Access::Privileged);
        let _watcher = watch_layout_file(&paths, world.handle()).expect("掛得上監看");
        write_layout_to_file(&paths, &json!({ "own": 1 })).expect("寫得進去");
        std::thread::sleep(Duration::from_millis(400));
        world.run_queued_jobs();
        assert!(received(&mut rx).is_empty());

        std::fs::write(paths.layout_file(), r#"{"external":2}"#).expect("寫得進去");
        let start = Instant::now();
        let got = loop {
            world.run_queued_jobs();
            let got = received(&mut rx);
            if !got.is_empty() || start.elapsed() > Duration::from_secs(5) {
                break got;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(got, vec![json!({ "type": "layoutLoaded", "layout": { "external": 2 } })]);
    }
}
