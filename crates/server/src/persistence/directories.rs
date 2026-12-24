//! 抽屜裡的「資料夾」清單：`directories.ts`＋`hostDirectory.ts`。
//! 主機資料夾是 server 啟動時的工作資料夾（工坊是家目錄，`ServerContext::host_directory`），使用者資料夾存在 config.json。
//!
//! 跟 TS 的差別：
//! - `~` 展開需要家目錄：TS 讀 `os.homedir()`，這裡一律用 `AppPaths::home()`（測試可以換）。
//! - 相對路徑跟 Node 的 `path.resolve` 一樣以程序的工作資料夾為基準（工坊是家目錄）。
//! - 排序：TS 用 `localeCompare`（ICU 的語系排序），這裡用「不分大小寫比較，相同再分大小寫」近似；
//!   英數名稱的結果一樣，中文名稱可能跟 ICU 的筆畫／拼音順序不同（只影響抽屜裡同一組的先後）。

use std::cmp::Ordering;
use std::path::{Component, Path, PathBuf};

use serde_json::{Map, Value};

use crate::core::constants::DIRECTORY_WRITE_FAILED_REASON;
use crate::core::messages::{Directory, DirectorySource, ServerMessage};
use crate::core::paths::AppPaths;

use super::config::{read_config, user_directory_with_characters, write_config, UserDirectory, UserDirectoryInput};
use super::projects::{self, HideProject};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostDirectoryEntry {
    pub name: String,
    pub path: String,
}

/// 資料夾名稱（最後一段，根目錄時用整個路徑）。
pub fn directory_name_for(path: &Path) -> String {
    path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| path.to_string_lossy().into_owned())
}

pub fn host_directory(path: &Path) -> HostDirectoryEntry {
    HostDirectoryEntry { name: directory_name_for(path), path: path.to_string_lossy().into_owned() }
}

/// `~` 展開成家目錄（TS 的 expandTilde 讀 os.homedir()；這裡明確傳入）。
#[derive(Debug, Clone, Copy)]
pub struct ExpandTilde<'a> {
    pub raw: &'a str,
    pub home: &'a Path,
}

/// 只展開開頭的 `~`（`~`、`~/x`、`~\x`）；中間的 `~` 是合法的資料夾名稱。其他照打的（去掉前後空白）回傳。
pub fn expand_tilde(input: ExpandTilde<'_>) -> String {
    let trimmed = input.raw.trim();
    if trimmed == "~" {
        return input.home.to_string_lossy().into_owned();
    }
    match trimmed.strip_prefix("~/").or_else(|| trimmed.strip_prefix("~\\")) {
        Some(rest) => resolve_path(&input.home.join(rest).to_string_lossy()),
        None => trimmed.to_owned(),
    }
}

/// Node 的 `path.resolve(p)`：相對路徑接在工作資料夾後面，再把 `.`、`..`、重複與結尾的分隔符號整理掉（只看字面，不碰檔案系統）。
pub fn resolve_path(raw: &str) -> String {
    let path = Path::new(raw);
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        // 工作資料夾讀不到（被刪掉）時退回原樣：Node 的 process.cwd() 這時也會丟錯。
        std::env::current_dir().map(|cwd| cwd.join(path)).unwrap_or_else(|_| path.to_path_buf())
    };
    let normalized = absolute.components().fold(PathBuf::new(), |mut out, component| {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                // 根目錄的上一層還是根目錄（跟 path.resolve 一樣）。
                if matches!(out.components().next_back(), Some(Component::Normal(_))) {
                    out.pop();
                }
            }
            other => out.push(other.as_os_str()),
        }
        out
    });
    normalized.to_string_lossy().into_owned()
}

/// 比對用的正規化（去掉結尾分隔符號、Windows 不分大小寫）。
///
/// 注意：這個版本**不展開 `~`**（沒有家目錄可用）。要比對使用者打的路徑時用 [`directory_key`]。
pub fn normalize_directory_path(raw: &str) -> String {
    case_fold(resolve_path(raw.trim()))
}

/// 去重／比對用的 key：展開 `~`、resolve，Windows 不分大小寫（因為它的檔案系統不分）。
#[derive(Debug, Clone, Copy)]
pub struct DirectoryKey<'a> {
    pub raw: &'a str,
    pub home: &'a Path,
}

