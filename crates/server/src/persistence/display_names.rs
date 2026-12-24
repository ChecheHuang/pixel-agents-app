//! 顯示名稱：agent 的名字（以 **session id** 為 key）與資料夾／專案的自訂名稱。Node 版沒有這個檔：工坊以前把名字放在
//! 網頁 localStorage（`pixel-agents-app:agent-names`），再每 2 秒鏡像到 `agent-names.json` 給 MCP 讀。現在由 server 擁有，
//! 經 `/ws` 讀寫（見 [`agent_names_message`]、[`rename_agent`]、[`import_session_names`]）。
//!
//! 檔案 `~/.pixel-agents/display-names.json`：
//! ```json
//! { "sessions": { "<session id>": { "name": "小明", "chosen": true } },
//!   "directories": { "<正規化的資料夾路徑>": "前端" } }
//! ```
//! - `chosen`：使用者自己取的（不是自動產生的名字；工坊的 `pixel-agents-app:agent-names-chosen`）。
//! - 名字去掉前後空白，空的＝刪掉；agent 名字最多 [`AGENT_NAME_MAX_CHARS`] 字、資料夾名最多 [`DIRECTORY_NAME_MAX_CHARS`] 字
//!   （跟工坊 `agent-status.js`、`conversation-delete.js` 的上限一樣）。
//! - 自動取的名字（`chosen: false`，例如每開一個 agent 就用資料夾名取一次）只留最新的 [`AUTO_NAMES_MAX`] 筆：
//!   檔案每次改名都整份重寫，不能無限長大。使用者自己取的不刪。
//! - agent 打 `/clear` 換了 session 時名字跟著搬過去（[`move_session_name`]）；`/resume` 是換成另一段對話，不搬。
//! - 資料夾以 [`directory_key`] 正規化（`~`、結尾分隔符號、Windows 不分大小寫），同一個資料夾不同寫法是同一筆。
//! - 不認得的欄位寫回時保留（之後的版本加的東西不會被舊版刪掉）。
//!
//! ## `/ws` 訊息（Node 版沒有，工坊專用）
//!
//! - client → server：`requestAgentNames`（只回給發訊者）、`renameAgent { id, name, chosen? }`（`chosen` 沒給就沿用原本的）、
//!   `importAgentNames { sessions: { <sessionId>: { name, chosen } } }`（只補還沒有名字的 session，給 localStorage 的舊資料搬家用）。
//! - server → client：`agentNames { agents: { <agentId>: { sessionId, name?, chosen } }, sessions: { <sessionId>: name } }`。
//!   `agents` 是目前每個 agent 的 session 與名字；`sessions` 只放使用者自己取的（左邊對話清單用）。
//!   名字變了（改名、搬家、別的程序改了檔）就廣播；agent 增減時不主動送，前端看到 agentCreated／existingAgents 再問
//!   （agent 增減很少，這樣不必在每個建立 agent 的地方加通知）。

use std::path::Path;
use std::sync::Arc;

use indexmap::IndexMap;
use serde_json::{Map, Value};

use crate::core::messages::{AgentId, AgentNameEntry, ServerMessage};
use crate::core::paths::AppPaths;
use crate::core::world::{RuntimeHandle, World};

use super::conversations::is_session_id;
use super::directories::{directory_key, DirectoryKey};
use super::json_file::{read_json_file, watch_json_file, write_json_atomic, JsonFileWatcher, WatchJsonFile};

pub const DISPLAY_NAMES_FILE_NAME: &str = "display-names.json";
pub const AGENT_NAME_MAX_CHARS: usize = 20;
pub const DIRECTORY_NAME_MAX_CHARS: usize = 40;
/// 自動取的名字最多留幾筆（舊的先丟）。一筆約 80 bytes，500 筆約 40 KB。
pub const AUTO_NAMES_MAX: usize = 500;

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

/// `{ <sessionId>: { name, chosen } }` → 驗證過的名字；壞掉的項目略過。純函式。
fn session_names_from(value: Option<&Value>) -> IndexMap<String, SessionName> {
    value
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
        .unwrap_or_default()
}

