//! 顯示名稱：agent 的名字（以 **session id** 為 key）與資料夾／專案的自訂名稱。Node 版沒有這個檔，是為了讓 server
//! 接手工坊目前放在網頁 localStorage（`pixel-agents-app:agent-names`）、再鏡像到 `agent-names.json`（以每次重開都會
//! 重新編號的 agent id 為 key）的名字。這一步只提供儲存與通知，還沒接到任何地方。
//!
//! 檔案 `~/.pixel-agents/display-names.json`：
//! ```json
//! { "sessions": { "<session id>": { "name": "小明", "chosen": true } },
//!   "directories": { "<正規化的資料夾路徑>": "前端" } }
//! ```
//! - `chosen`：使用者自己取的（不是自動產生的名字；工坊的 `pixel-agents-app:agent-names-chosen`）。
//! - 名字去掉前後空白，空的＝刪掉；agent 名字最多 [`AGENT_NAME_MAX_CHARS`] 字、資料夾名最多 [`DIRECTORY_NAME_MAX_CHARS`] 字
//!   （跟工坊 `agent-status.js`、`conversation-delete.js` 的上限一樣）。
//! - 資料夾以 [`directory_key`] 正規化（`~`、結尾分隔符號、Windows 不分大小寫），同一個資料夾不同寫法是同一筆。
//! - 不認得的欄位寫回時保留（之後的版本加的東西不會被舊版刪掉）。

use std::path::Path;
use std::sync::Arc;

use indexmap::IndexMap;
use serde_json::{Map, Value};

use crate::core::paths::AppPaths;
use crate::core::world::{RuntimeHandle, World};

use super::conversations::is_session_id;
use super::directories::{directory_key, DirectoryKey};
use super::json_file::{read_json_file, watch_json_file, write_json_atomic, JsonFileWatcher, WatchJsonFile};

pub const DISPLAY_NAMES_FILE_NAME: &str = "display-names.json";
pub const AGENT_NAME_MAX_CHARS: usize = 20;
pub const DIRECTORY_NAME_MAX_CHARS: usize = 40;

const SESSIONS_KEY: &str = "sessions";
const DIRECTORIES_KEY: &str = "directories";

pub fn display_names_file(paths: &AppPaths) -> std::path::PathBuf {
    paths.pixel_agents_dir().join(DISPLAY_NAMES_FILE_NAME)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionName {
    pub name: String,
    pub is_chosen: bool,
}

/// 檔案的內容（驗證過）。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DisplayNames {
    pub sessions: IndexMap<String, SessionName>,
    /// 正規化路徑 → 名稱。
    pub directories: IndexMap<String, String>,
    /// 原文，寫回時保留不認得的欄位。
    raw: Map<String, Value>,
}

/// 去前後空白、截到上限（以字元算，不切開中文）；空的是 None。
fn clean_name(raw: &str, max_chars: usize) -> Option<String> {
    let trimmed: String = raw.trim().chars().take(max_chars).collect();
    let trimmed = trimmed.trim_end().to_owned();
    (!trimmed.is_empty()).then_some(trimmed)
}

/// 讀檔內容 → 名稱；壞掉的項目略過（跟其他設定檔一樣寬鬆）。純函式。
pub fn display_names_from_value(value: &Value) -> DisplayNames {
    let Some(raw) = value.as_object() else { return DisplayNames::default() };
    let sessions = raw
        .get(SESSIONS_KEY)
        .and_then(Value::as_object)
        .map(|sessions| {
            sessions
                .iter()
                .filter(|(id, _)| is_session_id(id))
                .filter_map(|(id, entry)| {
                    let name = clean_name(entry.get("name")?.as_str()?, AGENT_NAME_MAX_CHARS)?;
                    let is_chosen = entry.get("chosen").and_then(Value::as_bool).unwrap_or(false);
                    Some((id.clone(), SessionName { name, is_chosen }))
                })
                .collect()
        })
        .unwrap_or_default();
    let directories = raw
        .get(DIRECTORIES_KEY)
        .and_then(Value::as_object)
        .map(|directories| {
            directories
                .iter()
                .filter_map(|(key, name)| Some((key.clone(), clean_name(name.as_str()?, DIRECTORY_NAME_MAX_CHARS)?)))
                .collect()
        })
        .unwrap_or_default();
    DisplayNames { sessions, directories, raw: raw.clone() }
}