pub fn directory_key(input: DirectoryKey<'_>) -> String {
    case_fold(resolve_path(&expand_tilde(ExpandTilde { raw: input.raw, home: input.home })))
}

fn case_fold(path: String) -> String {
    if cfg!(windows) {
        path.to_lowercase()
    } else {
        path
    }
}

/// 驗證使用者打的路徑：要存在、要是資料夾。成功時回傳展開後的絕對路徑（存檔的就是它，前端永遠不必再展開 `~`）。
pub(super) fn validate_directory_path(input: ExpandTilde<'_>) -> Result<String, String> {
    let trimmed = input.raw.trim();
    if trimmed.is_empty() {
        return Err("要填資料夾的路徑。".to_owned());
    }
    let resolved = resolve_path(&expand_tilde(ExpandTilde { raw: trimmed, home: input.home }));
    match std::fs::metadata(&resolved) {
        Err(_) => Err(format!("找不到這個資料夾：{resolved}")),
        Ok(meta) if !meta.is_dir() => Err(format!("這是檔案，不是資料夾：{resolved}")),
        Ok(_) => Ok(resolved),
    }
}

/// 存著的使用者資料夾 → 前端看到的樣子。
pub fn user_directory(user: &UserDirectory) -> Directory {
    Directory {
        name: user.name.clone(),
        path: user.path.clone(),
        source: DirectorySource::User,
        characters: user.characters.clone(),
        character_order: user.character_order,
        tags: user.tags.clone(),
        last_used: None,
    }
}

#[derive(Debug, Clone, Copy)]
pub struct DirectoryUnion<'a> {
    pub user_directories: &'a [UserDirectory],
    pub host_directories: &'a [HostDirectoryEntry],
    /// 自動偵測到的 git repo 路徑；同路徑時主機的、使用者的都贏過它。
    pub detected: &'a [String],
    /// [`directory_key`] → 最後一次開 agent 的時間（毫秒）。
    pub last_used: &'a Map<String, Value>,
    pub home: &'a Path,
}

/// `buildDirectoryUnion`：以正規化路徑去重，同路徑使用者的贏（使用者取的名字蓋過主機的）；主機的排前面，
/// 各組依名稱排序。純函式（不讀檔）。
pub fn build_directory_union(input: DirectoryUnion<'_>) -> Vec<Directory> {
    let key = |raw: &str| directory_key(DirectoryKey { raw, home: input.home });
    let hosts = input.host_directories.iter().map(|host| {
        (key(&host.path), Directory {
            name: host.name.clone(),
            path: host.path.clone(),
            source: DirectorySource::Host,
            characters: None,
            character_order: None,
            tags: Vec::new(),
            last_used: None,
        })
    });
    let detected = input.detected.iter().map(|path| {
        (key(path), Directory {
            name: directory_name_for(Path::new(path)),
            path: path.clone(),
            source: DirectorySource::Detected,
            characters: None,
            character_order: None,
            tags: Vec::new(),
            last_used: None,
        })
    });
    let users = input.user_directories.iter().map(|user| (key(&user.path), user_directory(user)));
    // 後放的蓋掉同 key 的（偵測 < 主機 < 使用者）；加入順序不重要，最後會排序。
    let by_path: indexmap::IndexMap<String, Directory> = detected.chain(hosts).chain(users).collect();
    let mut directories: Vec<Directory> = by_path
        .into_iter()
        .map(|(key, directory)| Directory { last_used: input.last_used.get(&key).and_then(Value::as_u64), ..directory })
        .collect();
    directories.sort_by(|a, b| source_rank(a.source).cmp(&source_rank(b.source)).then_with(|| compare_names(&a.name, &b.name)));
    directories
}

fn source_rank(source: DirectorySource) -> u8 {
    match source {
        DirectorySource::Host => 0,
        DirectorySource::User | DirectorySource::Detected => 1,
    }
}

/// `localeCompare` 的近似（見模組說明）。
fn compare_names(a: &str, b: &str) -> Ordering {
    a.to_lowercase().cmp(&b.to_lowercase()).then_with(|| b.cmp(a))
}