/// 讀檔內容 → 名稱；壞掉的項目略過（跟其他設定檔一樣寬鬆）。純函式。
pub fn display_names_from_value(value: &Value) -> DisplayNames {
    let Some(raw) = value.as_object() else { return DisplayNames::default() };
    let sessions = session_names_from(raw.get(SESSIONS_KEY));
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
pub struct SessionMove<'a> {
    pub from: &'a str,
    pub to: &'a str,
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

    /// 同一個 agent 換了 session：名字（含「自己取的」標記）搬到新的 session。純函式。
    /// 用搬的不是複製：舊對話之後被接回來時是另一個 agent，兩個同名的話「對某某說話」會認錯人。新 session 已經有名字就不動。
    pub fn with_session_moved(&self, change: SessionMove<'_>) -> DisplayNames {
        let SessionMove { from, to } = change;
        if from == to || self.sessions.contains_key(to) {
            return self.clone();
        }
        let mut sessions = self.sessions.clone();
        if let Some(entry) = sessions.shift_remove(from) {
            sessions.insert(to.to_owned(), entry);
        }
        DisplayNames { sessions, ..self.clone() }
    }

    /// 只補還沒有名字的 session（搬舊資料：server 已經有的以 server 為準）。純函式。
    pub fn with_missing_sessions(&self, imported: &IndexMap<String, SessionName>) -> DisplayNames {
        let mut sessions = self.sessions.clone();
        imported.iter().filter(|(id, _)| !self.sessions.contains_key(*id)).for_each(|(id, entry)| {
            sessions.insert(id.clone(), entry.clone());
        });
        DisplayNames { sessions, ..self.clone() }
    }

    /// 自動取的名字超過 `max_auto` 筆時丟掉最舊的（最早加進來的）；使用者自己取的都留著。純函式。
    pub fn with_auto_names_capped(&self, max_auto: usize) -> DisplayNames {
        let auto_count = self.sessions.values().filter(|entry| !entry.is_chosen).count();
        let excess = auto_count.saturating_sub(max_auto);
        if excess == 0 {
            return self.clone();
        }
        let dropped: std::collections::HashSet<&String> =
            self.sessions.iter().filter(|(_, entry)| !entry.is_chosen).map(|(id, _)| id).take(excess).collect();
        let sessions = self.sessions.iter().filter(|(id, _)| !dropped.contains(id)).map(|(id, entry)| (id.clone(), entry.clone())).collect();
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

/// 一個 agent 的 id 與它目前的 session（給 [`agent_names_view`]）。
#[derive(Debug, Clone, Copy)]
pub struct LiveAgent<'a> {
    pub id: AgentId,
    pub session_id: &'a str,
}

/// `agentNames` 訊息：每個 agent 的 session 與名字，加上使用者自己取的 session 名字。純函式。
pub fn agent_names_view<'a>(request: (&DisplayNames, &mut dyn Iterator<Item = LiveAgent<'a>>)) -> ServerMessage {
    let (names, agents) = request;
    let agents = agents
        .map(|agent| {
            let named = names.session(agent.session_id);
            let entry = AgentNameEntry {
                session_id: agent.session_id.to_owned(),
                name: named.map(|entry| entry.name.clone()),
                is_chosen: named.is_some_and(|entry| entry.is_chosen),
            };
            (agent.id, entry)
        })
        .collect();
    let sessions = names.sessions.iter().filter(|(_, entry)| entry.is_chosen).map(|(id, entry)| (id.clone(), entry.name.clone())).collect();
    ServerMessage::AgentNames { agents, sessions }
}

#[derive(Debug, thiserror::Error)]
pub enum DisplayNameError {
    #[error("沒有 id 為 {0} 的 agent")]
    UnknownAgent(AgentId),
    #[error("不是 session id：{0}")]
    InvalidSessionId(String),
    #[error("寫 {DISPLAY_NAMES_FILE_NAME} 失敗：{0}")]
    Write(#[from] std::io::Error),
}

// ── World 上的名字（server 擁有的那一份）──────────────────────

/// 記憶體裡的名字；第一次用到才讀檔（檔案很小，在 World 執行緒上讀可以）。
fn cached(world: &mut World) -> &DisplayNames {
    let paths = Arc::clone(&world.paths);
    world.persistence.display_names.get_or_insert_with(|| read_display_names(&paths))
}

/// 目前的 `agentNames`。
pub fn agent_names_message(world: &mut World) -> ServerMessage {
    let names = cached(world).clone();
    let mut agents = world.store.agents().iter().map(|(id, agent)| LiveAgent { id, session_id: agent.session_id.as_str() });
    agent_names_view((&names, &mut agents))
}

/// 換成新內容：沒變什麼都不做；變了就寫檔（`should_write`）、記住、廣播。寫檔失敗時記憶體裡的也不改。
fn commit(world: &mut World, change: (DisplayNames, bool)) -> Result<bool, DisplayNameError> {
    let (next, should_write) = change;
    let next = next.with_auto_names_capped(AUTO_NAMES_MAX);
    if *cached(world) == next {
        return Ok(false);
    }
    if should_write {
        write_display_names(&world.paths, &next)?;
    }
    world.persistence.display_names = Some(next);
    let message = agent_names_message(world);
    world.store.broadcast(message);
    Ok(true)
}

#[derive(Debug, Clone, Copy)]
pub struct AgentRename<'a> {
    pub agent_id: AgentId,
    /// 空的或只有空白＝拿掉名字。
    pub name: &'a str,
    /// None＝沿用原本的（沒有原本的就是 false）：程式自動取名時不要把使用者取過的標記洗掉。
    pub is_chosen: Option<bool>,
}

