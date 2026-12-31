//! 「💬 新對話」的後續（前端見 chat-tools.js）：
//! - 列出以前的對話（小程式 chats 資料夾底下那些），可以再接著聊
//! - 「搬到專案」：把一段對話的紀錄搬到某個專案資料夾，之後在那個專案接著同一段對話（pixel-agents 的「繼續對話」會在那裡找紀錄）
//! - 刪除：左側「依資料夾」的 💬 對話右鍵刪除，對話資料夾和它的紀錄一起移到資源回收筒
//! - 清理：從來沒有聊過的空對話資料夾，放超過一天就刪掉，免得越積越多
//!
//! Claude Code 把對話紀錄放在 ~/.claude/projects/<工作資料夾編碼>/<sessionId>.jsonl；
//! 資料夾編碼是把路徑裡英文字母與數字以外的字元都換成「-」（例如 C:\Users\me\雪板 → C--Users-me---）。

use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, SystemTime},
};

const SESSION_EXTENSION: &str = "jsonl";
/// 列表最多列幾段
const MAX_LISTED: usize = 300;
/// 釘選的對話（sessionId 的清單）存在小程式資料夾的這個檔案
const PINS_FILE: &str = "chat-pins.json";
/// 找標題時最多讀幾行（紀錄可能很長）
const TITLE_SCAN_LINES: usize = 400;
const TITLE_MAX_CHARS: usize = 60;
/// Windows 回收筒「檔案正在使用中」的錯誤碼（COPYENGINE_E_SHARING_VIOLATION_SRC）
const FILE_IN_USE: u32 = 0x80270027;
/// 沒聊過的空對話資料夾放多久才清掉
const EMPTY_CHAT_MAX_AGE: Duration = Duration::from_secs(24 * 60 * 60);

pub(crate) fn projects_dir() -> Option<PathBuf> {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })?;
    Some(PathBuf::from(home).join(".claude").join("projects"))
}

fn chats_root() -> Option<PathBuf> {
    Some(crate::platform::app_dir()?.join(crate::CHATS_DIR))
}

/// Claude Code 的工作資料夾編碼：英文字母與數字以外都換成 -
fn encode(path: &Path) -> String {
    path.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

fn session_file(directory: &Path, session_id: &str) -> Option<PathBuf> {
    Some(projects_dir()?.join(encode(directory)).join(format!("{session_id}.{SESSION_EXTENSION}")))
}

fn is_session_id(id: &str) -> bool {
    id.len() == 36 && id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
}

/// 對話標題：Claude 自己取的標題（ai-title）優先，沒有就用第一句使用者打的話
fn title_of(file: &Path) -> String {
    let Ok(handle) = std::fs::File::open(file) else {
        return String::new();
    };
    let lines: Vec<Value> = BufReader::new(handle)
        .lines()
        .map_while(Result::ok)
        .take(TITLE_SCAN_LINES)
        .filter_map(|line| serde_json::from_str(&line).ok())
        .collect();
    let ai_title = lines.iter().rev().find_map(|line| (line["type"] == "ai-title").then(|| line["aiTitle"].as_str().map(str::to_string)).flatten());
    let first_prompt = || {
        lines.iter().find_map(|line| {
            let is_typed = line["type"] == "user" && line["origin"]["kind"] == "human";
            is_typed.then(|| line["message"]["content"].as_str().map(str::to_string)).flatten()
        })
    };
    ai_title.or_else(first_prompt).unwrap_or_default().chars().take(TITLE_MAX_CHARS).collect()
}

/// 以前的對話：[{ sessionId, title, directory, updatedAt }]，新的在前
/// async：會逐行讀對話紀錄找標題，不要佔主執行緒（同步的 command 會在主執行緒跑）
#[tauri::command]
pub async fn chat_list() -> Vec<Value> {
    tauri::async_runtime::spawn_blocking(chat_list_now).await.unwrap_or_default()
}

/// chat_list 的本體：會讀檔或查系統，所以在背景執行緒跑，不佔住其他指令共用的執行緒
fn chat_list_now() -> Vec<Value> {
    let (Some(root), Some(projects)) = (chats_root(), projects_dir()) else {
        return Vec::new();
    };
    let folders: Vec<PathBuf> = std::fs::read_dir(&root).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| path.is_dir()).collect();
    let pins = read_pins();
    // 先只看修改時間決定要列哪些，再讀它們的標題：對話多時不用每個紀錄都打開
    let sessions: Vec<(u64, bool, (String, PathBuf, &PathBuf))> = folders
        .iter()
        .flat_map(|folder| {
            let transcripts = std::fs::read_dir(projects.join(encode(folder))).into_iter().flatten().flatten().map(|entry| entry.path());
            transcripts
                .filter(|path| path.extension().is_some_and(|ext| ext == SESSION_EXTENSION))
                .filter_map(|path| {
                    let session_id = path.file_stem()?.to_str()?.to_string();
                    let modified = std::fs::metadata(&path).and_then(|meta| meta.modified()).ok()?;
                    let updated = modified.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
                    let is_pinned = pins.contains(&session_id);
                    Some((updated, is_pinned, (session_id, path, folder)))
                })
                .collect::<Vec<_>>()
        })
        .collect();
    let updated_of: HashMap<PathBuf, u64> = sessions.iter().map(|(updated, _, (_, path, _))| (path.clone(), *updated)).collect();
    crate::pages::ordered(sessions, MAX_LISTED)
        .into_iter()
        .map(|(session_id, path, folder)| {
            let updated = updated_of.get(&path).copied().unwrap_or(0);
            json!({ "sessionId": session_id, "title": cached_title(&path, updated), "directory": folder.to_string_lossy(), "updatedAt": updated, "isPinned": pins.contains(&session_id) })
        })
        .collect()
}