/// 主機資料夾＋使用者資料夾（同路徑以使用者的為準），照 TS 的順序。
#[derive(Debug, Clone, Copy)]
pub struct ListDirectories<'a> {
    pub paths: &'a AppPaths,
    /// 設定「顯示主機資料夾」關掉時是空的（client 區塊決定）。
    pub host_directories: &'a [HostDirectoryEntry],
}

pub fn list_directories(request: ListDirectories<'_>) -> Vec<Directory> {
    let config = read_config(request.paths);
    build_directory_union(DirectoryUnion {
        user_directories: &config.user_directories,
        host_directories: request.host_directories,
        detected: &projects::detected_projects(request.paths, &config),
        last_used: &projects::last_used(request.paths),
        home: request.paths.home(),
    })
}

#[derive(Debug, Clone, Copy)]
pub struct DirectoryAt<'a> {
    pub paths: &'a AppPaths,
    pub launch_path: &'a str,
    pub host_directories: &'a [HostDirectoryEntry],
}

/// 啟動位置對應的資料夾（取名字與預設角色用）。
pub fn directory_at(request: DirectoryAt<'_>) -> Option<Directory> {
    let home = request.paths.home();
    let target = directory_key(DirectoryKey { raw: request.launch_path, home });
    list_directories(ListDirectories { paths: request.paths, host_directories: request.host_directories })
        .into_iter()
        .find(|directory| directory_key(DirectoryKey { raw: &directory.path, home }) == target)
}

/// `saveDirectory`／`removeDirectory` 訊息（整個物件，照 TS 驗證）。
#[derive(Debug, Clone, Copy)]
pub enum DirectoryEdit<'a> {
    Save(&'a Map<String, Value>),
    Remove(&'a Map<String, Value>),
}

#[derive(Debug, Clone, Copy)]
pub struct DirectoryMessage<'a> {
    pub paths: &'a AppPaths,
    pub edit: DirectoryEdit<'a>,
    pub host_directories: &'a [HostDirectoryEntry],
}

/// 回傳要送給發訊者的回覆（`directorySaved`／`directoryRejected`……）與要廣播的 `directoriesLoaded`（有變才有）。
///
/// 順序照 TS：存成功時**先廣播**清單、**再回覆**發訊者 `directorySaved`（前端拿存檔後的名字去對區域對照）。
#[derive(Debug, Clone, PartialEq)]
pub struct DirectoryReply {
    pub to_sender: Option<ServerMessage>,
    pub broadcast: Option<ServerMessage>,
}

pub fn handle_directory_message(message: DirectoryMessage<'_>) -> DirectoryReply {
    match message.edit {
        DirectoryEdit::Save(msg) => handle_save(SaveInput { message: &message, msg }),
        DirectoryEdit::Remove(msg) => handle_remove(SaveInput { message: &message, msg }),
    }
}

#[derive(Clone, Copy)]
struct SaveInput<'a> {
    message: &'a DirectoryMessage<'a>,
    msg: &'a Map<String, Value>,
}

fn string_field<'a>(msg: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    msg.get(key).and_then(Value::as_str)
}

fn directories_loaded(message: &DirectoryMessage<'_>) -> ServerMessage {
    ServerMessage::DirectoriesLoaded {
        directories: list_directories(ListDirectories { paths: message.paths, host_directories: message.host_directories }),
    }
}

fn rejected(path: &str, reason: String) -> DirectoryReply {
    DirectoryReply { to_sender: Some(ServerMessage::DirectoryRejected { path: path.to_owned(), reason }), broadcast: None }
}