/// 名稱 → 要寫的內容（已知欄位在前，不認得的照原順序接在後面）。純函式。
pub fn display_names_value(names: &DisplayNames) -> Value {
    let sessions: Map<String, Value> = names
        .sessions
        .iter()
        .map(|(id, entry)| {
            let mut out = Map::new();
            out.insert("name".into(), Value::from(entry.name.as_str()));
            out.insert("chosen".into(), Value::from(entry.is_chosen));
            (id.clone(), Value::Object(out))
        })
        .collect();
    let directories: Map<String, Value> =
        names.directories.iter().map(|(key, name)| (key.clone(), Value::from(name.as_str()))).collect();
    let known = [(SESSIONS_KEY.to_owned(), Value::Object(sessions)), (DIRECTORIES_KEY.to_owned(), Value::Object(directories))];
    let unknown = names.raw.iter().filter(|(key, _)| *key != SESSIONS_KEY && *key != DIRECTORIES_KEY).map(|(k, v)| (k.clone(), v.clone()));
    Value::Object(known.into_iter().chain(unknown).collect())
}

/// 讀不到或壞掉：空的（壞掉要記 log，不能讓一個壞檔擋住啟動）。
pub fn read_display_names(paths: &AppPaths) -> DisplayNames {
    match read_json_file(&display_names_file(paths)) {
        Ok(Some(value)) => display_names_from_value(&value),
        Ok(None) => DisplayNames::default(),
        Err(error) => {
            eprintln!("[Pixel Agents] 讀 {DISPLAY_NAMES_FILE_NAME} 失敗：{error}");
            DisplayNames::default()
        }
    }
}

pub fn write_display_names(paths: &AppPaths, names: &DisplayNames) -> std::io::Result<()> {
    write_json_atomic(&display_names_file(paths), &display_names_value(names))
}

#[derive(Debug, Clone, Copy)]
pub struct SessionRename<'a> {
    pub session_id: &'a str,
    /// 空的或只有空白＝刪掉這個名字。
    pub name: &'a str,
    pub is_chosen: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct DirectoryRename<'a> {
    pub path: &'a str,
    /// 空的或只有空白＝刪掉自訂名稱（回到資料夾本來的名字）。
    pub name: &'a str,
}

impl DisplayNames {
    pub fn session(&self, session_id: &str) -> Option<&SessionName> {
        self.sessions.get(session_id)
    }

    /// `home` 用來展開 `~`（跟資料夾清單的比對方式一樣）。
    pub fn directory(&self, request: DirectoryKey<'_>) -> Option<&str> {
        self.directories.get(&directory_key(request)).map(String::as_str)
    }

    /// 改了 agent 名字之後的內容（寫入時複製，不改自己）。純函式。新的名字放在原位，新 session 接在最後。
    pub fn with_session_name(&self, rename: SessionRename<'_>) -> DisplayNames {
        let mut sessions = self.sessions.clone();
        match clean_name(rename.name, AGENT_NAME_MAX_CHARS) {
            Some(name) => {
                sessions.insert(rename.session_id.to_owned(), SessionName { name, is_chosen: rename.is_chosen });
            }
            None => {
                sessions.shift_remove(rename.session_id);
            }
        }
        DisplayNames { sessions, ..self.clone() }
    }