/// 讀過的對話標題：紀錄路徑 →（修改時間, 標題）。清單會定時重列（chat-tools.js 的登記同步），紀錄沒動就不必重讀
static TITLES: Mutex<Option<HashMap<PathBuf, (u64, String)>>> = Mutex::new(None);

fn cached_title(file: &Path, updated: u64) -> String {
    let cached = TITLES.lock().ok().and_then(|cache| cache.as_ref()?.get(file).filter(|(saved, _)| *saved == updated).map(|(_, title)| title.clone()));
    if let Some(title) = cached {
        return title;
    }
    let title = title_of(file);
    if let Ok(mut cache) = TITLES.lock() {
        cache.get_or_insert_with(HashMap::new).insert(file.to_path_buf(), (updated, title.clone()));
    }
    title
}

fn pins_file() -> Option<PathBuf> {
    Some(crate::platform::app_dir()?.join(PINS_FILE))
}

/// 檔案不存在（還沒釘選過）或壞了：當作沒有釘選
fn read_pins() -> Vec<String> {
    pins_file().and_then(|file| std::fs::read_to_string(file).ok()).and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

fn write_pins(pins: &[String]) -> Result<(), String> {
    let file = pins_file().ok_or("找不到小程式資料夾")?;
    let text = serde_json::to_string(pins).map_err(|e| e.to_string())?;
    std::fs::write(file, text).map_err(|e| format!("釘選存不進去：{e}"))
}

/// 釘選或取消釘選一段對話後的清單（純計算）
fn with_pin(pins: &[String], session_id: &str, is_pinned: bool) -> Vec<String> {
    let others = pins.iter().filter(|id| id.as_str() != session_id).cloned();
    if is_pinned {
        others.chain([session_id.to_string()]).collect()
    } else {
        others.collect()
    }
}

/// 釘選／取消釘選：釘選的排在清單最上面、不佔數量上限、批次清理時不會被清
#[tauri::command]
pub async fn chat_set_pinned(session_id: String, pinned: bool) -> Result<(), String> {
    if !is_session_id(&session_id) {
        return Err("對話編號不正確".to_string());
    }
    write_pins(&with_pin(&read_pins(), &session_id, pinned))
}

/// 把一段對話的紀錄從 from（對話資料夾）搬到 to（專案資料夾）。搬完回傳 to，前端再用 pixel-agents 的「繼續對話」在那裡接著聊
#[tauri::command]
pub async fn chat_move(session_id: String, from: String, to: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || chat_move_now(session_id, from, to)).await.map_err(|e| e.to_string())?
}

/// chat_move 的本體：會讀檔或查系統，所以在背景執行緒跑，不佔住其他指令共用的執行緒
fn chat_move_now(session_id: String, from: String, to: String) -> Result<String, String> {
    if !is_session_id(&session_id) {
        return Err("對話編號不正確".to_string());
    }
    let target = PathBuf::from(&to);
    if !target.is_dir() {
        return Err(format!("找不到資料夾：{to}"));
    }
    let source = session_file(Path::new(&from), &session_id).filter(|path| path.is_file()).ok_or("找不到這段對話的紀錄（可能還沒聊過）")?;
    let destination = session_file(&target, &session_id).ok_or("找不到 Claude 的資料夾")?;
    if destination.exists() {
        return Err("那個專案裡已經有這段對話了".to_string());
    }
    let folder = destination.parent().ok_or("找不到 Claude 的資料夾")?;
    std::fs::create_dir_all(folder).map_err(|e| format!("建立資料夾失敗：{e}"))?;
    move_file(&source, &destination)?;
    // 對話用到的附件（工具結果等）放在同名資料夾，有的話一起搬
    let attachments = source.with_extension("");
    if attachments.is_dir() {
        // 紀錄本身已經搬好了，附件搬不動不算失敗，但要看得到原因
        if let Err(e) = move_file(&attachments, &destination.with_extension("")) {
            eprintln!("對話附件搬移失敗：{e}");
        }
    }
    Ok(to)
}