fn handle_save(input: SaveInput<'_>) -> DirectoryReply {
    let SaveInput { message, msg } = input;
    let submitted_path = string_field(msg, "path").unwrap_or("");
    let home = message.paths.home();
    let mut config = read_config(message.paths);
    let submitted_key = directory_key(DirectoryKey { raw: submitted_path, home });
    // 只是改既有那一筆的名稱、標籤：資料夾已經不在硬碟上也要能改，不必再驗證路徑
    let unmoved = string_field(msg, "previousPath")
        .filter(|previous| directory_key(DirectoryKey { raw: previous, home }) == submitted_key)
        .and_then(|_| config.user_directories.iter().find(|entry| directory_key(DirectoryKey { raw: &entry.path, home }) == submitted_key))
        .map(|entry| entry.path.clone());
    let resolved = match unmoved.map_or_else(|| validate_directory_path(ExpandTilde { raw: submitted_path, home }), Ok) {
        Ok(resolved) => resolved,
        Err(reason) => return rejected(submitted_path, reason),
    };
    let typed_name = string_field(msg, "name").unwrap_or("").trim();
    let name = if typed_name.is_empty() { directory_name_for(Path::new(&resolved)) } else { typed_name.to_owned() };

    let new_key = directory_key(DirectoryKey { raw: &resolved, home });
    let previous_key = string_field(msg, "previousPath").map(|raw| directory_key(DirectoryKey { raw, home }));
    // 訊息沒帶 tags（編輯視窗、改名都不帶）就沿用原本的，不能把標籤洗掉。
    let edited_key = previous_key.as_ref().unwrap_or(&new_key);
    let kept_tags = config
        .user_directories
        .iter()
        .find(|entry| directory_key(DirectoryKey { raw: &entry.path, home }) == *edited_key)
        .map_or(Value::Null, |entry| Value::from(entry.tags.clone()));
    // 拿掉正在編輯的那筆，以及目標路徑上已經有的那筆：改指到既有資料夾時合併，不會重複。
    config.user_directories.retain(|entry| {
        let key = directory_key(DirectoryKey { raw: &entry.path, home });
        key != new_key && Some(&key) != previous_key.as_ref()
    });
    let stored = user_directory_with_characters(UserDirectoryInput {
        name: &name,
        path: &resolved,
        characters: msg.get("characters").unwrap_or(&Value::Null),
        character_order: msg.get("characterOrder").unwrap_or(&Value::Null),
        tags: msg.get("tags").unwrap_or(&kept_tags),
    });
    projects::unhide(&mut config, &new_key);
    config.user_directories.push(stored.clone());
    if let Err(error) = write_config(message.paths, &config) {
        eprintln!("[Pixel Agents] 寫 config.json 失敗：{error}");
        return rejected(submitted_path, DIRECTORY_WRITE_FAILED_REASON.to_owned());
    }
    DirectoryReply {
        to_sender: Some(ServerMessage::DirectorySaved { directory: user_directory(&stored) }),
        broadcast: Some(directories_loaded(message)),
    }
}

/// 刪除只是記帳上的變動：已經在那個資料夾跑的 agent 不受影響。
fn handle_remove(input: SaveInput<'_>) -> DirectoryReply {
    let SaveInput { message, msg } = input;
    let Some(raw_path) = string_field(msg, "path") else {
        return DirectoryReply { to_sender: None, broadcast: None };
    };
    let home = message.paths.home();
    let mut config = read_config(message.paths);
    let key = directory_key(DirectoryKey { raw: raw_path, home });
    config.user_directories.retain(|entry| directory_key(DirectoryKey { raw: &entry.path, home }) != key);
    projects::hide_detected(&mut config, HideProject { paths: message.paths, key: &key });
    if let Err(error) = write_config(message.paths, &config) {
        eprintln!("[Pixel Agents] 寫 config.json 失敗：{error}");
        return rejected(raw_path, DIRECTORY_WRITE_FAILED_REASON.to_owned());
    }
    DirectoryReply { to_sender: None, broadcast: Some(directories_loaded(message)) }
}

#[cfg(test)]
mod tests {
    use super::super::config::test_support::temp_paths;
    use super::*;
    use serde_json::json;

    struct Fixture {
        _home: tempfile::TempDir,
        paths: AppPaths,
        alpha: String,
        beta: String,
    }

    fn fixture() -> Fixture {
        let (home, paths) = temp_paths();
        let alpha = home.path().join("alpha");
        let beta = home.path().join("beta");
        std::fs::create_dir_all(&alpha).expect("建得了資料夾");
        std::fs::create_dir_all(&beta).expect("建得了資料夾");
        Fixture {
            alpha: resolve_path(&alpha.to_string_lossy()),
            beta: resolve_path(&beta.to_string_lossy()),
            _home: home,
            paths,
        }
    }

    fn object(value: Value) -> Map<String, Value> {
        value.as_object().cloned().expect("物件")
    }

    fn save(fx: &Fixture, msg: Value) -> DirectoryReply {
        let msg = object(msg);
        handle_directory_message(DirectoryMessage { paths: &fx.paths, edit: DirectoryEdit::Save(&msg), host_directories: &[] })
    }