    pub fn with_directory_name(&self, request: (DirectoryRename<'_>, &Path)) -> DisplayNames {
        let (rename, home) = request;
        let key = directory_key(DirectoryKey { raw: rename.path, home });
        let mut directories = self.directories.clone();
        match clean_name(rename.name, DIRECTORY_NAME_MAX_CHARS) {
            Some(name) => {
                directories.insert(key, name);
            }
            None => {
                directories.shift_remove(&key);
            }
        }
        DisplayNames { directories, ..self.clone() }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum DisplayNameError {
    #[error("不是 session id：{0}")]
    InvalidSessionId(String),
    #[error("資料夾路徑是空的")]
    EmptyDirectoryPath,
    #[error("寫 {DISPLAY_NAMES_FILE_NAME} 失敗：{0}")]
    Write(#[from] std::io::Error),
}

pub type DisplayNamesListener = Box<dyn Fn(&DisplayNames) + Send + Sync>;

/// server 擁有的名字：記憶體裡一份、改了就寫檔並通知訂閱者；別的程序改了檔用 [`watch_display_names`] 讀回來
/// （再呼叫 [`DisplayNameStore::replace`]）。
pub struct DisplayNameStore {
    paths: Arc<AppPaths>,
    names: DisplayNames,
    listeners: Vec<DisplayNamesListener>,
}

impl DisplayNameStore {
    /// 讀檔建立（在 World 執行緒上：檔案很小）。
    pub fn load(paths: Arc<AppPaths>) -> Self {
        let names = read_display_names(&paths);
        Self { paths, names, listeners: Vec::new() }
    }

    pub fn names(&self) -> &DisplayNames {
        &self.names
    }

    pub fn subscribe(&mut self, listener: DisplayNamesListener) {
        self.listeners.push(listener);
    }

    /// 改 agent 的名字；回傳有沒有變（沒變不寫檔、不通知）。寫檔失敗時記憶體裡的也不改。
    pub fn rename_session(&mut self, rename: SessionRename<'_>) -> Result<bool, DisplayNameError> {
        if !is_session_id(rename.session_id) {
            return Err(DisplayNameError::InvalidSessionId(rename.session_id.to_owned()));
        }
        self.commit(self.names.with_session_name(rename))
    }

    /// 改資料夾的自訂名稱；回傳有沒有變。
    pub fn rename_directory(&mut self, rename: DirectoryRename<'_>) -> Result<bool, DisplayNameError> {
        if rename.path.trim().is_empty() {
            return Err(DisplayNameError::EmptyDirectoryPath);
        }
        let next = self.names.with_directory_name((rename, self.paths.home()));
        self.commit(next)
    }

    /// 別的程序改了檔：換成新內容，有變才通知（不寫檔）。
    pub fn replace(&mut self, names: DisplayNames) -> bool {
        if names == self.names {
            return false;
        }
        self.names = names;
        self.notify();
        true
    }

    fn commit(&mut self, next: DisplayNames) -> Result<bool, DisplayNameError> {
        if next == self.names {
            return Ok(false);
        }
        write_display_names(&self.paths, &next)?;
        self.names = next;
        self.notify();
        Ok(true)
    }

    fn notify(&self) {
        self.listeners.iter().for_each(|listener| listener(&self.names));
    }
}

/// 監看 display-names.json：別的程序（另一個工坊、使用者手改）改了就在 World 上呼叫 `on_change`；自己寫的不會回報。
pub struct WatchDisplayNames {
    pub runtime: RuntimeHandle,
    pub on_change: Box<dyn Fn(&mut World, DisplayNames) + Send + Sync>,
}

pub fn watch_display_names(paths: &AppPaths, request: WatchDisplayNames) -> notify::Result<JsonFileWatcher> {
    let on_change = request.on_change;
    watch_json_file(WatchJsonFile {
        path: display_names_file(paths),
        label: "display names",
        runtime: request.runtime,
        on_change: Box::new(move |world: &mut World, value: Value| on_change(world, display_names_from_value(&value))),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::world::test_support::test_world;
    use crate::persistence::config::test_support::temp_paths;
    use serde_json::json;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    const S1: &str = "11111111-1111-4111-8111-111111111111";
    const S2: &str = "22222222-2222-4222-8222-222222222222";

    fn store() -> (tempfile::TempDir, DisplayNameStore) {
        let (home, paths) = temp_paths();
        (home, DisplayNameStore::load(Arc::new(paths)))
    }

    #[test]
    fn a_missing_or_broken_file_is_empty() {
        let (_home, paths) = temp_paths();
        assert_eq!(read_display_names(&paths), DisplayNames::default());
        std::fs::create_dir_all(paths.pixel_agents_dir()).expect("建得了資料夾");
        std::fs::write(display_names_file(&paths), "{ nope").expect("寫得進去");
        assert_eq!(read_display_names(&paths), DisplayNames::default());
    }

    #[test]
    fn malformed_entries_are_skipped_and_names_are_cleaned() {
        let names = display_names_from_value(&json!({
            "sessions": {
                S1: { "name": "  小明  ", "chosen": true },
                S2: { "name": "   " },
                "not-a-session": { "name": "x" },
                "33333333-3333-4333-8333-333333333333": { "name": 3 },
                "44444444-4444-4444-8444-444444444444": { "name": "一二三四五六七八九十一二三四五六七八九十多出來" }
            },
            "directories": { "/a": " 前端 ", "/b": 1, "/c": "" }
        }));
        assert_eq!(names.session(S1), Some(&SessionName { name: "小明".into(), is_chosen: true }));
        assert_eq!(names.sessions.len(), 2);
        assert_eq!(names.sessions["44444444-4444-4444-8444-444444444444"].name.chars().count(), AGENT_NAME_MAX_CHARS);
        assert_eq!(names.directories.iter().collect::<Vec<_>>(), vec![(&"/a".to_owned(), &"前端".to_owned())]);
    }

    #[test]
    fn renames_are_saved_notified_and_survive_a_restart_with_unknown_keys_kept() {
        let (home, mut store) = store();
        let file = display_names_file(&AppPaths::new(home.path().to_path_buf()));
        std::fs::create_dir_all(file.parent().expect("有上層")).expect("建得了資料夾");
        std::fs::write(&file, r#"{"future":{"k":1},"sessions":{}}"#).expect("寫得進去");
        let mut store_with_file = DisplayNameStore::load(Arc::new(AppPaths::new(home.path().to_path_buf())));
        let seen: Arc<Mutex<Vec<usize>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        store_with_file.subscribe(Box::new(move |names| sink.lock().expect("鎖得到").push(names.sessions.len())));

        assert!(store_with_file.rename_session(SessionRename { session_id: S1, name: "小明", is_chosen: true }).expect("寫得進去"));
        assert!(!store_with_file.rename_session(SessionRename { session_id: S1, name: " 小明 ", is_chosen: true }).expect("寫得進去"));
        let project = home.path().join("proj");
        let project_path = project.to_string_lossy().into_owned();
        assert!(store_with_file.rename_directory(DirectoryRename { path: &project_path, name: "前端" }).expect("寫得進去"));
        assert_eq!(*seen.lock().expect("鎖得到"), vec![1, 1]);

        let reloaded = DisplayNameStore::load(Arc::new(AppPaths::new(home.path().to_path_buf())));
        assert_eq!(reloaded.names().session(S1).map(|s| s.name.as_str()), Some("小明"));
        let trailing = format!("{project_path}{}", std::path::MAIN_SEPARATOR);
        assert_eq!(reloaded.names().directory(DirectoryKey { raw: &trailing, home: home.path() }), Some("前端"));
        let saved = read_json_file(&file).expect("讀得到").expect("有檔");
        assert_eq!(saved.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()), Some(vec!["sessions".into(), "directories".into(), "future".into()]));

        assert!(store_with_file.rename_session(SessionRename { session_id: S1, name: "", is_chosen: false }).expect("寫得進去"));
        assert_eq!(store_with_file.names().session(S1), None);
        assert!(store.rename_session(SessionRename { session_id: "agent:3", name: "x", is_chosen: false }).is_err());
        assert!(store.rename_directory(DirectoryRename { path: " ", name: "x" }).is_err());
    }

    #[test]
    fn a_failed_write_changes_nothing() {
        let (home, mut store) = store();
        std::fs::create_dir_all(display_names_file(&AppPaths::new(home.path().to_path_buf()))).expect("建得了資料夾");
        assert!(store.rename_session(SessionRename { session_id: S1, name: "x", is_chosen: false }).is_err());
        assert_eq!(store.names().session(S1), None);
    }

    #[test]
    fn an_external_edit_is_reported_and_an_own_write_is_not() {
        let mut world = test_world();
        let (home, mut store) = store();
        let paths = AppPaths::new(home.path().to_path_buf());
        let seen: Arc<Mutex<Vec<DisplayNames>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&seen);
        let _watcher = watch_display_names(
            &paths,
            WatchDisplayNames { runtime: world.handle(), on_change: Box::new(move |_, names| sink.lock().expect("鎖得到").push(names)) },
        )
        .expect("掛得上監看");
        store.rename_session(SessionRename { session_id: S1, name: "own", is_chosen: true }).expect("寫得進去");
        std::thread::sleep(Duration::from_millis(400));
        world.run_queued_jobs();
        assert!(seen.lock().expect("鎖得到").is_empty());

        std::fs::write(display_names_file(&paths), json!({ "sessions": { S2: { "name": "外面改的" } } }).to_string()).expect("寫得進去");
        let start = Instant::now();
        while seen.lock().expect("鎖得到").is_empty() && start.elapsed() < Duration::from_secs(5) {
            world.run_queued_jobs();
            std::thread::sleep(Duration::from_millis(20));
        }
        let got = seen.lock().expect("鎖得到").clone();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].session(S2).map(|s| (s.name.as_str(), s.is_chosen)), Some(("外面改的", false)));
        assert!(store.replace(got[0].clone()));
        assert!(!store.replace(got[0].clone()));
    }
}