/// 同一個資料夾嗎：斜線方向、結尾斜線、大小寫都不算（小程式只在 Windows 用 chats）
fn is_same_folder(a: &Path, b: &Path) -> bool {
    let normalize = |path: &Path| path.to_string_lossy().replace('\\', "/").trim_end_matches('/').to_lowercase();
    normalize(a) == normalize(b)
}

/// 要刪的路徑是不是 chats 底下的一個對話資料夾（不能是 chats 本身、更深的地方或別處）
pub(crate) fn is_chat_folder(root: &Path, folder: &Path) -> bool {
    let is_named = folder.file_name().and_then(|name| name.to_str()).is_some_and(|name| !name.is_empty() && name != "." && name != "..");
    is_named && folder.parent().is_some_and(|parent| is_same_folder(parent, root))
}

/// 刪掉一段 💬 對話：對話資料夾和 Claude Code 的紀錄資料夾都移到資源回收筒（刪錯可以還原）。回傳移走幾個；
/// 本來就都不在回 0，不算失敗（不然清單裡的登記永遠拿不掉）
#[tauri::command]
pub async fn chat_delete(directory: String) -> Result<usize, String> {
    tauri::async_runtime::spawn_blocking(move || delete_chat_now(&directory)).await.map_err(|e| e.to_string())?
}

/// chat_delete 的本體：會查程序、動檔案，所以在背景執行緒跑
fn delete_chat_now(directory: &str) -> Result<usize, String> {
    let (root, projects) = chats_root().zip(projects_dir()).ok_or("找不到小程式或 Claude 的資料夾")?;
    let folder = PathBuf::from(directory.trim_end_matches(['\\', '/']));
    if !is_chat_folder(&root, &folder) {
        return Err(format!("這不是 💬 對話的資料夾：{directory}"));
    }
    // 還有 Claude 開在這裡（它會繼續寫紀錄）就不刪；頁面不一定知道每個 agent 的資料夾，這裡用 Claude 自己寫的 session 檔判斷
    let running = crate::claude_sessions::running_pids();
    let is_open = crate::claude_sessions::session_files()
        .iter()
        .filter(|(pid, _)| running.contains(pid))
        .any(|(_, info)| info["cwd"].as_str().is_some_and(|cwd| is_same_folder(Path::new(cwd), &folder)));
    if is_open {
        return Err("這段對話的 agent 還開著，先關掉 agent 才能刪除".to_string());
    }
    let targets: Vec<PathBuf> = [folder.clone(), projects.join(encode(&folder))].into_iter().filter(|path| path.exists()).collect();
    if targets.is_empty() {
        return Ok(0);
    }
    trash::delete_all(&targets).map_err(|e| {
        // 有程式把資料夾當工作目錄（例如還在問「信任這個資料夾？」的 Claude、開在裡面的終端機）
        let is_in_use = e.to_string().contains(&format!("{FILE_IN_USE:#x}"));
        if is_in_use {
            "資料夾還有程式在用（agent 或終端機開在裡面），關掉之後再刪".to_string()
        } else {
            format!("移到資源回收筒失敗：{e}")
        }
    })?;
    Ok(targets.len())
}

/// 這個對話資料夾裡的對話（sessionId）；一個對話資料夾通常只有一段
fn sessions_in(projects: &Path, folder: &Path) -> Vec<String> {
    std::fs::read_dir(projects.join(encode(folder)))
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == SESSION_EXTENSION))
        .filter_map(|path| path.file_stem()?.to_str().map(str::to_string))
        .collect()
}

/// 批次清理：把這些對話資料夾都移到資源回收筒。釘選的不刪（前端不會送來，這裡再擋一次）。
/// 回傳 { deleted: [刪掉的資料夾], failed: [{ directory, error }] }：一個失敗不擋其他的
#[tauri::command]
pub async fn chats_delete(directories: Vec<String>) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let projects = projects_dir().ok_or("找不到 Claude 的資料夾")?;
        let pins = read_pins();
        let results: Vec<(String, Vec<String>, Result<usize, String>)> = directories
            .into_iter()
            .map(|directory| {
                // 先記下裡面是哪幾段對話：刪掉之後就查不到了
                let sessions = sessions_in(&projects, Path::new(directory.trim_end_matches(['\\', '/'])));
                let is_pinned = sessions.iter().any(|id| pins.contains(id));
                let result = if is_pinned { Err("釘選的對話不清理".to_string()) } else { delete_chat_now(&directory) };
                (directory, sessions, result)
            })
            .collect();
        let deleted: Vec<&String> = results.iter().filter(|(_, _, result)| result.is_ok()).map(|(directory, _, _)| directory).collect();
        let failed: Vec<Value> = results.iter().filter_map(|(directory, _, result)| result.as_ref().err().map(|error| json!({ "directory": directory, "error": error }))).collect();
        Ok(json!({ "deleted": deleted, "failed": failed }))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 搬檔：同一顆磁碟直接改名，跨磁碟就複製後刪掉原本的