    fn remove(fx: &Fixture, msg: Value) -> DirectoryReply {
        let msg = object(msg);
        handle_directory_message(DirectoryMessage { paths: &fx.paths, edit: DirectoryEdit::Remove(&msg), host_directories: &[] })
    }

    fn stored(fx: &Fixture) -> Vec<Value> {
        read_config(&fx.paths).user_directories.iter().map(super::super::config::user_directory_value).collect()
    }

    fn host(name: &str, path: &str) -> HostDirectoryEntry {
        HostDirectoryEntry { name: name.into(), path: path.into() }
    }

    fn user(name: &str, path: &str) -> UserDirectory {
        UserDirectory { name: name.into(), path: path.into(), characters: None, character_order: None, tags: Vec::new() }
    }

    // ── 基本 ──

    #[test]
    fn names_are_the_last_segment_or_the_whole_root() {
        assert_eq!(directory_name_for(Path::new("/home/me/proj/")), "proj");
        assert_eq!(directory_name_for(Path::new("/")), "/");
        let host = host_directory(Path::new("/srv/app"));
        assert_eq!(host.name, "app");
    }

    #[test]
    fn tilde_only_expands_at_the_start() {
        let home = Path::new("/home/me");
        assert_eq!(expand_tilde(ExpandTilde { raw: " ~ ", home }), "/home/me");
        assert!(expand_tilde(ExpandTilde { raw: "~/p", home }).ends_with("p"));
        assert_eq!(expand_tilde(ExpandTilde { raw: "/a/~b", home }), "/a/~b");
    }

    #[test]
    fn resolve_drops_dots_and_trailing_separators() {
        let base = std::env::temp_dir().join("x");
        let raw = format!("{}{}..{}y{}.{}", base.display(), std::path::MAIN_SEPARATOR, std::path::MAIN_SEPARATOR, std::path::MAIN_SEPARATOR, std::path::MAIN_SEPARATOR);
        assert_eq!(resolve_path(&raw), resolve_path(&std::env::temp_dir().join("y").to_string_lossy()));
    }

    // ── 聯集 ──

    #[test]
    fn union_badges_each_side_and_keeps_both_when_paths_differ() {
        let fx = fixture();
        let union = build_directory_union(DirectoryUnion {
            user_directories: &[user("Mine", &fx.alpha)],
            host_directories: &[host("beta", &fx.beta)],
            detected: &[],
            last_used: &Map::new(),
            home: fx.paths.home(),
        });
        let names: Vec<(&str, DirectorySource)> = union.iter().map(|d| (d.name.as_str(), d.source)).collect();
        assert_eq!(names, vec![("beta", DirectorySource::Host), ("Mine", DirectorySource::User)]);
    }

    #[test]
    fn union_dedupes_by_path_with_the_user_entry_winning_even_through_tilde_and_trailing_separator() {
        let fx = fixture();
        let union = build_directory_union(DirectoryUnion {
            user_directories: &[user("My Project", &format!("{}{}", fx.alpha, std::path::MAIN_SEPARATOR))],
            host_directories: &[host("alpha", "~/alpha")],
            detected: &[],
            last_used: &Map::new(),
            home: fx.paths.home(),
        });
        assert_eq!(union.len(), 1);
        assert_eq!(union[0].source, DirectorySource::User);
        assert_eq!(union[0].name, "My Project");
    }

    #[test]
    fn union_leads_with_host_rows_then_user_rows_each_alphabetical() {
        let fx = fixture();
        let union = build_directory_union(DirectoryUnion {
            user_directories: &[user("zulu", "/g"), user("Alpha", "/a")],
            host_directories: &[host("mike", &fx.beta)],
            detected: &[],
            last_used: &Map::new(),
            home: fx.paths.home(),
        });
        assert_eq!(union.iter().map(|d| d.name.as_str()).collect::<Vec<_>>(), vec!["mike", "Alpha", "zulu"]);
    }