/// 改 agent 的名字（存在它目前的 session 底下）；回傳有沒有變。
pub fn rename_agent(world: &mut World, rename: AgentRename<'_>) -> Result<bool, DisplayNameError> {
    let session_id = world.store.get(rename.agent_id).map(|agent| agent.session_id.clone()).ok_or(DisplayNameError::UnknownAgent(rename.agent_id))?;
    if !is_session_id(&session_id) {
        return Err(DisplayNameError::InvalidSessionId(session_id));
    }
    let current = cached(world);
    let is_chosen = rename.is_chosen.unwrap_or_else(|| current.session(&session_id).is_some_and(|entry| entry.is_chosen));
    let next = current.with_session_name(SessionRename { session_id: &session_id, name: rename.name, is_chosen });
    commit(world, (next, true))
}

/// agent 換了 session（`/clear`）：它的名字搬到新的 session；回傳有沒有變。
pub fn move_session_name(world: &mut World, change: SessionMove<'_>) -> Result<bool, DisplayNameError> {
    let next = cached(world).with_session_moved(change);
    commit(world, (next, true))
}

/// 搬舊資料：`{ <sessionId>: { name, chosen } }` 裡 server 還沒有的補進來；回傳有沒有變。
pub fn import_session_names(world: &mut World, sessions: &Value) -> Result<bool, DisplayNameError> {
    let imported = session_names_from(Some(sessions));
    let next = cached(world).with_missing_sessions(&imported);
    commit(world, (next, true))
}

/// 別的程序（另一個工坊、使用者手改）改了檔：換成新內容，有變才廣播（不寫檔）。
pub fn replace_display_names(world: &mut World, names: DisplayNames) -> bool {
    commit(world, (names, false)).unwrap_or(false)
}