fn move_file(from: &Path, to: &Path) -> Result<(), String> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    if from.is_dir() {
        return Err("附件資料夾要搬到別顆磁碟，先不處理".to_string());
    }
    std::fs::copy(from, to).map_err(|e| format!("搬對話紀錄失敗：{e}"))?;
    std::fs::remove_file(from).map_err(|e| format!("搬完刪不掉原本的紀錄：{e}"))
}

/// 啟動時清掉沒聊過的空對話資料夾（裡面沒有檔案、也沒有對話紀錄、放超過一天）。聊過的一律留著
pub fn cleanup_empty_chats() {
    let (Some(root), Some(projects)) = (chats_root(), projects_dir()) else {
        return;
    };
    let now = SystemTime::now();
    std::fs::read_dir(&root).into_iter().flatten().flatten().map(|entry| entry.path()).filter(|path| path.is_dir()).for_each(|folder| {
        let is_old = std::fs::metadata(&folder).and_then(|meta| meta.modified()).ok().and_then(|modified| now.duration_since(modified).ok()).is_some_and(|age| age > EMPTY_CHAT_MAX_AGE);
        let is_empty = std::fs::read_dir(&folder).map(|mut entries| entries.next().is_none()).unwrap_or(false);
        let has_transcript = std::fs::read_dir(projects.join(encode(&folder))).map(|mut entries| entries.next().is_some()).unwrap_or(false);
        if is_old && is_empty && !has_transcript {
            let _ = std::fs::remove_dir(&folder);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_like_claude_code() {
        assert_eq!(encode(Path::new(r"C:\Users\user\Desktop\work\acme\pixel-agents-app")), "C--Users-user-Desktop-work-acme-pixel-agents-app");
        assert_eq!(encode(Path::new(r"C:\Users\user\Desktop\雪板")), "C--Users-user-Desktop---");
    }

    #[test]
    fn title_prefers_the_ai_title_then_the_first_prompt() {
        let dir = std::env::temp_dir().join(format!("pa-chat-title-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let with_title = dir.join("a.jsonl");
        std::fs::write(&with_title, "{\"type\":\"user\",\"origin\":{\"kind\":\"human\"},\"message\":{\"content\":\"幫我查天氣\"}}\n{\"type\":\"ai-title\",\"aiTitle\":\"查天氣\"}\n").unwrap();
        assert_eq!(title_of(&with_title), "查天氣");
        let without_title = dir.join("b.jsonl");
        std::fs::write(&without_title, "{\"type\":\"mode\"}\n{\"type\":\"user\",\"origin\":{\"kind\":\"human\"},\"message\":{\"content\":\"你好\"}}\n").unwrap();
        assert_eq!(title_of(&without_title), "你好");
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn pinning_adds_once_and_unpinning_removes() {
        let pins = with_pin(&[], "a", true);
        assert_eq!(with_pin(&pins, "a", true), vec!["a"]);
        assert_eq!(with_pin(&with_pin(&pins, "b", true), "a", false), vec!["b"]);
        assert!(with_pin(&[], "a", false).is_empty());
    }

    // 路徑的寫法（反斜線、不分大小寫）只有 Windows 認得
    #[cfg(windows)]
    #[test]
    fn only_folders_directly_under_chats_can_be_deleted() {
        let root = Path::new(r"C:\Users\me\AppData\Local\pixel-agents-app\chats");
        assert!(is_chat_folder(root, Path::new(r"C:\Users\me\AppData\Local\pixel-agents-app\chats\2026-12-14-155542")));
        assert!(is_chat_folder(root, Path::new("c:/users/me/appdata/local/pixel-agents-app/chats/2026-12-14-155542")));
        assert!(!is_chat_folder(root, root));
        assert!(!is_chat_folder(root, Path::new(r"C:\Users\me\AppData\Local\pixel-agents-app\chats\a\b")));
        assert!(!is_chat_folder(root, Path::new(r"C:\Users\me\AppData\Local\pixel-agents-app\chats\..")));
        assert!(!is_chat_folder(root, Path::new(r"C:\work\rog-webapp")));
    }

    #[test]
    fn rejects_bad_session_ids() {
        assert!(tauri::async_runtime::block_on(chat_move("../../etc".to_string(), "x".to_string(), ".".to_string())).is_err());
        assert!(is_session_id("c1bb1d11-6858-4d7e-b2ce-92651a234e04"));
    }
}