    #[test]
    fn detected_projects_yield_to_saved_ones_and_carry_when_they_were_last_used() {
        let fx = fixture();
        let beta_key = directory_key(DirectoryKey { raw: &fx.beta, home: fx.paths.home() });
        let last_used: Map<String, Value> = [(beta_key, json!(42))].into_iter().collect();
        let union = build_directory_union(DirectoryUnion {
            user_directories: &[user("Mine", &fx.alpha)],
            host_directories: &[],
            detected: &[fx.alpha.clone(), fx.beta.clone()],
            last_used: &last_used,
            home: fx.paths.home(),
        });
        let rows: Vec<_> = union.iter().map(|d| (d.name.as_str(), d.source, d.last_used)).collect();
        assert_eq!(rows, vec![("beta", DirectorySource::Detected, Some(42)), ("Mine", DirectorySource::User, None)]);
    }

    // ── 存與刪 ──

    #[test]
    fn tags_are_cleaned_and_survive_an_edit_that_does_not_mention_them() {
        let fx = fixture();
        save(&fx, json!({ "name": "Mine", "path": fx.alpha, "tags": [" 工作 ", "", "工作", 3, "web"] }));
        save(&fx, json!({ "name": "Renamed", "path": fx.beta, "previousPath": fx.alpha }));
        let tags = || read_config(&fx.paths).user_directories[0].tags.clone();
        assert_eq!(stored(&fx), vec![json!({ "name": "Renamed", "path": fx.beta })]);
        assert_eq!(tags(), vec!["工作", "web"]);
        save(&fx, json!({ "name": "Renamed", "path": fx.beta, "previousPath": fx.beta, "tags": [] }));
        assert!(tags().is_empty());
    }

    #[test]
    fn save_persists_broadcasts_then_acks_with_the_stored_entry() {
        let fx = fixture();
        let reply = save(&fx, json!({ "type": "saveDirectory", "name": "Mine", "path": fx.alpha }));
        assert_eq!(stored(&fx), vec![json!({ "name": "Mine", "path": fx.alpha })]);
        let expected = Directory {
            name: "Mine".into(),
            path: fx.alpha.clone(),
            source: DirectorySource::User,
            characters: None,
            character_order: None,
            tags: Vec::new(),
            last_used: None,
        };
        assert_eq!(reply.broadcast, Some(ServerMessage::DirectoriesLoaded { directories: vec![expected.clone()] }));
        assert_eq!(reply.to_sender, Some(ServerMessage::DirectorySaved { directory: expected }));
    }

    #[test]
    fn save_stores_the_expanded_path_and_falls_back_to_the_basename() {
        let fx = fixture();
        save(&fx, json!({ "name": "   ", "path": "~/alpha" }));
        assert_eq!(stored(&fx), vec![json!({ "name": "alpha", "path": fx.alpha })]);
    }

    #[test]
    fn a_bad_path_is_rejected_with_the_path_as_typed_and_nothing_is_saved() {
        let fx = fixture();
        let reply = save(&fx, json!({ "name": "Broken", "path": "~/nope" }));
        assert!(stored(&fx).is_empty());
        assert_eq!(reply.broadcast, None);
        let Some(ServerMessage::DirectoryRejected { path, reason }) = reply.to_sender else { panic!("要回 directoryRejected") };
        assert_eq!(path, "~/nope");
        assert!(reason.starts_with("找不到這個資料夾："), "{reason}");
        let empty = save(&fx, json!({ "path": "  " }));
        assert!(matches!(empty.to_sender, Some(ServerMessage::DirectoryRejected { reason, .. }) if reason == "要填資料夾的路徑。"));
    }

    #[test]
    fn a_file_is_not_a_directory() {
        let fx = fixture();
        let file = fx.paths.home().join("file.txt");
        std::fs::write(&file, "x").expect("寫得進去");
        let reply = save(&fx, json!({ "path": file.to_string_lossy() }));
        assert!(matches!(reply.to_sender, Some(ServerMessage::DirectoryRejected { reason, .. }) if reason.starts_with("這是檔案，不是資料夾：")));
    }

    #[test]
    fn an_edit_renames_and_repoints_the_entry_named_by_previous_path() {
        let fx = fixture();
        save(&fx, json!({ "name": "Mine", "path": fx.alpha, "characters": [1, 2] }));
        save(&fx, json!({ "name": "Renamed", "path": fx.beta, "previousPath": fx.alpha, "characters": [4] }));
        assert_eq!(stored(&fx), vec![json!({ "name": "Renamed", "path": fx.beta, "characters": [4] })]);
    }