/// 監看 display-names.json：別的程序改了就在 World 上換掉並廣播；自己寫的不會回報。
pub fn watch_display_names(paths: &AppPaths, runtime: RuntimeHandle) -> notify::Result<JsonFileWatcher> {
    watch_json_file(WatchJsonFile {
        path: display_names_file(paths),
        label: "display names",
        runtime,
        on_change: Box::new(|world: &mut World, value: Value| {
            replace_display_names(world, display_names_from_value(&value));
        }),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::agent::test_support::agent;
    use crate::core::agent::AgentState;
    use crate::core::provider::test_support::FakeProvider;
    use crate::core::store::test_support::{received, subscribe};
    use crate::core::store::Access;
    use crate::core::world::WorldDeps;
    use crate::persistence::config::test_support::temp_paths;
    use serde_json::json;
    use std::time::{Duration, Instant};

    const S1: &str = "11111111-1111-4111-8111-111111111111";
    const S2: &str = "22222222-2222-4222-8222-222222222222";
    const S3: &str = "33333333-3333-4333-8333-333333333333";

    fn world_at(paths: AppPaths) -> World {
        World::for_test(WorldDeps { provider: Arc::new(FakeProvider::default()), paths: Arc::new(paths), adapter: None })
    }

    /// 暫存家目錄的 World，裡面有 agent 1（S1）、2（S2）。
    fn world_with_agents() -> (tempfile::TempDir, World) {
        let (home, paths) = temp_paths();
        let mut world = world_at(paths);
        world.store.insert(AgentState { session_id: S1.into(), ..agent(1) });
        world.store.insert(AgentState { session_id: S2.into(), ..agent(2) });
        (home, world)
    }

    fn rename(world: &mut World, request: (AgentId, &str, Option<bool>)) -> Result<bool, DisplayNameError> {
        let (agent_id, name, is_chosen) = request;
        rename_agent(world, AgentRename { agent_id, name, is_chosen })
    }

    fn entry(name: &str, is_chosen: bool) -> SessionName {
        SessionName { name: name.into(), is_chosen }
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
        assert_eq!(names.session(S1), Some(&entry("小明", true)));
        assert_eq!(names.sessions.len(), 2);
        assert_eq!(names.sessions["44444444-4444-4444-8444-444444444444"].name.chars().count(), AGENT_NAME_MAX_CHARS);
        assert_eq!(names.directories.iter().collect::<Vec<_>>(), vec![(&"/a".to_owned(), &"前端".to_owned())]);
    }

    #[test]
    fn directory_names_are_keyed_by_the_normalized_path() {
        let (home, _paths) = temp_paths();
        let project = home.path().join("proj").to_string_lossy().into_owned();
        let names = DisplayNames::default().with_directory_name((DirectoryRename { path: &project, name: " 前端 " }, home.path()));
        let trailing = format!("{project}{}", std::path::MAIN_SEPARATOR);
        assert_eq!(names.directory(DirectoryKey { raw: &trailing, home: home.path() }), Some("前端"));
        let cleared = names.with_directory_name((DirectoryRename { path: &project, name: "" }, home.path()));
        assert!(cleared.directories.is_empty());
    }

    #[test]
    fn a_moved_name_leaves_the_old_session_and_never_overwrites() {
        let names = DisplayNames::default()
            .with_session_name(SessionRename { session_id: S1, name: "web", is_chosen: true })
            .with_session_name(SessionRename { session_id: S2, name: "api", is_chosen: false });
        let moved = names.with_session_moved(SessionMove { from: S1, to: S3 });
        assert_eq!((moved.session(S1), moved.session(S3)), (None, Some(&entry("web", true))));
        assert_eq!(names.with_session_moved(SessionMove { from: S1, to: S2 }), names, "新 session 已經有名字就不動");
        assert_eq!(names.with_session_moved(SessionMove { from: S3, to: S1 }), names, "沒有名字就沒有東西可搬");
        assert_eq!(names.with_session_moved(SessionMove { from: S1, to: S1 }), names);
    }

    #[test]
    fn importing_fills_only_sessions_without_a_name() {
        let names = DisplayNames::default().with_session_name(SessionRename { session_id: S1, name: "server 的", is_chosen: false });
        let imported = session_names_from(Some(&json!({
            S1: { "name": "舊的", "chosen": true },
            S2: { "name": "搬來的", "chosen": true },
            "bad": { "name": "x" }
        })));
        let merged = names.with_missing_sessions(&imported);
        assert_eq!(merged.session(S1), Some(&entry("server 的", false)));
        assert_eq!(merged.session(S2), Some(&entry("搬來的", true)));
        assert_eq!(merged.sessions.len(), 2);
    }

    #[test]
    fn only_the_oldest_automatic_names_are_dropped_past_the_cap() {
        let names = [(S1, "a", false), (S2, "b", true), (S3, "c", false)]
            .into_iter()
            .fold(DisplayNames::default(), |names, (session_id, name, is_chosen)| names.with_session_name(SessionRename { session_id, name, is_chosen }));
        let capped = names.with_auto_names_capped(1);
        assert_eq!(capped.sessions.keys().map(String::as_str).collect::<Vec<_>>(), vec![S2, S3]);
        assert_eq!(names.with_auto_names_capped(2), names);
    }

    #[test]
    fn the_view_lists_every_agent_and_only_chosen_session_names() {
        let names = DisplayNames::default()
            .with_session_name(SessionRename { session_id: S1, name: "小明", is_chosen: true })
            .with_session_name(SessionRename { session_id: S3, name: "自動", is_chosen: false });
        let mut agents = [LiveAgent { id: 1, session_id: S1 }, LiveAgent { id: 3, session_id: S2 }].into_iter();
        let message = agent_names_view((&names, &mut agents));
        assert_eq!(
            serde_json::from_str::<Value>(&message.to_json()).expect("合法 JSON"),
            json!({
                "type": "agentNames",
                "agents": { "1": { "sessionId": S1, "name": "小明", "chosen": true }, "3": { "sessionId": S2, "chosen": false } },
                "sessions": { S1: "小明" }
            })
        );
    }

    #[test]
    fn renaming_saves_broadcasts_once_and_survives_a_restart_with_unknown_keys_kept() {
        let (home, mut world) = world_with_agents();
        let file = display_names_file(&world.paths);
        std::fs::create_dir_all(file.parent().expect("有上層")).expect("建得了資料夾");
        std::fs::write(&file, r#"{"future":{"k":1},"sessions":{}}"#).expect("寫得進去");
        let mut rx = subscribe(&world.store, Access::Privileged);

        assert!(rename(&mut world, (1, "小明", Some(true))).expect("寫得進去"));
        assert!(!rename(&mut world, (1, " 小明 ", None)).expect("寫得進去"), "一樣的名字不寫不廣播");
        let sent = received(&mut rx);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0]["agents"]["1"], json!({ "sessionId": S1, "name": "小明", "chosen": true }));

        let mut reloaded = world_at(AppPaths::new(home.path().to_path_buf()));
        reloaded.store.insert(AgentState { session_id: S1.into(), ..agent(9) });
        let ServerMessage::AgentNames { agents, .. } = agent_names_message(&mut reloaded) else { panic!("訊息種類") };
        assert_eq!(agents[&9].name.as_deref(), Some("小明"), "重開後換了 agent id，名字跟著 session");
        let saved = read_json_file(&file).expect("讀得到").expect("有檔");
        assert_eq!(saved.as_object().map(|o| o.keys().cloned().collect::<Vec<_>>()), Some(vec!["sessions".into(), "directories".into(), "future".into()]));
    }

    #[test]
    fn automatic_names_keep_the_chosen_mark_and_clearing_removes_the_name() {
        let (_home, mut world) = world_with_agents();
        rename(&mut world, (1, "自己取的", Some(true))).expect("寫得進去");
        rename(&mut world, (1, "程式取的", None)).expect("寫得進去");
        assert_eq!(cached(&mut world).session(S1), Some(&entry("程式取的", true)));
        rename(&mut world, (2, "自動", None)).expect("寫得進去");
        assert_eq!(cached(&mut world).session(S2), Some(&entry("自動", false)));
        assert!(rename(&mut world, (1, "  ", Some(false))).expect("寫得進去"));
        assert_eq!(cached(&mut world).session(S1), None);
    }

    #[test]
    fn unknown_agents_and_odd_session_ids_are_refused() {
        let (_home, mut world) = world_with_agents();
        world.store.insert(agent(5));
        assert!(matches!(rename(&mut world, (4, "x", None)), Err(DisplayNameError::UnknownAgent(4))));
        assert!(matches!(rename(&mut world, (5, "x", None)), Err(DisplayNameError::InvalidSessionId(_))));
    }

    #[test]
    fn a_failed_write_changes_nothing() {
        let (_home, mut world) = world_with_agents();
        std::fs::create_dir_all(display_names_file(&world.paths)).expect("建得了資料夾");
        let mut rx = subscribe(&world.store, Access::Privileged);
        assert!(rename(&mut world, (1, "x", None)).is_err());
        assert_eq!(cached(&mut world).session(S1), None);
        assert!(received(&mut rx).is_empty());
    }

    #[test]
    fn importing_old_names_broadcasts_and_is_idempotent() {
        let (_home, mut world) = world_with_agents();
        let mut rx = subscribe(&world.store, Access::Privileged);
        let old = json!({ S2: { "name": "舊名字", "chosen": true } });
        assert!(import_session_names(&mut world, &old).expect("寫得進去"));
        assert!(!import_session_names(&mut world, &old).expect("寫得進去"));
        let sent = received(&mut rx);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0]["agents"]["2"]["name"], "舊名字");
        assert_eq!(sent[0]["sessions"], json!({ S2: "舊名字" }));
    }

    #[test]
    fn an_external_edit_is_broadcast_and_an_own_write_is_not() {
        let (_home, mut world) = world_with_agents();
        let mut rx = subscribe(&world.store, Access::Privileged);
        let _watcher = watch_display_names(&world.paths.clone(), world.handle()).expect("掛得上監看");
        rename(&mut world, (1, "own", Some(true))).expect("寫得進去");
        assert_eq!(received(&mut rx).len(), 1);
        std::thread::sleep(Duration::from_millis(400));
        world.run_queued_jobs();
        assert!(received(&mut rx).is_empty(), "自己寫的不算外部修改");

        std::fs::write(display_names_file(&world.paths), json!({ "sessions": { S2: { "name": "外面改的" } } }).to_string()).expect("寫得進去");
        let start = Instant::now();
        let got = loop {
            world.run_queued_jobs();
            let got = received(&mut rx);
            if !got.is_empty() || start.elapsed() > Duration::from_secs(5) {
                break got;
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        assert_eq!(got.len(), 1);
        assert_eq!(got[0]["agents"]["2"]["name"], "外面改的");
        assert_eq!(got[0]["agents"]["1"].get("name"), None);
        let current = cached(&mut world).clone();
        assert!(!replace_display_names(&mut world, current));
    }
}