    #[test]
    fn default_characters_are_validated_and_the_default_order_is_not_stored() {
        let fx = fixture();
        save(&fx, json!({ "name": "Mine", "path": fx.alpha, "characters": [3, 1, 3, -1, 2.5, "x", 0], "characterOrder": "random" }));
        save(&fx, json!({ "name": "Other", "path": fx.beta, "characters": [2], "characterOrder": "priority" }));
        assert_eq!(
            stored(&fx),
            vec![
                json!({ "name": "Mine", "path": fx.alpha, "characters": [3, 1, 0], "characterOrder": "random" }),
                json!({ "name": "Other", "path": fx.beta, "characters": [2] }),
            ]
        );
    }

    #[test]
    fn remove_drops_only_that_entry_and_rebroadcasts() {
        let fx = fixture();
        save(&fx, json!({ "name": "Mine", "path": fx.alpha }));
        save(&fx, json!({ "name": "Other", "path": fx.beta }));
        let reply = remove(&fx, json!({ "path": format!("{}{}", fx.alpha, std::path::MAIN_SEPARATOR) }));
        assert_eq!(stored(&fx), vec![json!({ "name": "Other", "path": fx.beta })]);
        assert_eq!(reply.to_sender, None);
        assert!(matches!(reply.broadcast, Some(ServerMessage::DirectoriesLoaded { directories }) if directories.len() == 1));
        assert_eq!(remove(&fx, json!({ "path": 3 })), DirectoryReply { to_sender: None, broadcast: None });
    }

    #[test]
    fn failed_writes_are_rejections_not_saves() {
        let fx = fixture();
        save(&fx, json!({ "name": "Mine", "path": fx.alpha }));
        // config.json 變成資料夾：rename 不過去，寫入失敗。
        std::fs::remove_file(fx.paths.config_file()).expect("刪得掉");
        std::fs::create_dir_all(fx.paths.config_file()).expect("建得了資料夾");
        let saved = save(&fx, json!({ "name": "Other", "path": fx.beta }));
        assert!(matches!(&saved.to_sender, Some(ServerMessage::DirectoryRejected { reason, .. }) if reason == DIRECTORY_WRITE_FAILED_REASON));
        assert_eq!(saved.broadcast, None);
        let removed = remove(&fx, json!({ "path": fx.alpha }));
        assert!(matches!(&removed.to_sender, Some(ServerMessage::DirectoryRejected { path, .. }) if *path == fx.alpha));
    }

    #[test]
    fn a_folder_that_is_gone_can_still_be_renamed_but_not_added() {
        let fx = fixture();
        save(&fx, json!({ "name": "Mine", "path": fx.alpha }));
        std::fs::remove_dir(&fx.alpha).expect("刪得掉");
        save(&fx, json!({ "name": "Renamed", "path": fx.alpha, "previousPath": fx.alpha }));
        assert_eq!(stored(&fx), vec![json!({ "name": "Renamed", "path": fx.alpha })]);
        remove(&fx, json!({ "path": fx.alpha }));
        let again = save(&fx, json!({ "path": fx.alpha, "previousPath": fx.alpha }));
        assert!(matches!(again.to_sender, Some(ServerMessage::DirectoryRejected { .. })));
    }

    // ── directoryAt ──

    #[test]
    fn directory_at_uses_the_users_name_and_matches_any_spelling() {
        let fx = fixture();
        save(&fx, json!({ "name": "Side Project", "path": fx.alpha }));
        let hosts = [host("beta", &fx.beta), host("alpha", &fx.alpha)];
        let at = |launch_path: &str| directory_at(DirectoryAt { paths: &fx.paths, launch_path, host_directories: &hosts });
        assert_eq!(at(&fx.alpha).map(|d| d.name), Some("Side Project".into()));
        assert_eq!(at(&format!("{}{}", fx.alpha, std::path::MAIN_SEPARATOR)).map(|d| d.name), Some("Side Project".into()));
        assert_eq!(at("~/beta").map(|d| (d.name, d.source)), Some(("beta".into(), DirectorySource::Host)));
        assert_eq!(at(&fx.paths.home().join("elsewhere").to_string_lossy()), None);
    }

    #[cfg(windows)]
    #[test]
    fn windows_paths_compare_without_case() {
        assert_eq!(normalize_directory_path("C:\\Work\\Proj\\"), normalize_directory_path("c:/work/proj"));
    }
}
