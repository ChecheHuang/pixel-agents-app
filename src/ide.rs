//! 小黑工作室當 Claude Code 的「IDE」：在「📁 檔案」的檢視裡選程式碼，下面那個 Claude 就知道選了哪幾行（跟 VS Code 一樣）。
//!
//! 每個 agent 一條自己的連線，選取只送給檢視下面那個 Claude：
//! 1. claude-shim（Mac 是 main.rs 的 CLAUDE_SHIM_SCRIPT，exec 之後 Claude 沿用 shim 的 pid）啟動 Claude 前，在 app 資料夾的 `ide/` 寫 `request-<shim pid>.json`（工作資料夾）
//! 2. 這裡監看到後開一個本機 WebSocket 連接埠、寫 `~/.claude/ide/<port>.lock`，再回 `reply-<shim pid>.json`（port）
//! 3. shim 帶 `CLAUDE_CODE_SSE_PORT=<port>` 啟動 Claude，Claude 一開就連過來（MCP over WebSocket）
//! 4. 頁面選取變了呼叫 `ide_selection`：對話 ID → `~/.claude/sessions` 裡的 Claude 程序 → 往上找到 shim → 那條連線，送 `selection_changed`
//!    （用對話 ID 找程序，/clear 換了對話也找得到）
//!
//! 協定照 VS Code 的 Claude Code 擴充套件（沒有公開文件，Claude 升版可能要跟著改）：
//! 連線時帶 `x-claude-code-ide-authorization` 標頭＝lock 檔的 authToken；之後是 JSON-RPC 的 MCP。
//! 只回「沒有 diff 分頁」「沒有診斷」，不提供開 diff 等工具，Claude 就照平常在終端機裡顯示。
//! 設定面板可以關掉（`ide-bridge` 檔寫 0）：shim 就不來要連接埠，Claude 照舊自己找 VS Code。

use std::{
    collections::HashMap,
    io::ErrorKind,
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        mpsc::{channel, Receiver, Sender},
        LazyLock, Mutex,
    },
    time::Duration,
};

use serde::Deserialize;
use serde_json::{json, Value};
use tungstenite::{
    handshake::server::{ErrorResponse, Request, Response},
    Message,
};

use crate::claude_sessions;

/// Claude 的 /ide 清單、狀態列顯示的名字
const IDE_NAME: &str = "小黑工作室";
const AUTH_HEADER: &str = "x-claude-code-ide-authorization";
const PROTOCOL_HEADER: &str = "sec-websocket-protocol";
/// 設定面板的開關存檔：內容 0＝關；沒有檔案＝開
const ENABLED_FILE: &str = "ide-bridge";
/// shim 與這裡交換請求的資料夾（app 資料夾底下）
const EXCHANGE_DIR: &str = "ide";
const REQUEST_PREFIX: &str = "request-";
const REPLY_PREFIX: &str = "reply-";
/// 連線的讀取逾時：沒有訊息時多久回頭看一次有沒有要推給 Claude 的選取
const READ_POLL: Duration = Duration::from_millis(200);
/// VS Code 擴充套件連上後等一下才送目前的選取；Claude 要先處理完 initialize
const FIRST_SELECTION_DELAY: Duration = Duration::from_millis(500);
const AUTH_TOKEN_BYTES: usize = 16;
/// Claude 斷線後等多久再檢查 shim 是不是也結束了
const SHIM_EXIT_GRACE: Duration = Duration::from_secs(2);

/// 一個 agent（一個 shim）的連線
struct Bridge {
    port: u16,
    /// Claude 的工作資料夾：還不知道對話 ID 時（新開的 agent 第一次對話前）用它找
    cwd: String,
    lock_path: PathBuf,
    /// 連上來的 Claude（通常只有一個；/ide 重連時可能短暫有兩個）
    clients: Vec<(u64, Sender<String>)>,
    /// 最近一次的選取訊息：Claude 重連時補送
    last_selection: Option<String>,
}

/// shim pid → 連線
static BRIDGES: LazyLock<Mutex<HashMap<u32, Bridge>>> = LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_CLIENT_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

// ---- 純計算 ----

/// 頁面送來的選取；行與字元從 0 起算（跟 VS Code 一樣）
#[derive(Debug, Clone, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct Selection {
    pub file_path: String,
    pub text: String,
    pub start_line: u32,
    pub start_character: u32,
    pub end_line: u32,
    pub end_character: u32,
}

/// file:///C:/work/a%20b/x.ts 這種網址；只處理路徑裡常見要編碼的字元
fn file_url(path: &str) -> String {
    let slashed = path.replace('\\', "/");
    let encoded: String = slashed
        .chars()
        .map(|c| match c {
            ' ' => "%20".to_string(),
            '#' => "%23".to_string(),
            '?' => "%3F".to_string(),
            '%' => "%25".to_string(),
            other => other.to_string(),
        })
        .collect();
    if encoded.starts_with('/') {
        format!("file://{encoded}")
    } else {
        format!("file:///{encoded}")
    }
}

/// 用戶端列的子協定（逗號分隔）選第一個回給它
fn chosen_protocol(requested: &str) -> Option<String> {
    requested.split(',').map(str::trim).find(|protocol| !protocol.is_empty()).map(str::to_string)
}

/// selection_changed 通知（格式照 VS Code 擴充套件）
fn selection_message(selection: &Selection) -> String {
    let is_empty = selection.start_line == selection.end_line && selection.start_character == selection.end_character;
    json!({
        "jsonrpc": "2.0",
        "method": "selection_changed",
        "params": {
            "text": selection.text,
            "filePath": selection.file_path,
            "fileUrl": file_url(&selection.file_path),
            "selection": {
                "start": { "line": selection.start_line, "character": selection.start_character },
                "end": { "line": selection.end_line, "character": selection.end_character },
                "isEmpty": is_empty,
            },
        },
    })
    .to_string()
}

/// Claude 改檔前後會呼叫的 IDE 工具：關 diff 分頁、讀診斷。我們沒有這些東西，回「沒有」它就照常在終端機裡顯示；
/// 其他工具（tools/list 也沒列）回錯誤
fn tool_result(name: &str) -> Value {
    let text = |text: &str| json!({ "content": [{ "type": "text", "text": text }] });
    match name {
        // 跟 VS Code 擴充套件的回覆格式一樣
        "closeAllDiffTabs" => text("CLOSED_0_DIFF_TABS"),
        "getDiagnostics" => text("[]"),
        _ => json!({ "content": [{ "type": "text", "text": "小黑工作室不提供這個 IDE 工具" }], "isError": true }),
    }
}

/// Claude 送來的 JSON-RPC 要回什麼；通知（沒有 id）不回
fn reply_to(request: &Value) -> Option<Value> {
    let id = request.get("id")?.clone();
    let method = request["method"].as_str().unwrap_or_default();
    let result = match method {
        "initialize" => json!({
            // 照 Claude 要的版本回；它沒給就用目前的版本
            "protocolVersion": request["params"]["protocolVersion"].as_str().unwrap_or("2025-06-18"),
            "capabilities": { "tools": { "listChanged": false } },
            "serverInfo": { "name": IDE_NAME, "version": env!("CARGO_PKG_VERSION") },
        }),
        "tools/list" => json!({ "tools": [] }),
        "resources/list" => json!({ "resources": [] }),
        "prompts/list" => json!({ "prompts": [] }),
        "ping" => json!({}),
        "tools/call" => tool_result(request["params"]["name"].as_str().unwrap_or_default()),
        _ => return Some(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("Method not found: {method}") } })),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

/// lock 檔內容；pid 是 shim（Claude 的上層程序，跟著 Claude 一起結束），Claude 用它判斷這個 IDE 還在不在
fn lock_json(LockInfo { shim_pid, cwd, auth_token }: LockInfo) -> Value {
    json!({
        "pid": shim_pid,
        "workspaceFolders": [cwd],
        "ideName": IDE_NAME,
        "transport": "ws",
        "runningInWindows": cfg!(windows),
        "authToken": auth_token,
    })
}

struct LockInfo<'a> {
    shim_pid: u32,
    cwd: &'a str,
    auth_token: &'a str,
}

/// request-1234.json → 1234
fn pid_of_request(file_name: &str) -> Option<u32> {
    file_name.strip_prefix(REQUEST_PREFIX)?.strip_suffix(".json")?.parse().ok()
}

/// 對話 ID 屬於哪個 shim：sessions 是 ~/.claude/sessions 的 (Claude pid, 內容)，parents 是 pid → 父 pid，
/// shims 是有連線的 shim pid。找到那個 Claude 程序，往上第一個是 shim 的就是它
fn shim_of_session(
    session: &str,
    sessions: &[(u32, Value)],
    parents: &HashMap<u32, u32>,
    shims: &[u32],
) -> Option<u32> {
    sessions
        .iter()
        .filter(|(_, info)| info["sessionId"].as_str() == Some(session))
        .find_map(|(pid, _)| claude_sessions::ancestors(*pid, parents).into_iter().find(|ancestor| shims.contains(ancestor)))
}

/// 同一個資料夾嗎：斜線方向、結尾斜線不算；Windows 不分大小寫
fn is_same_dir(a: &str, b: &str) -> bool {
    let normalize = |path: &str| {
        let slashed = path.replace('\\', "/").trim_end_matches('/').to_string();
        if cfg!(windows) {
            slashed.to_lowercase()
        } else {
            slashed
        }
    };
    normalize(a) == normalize(b)
}

/// 用工作資料夾找連線：只有一個 shim 在這個資料夾才算（兩個 agent 開在同一個資料夾就分不出來，不送）
fn shim_of_dir(dir: &str, bridges: &[(u32, String)]) -> Option<u32> {
    let mut matched = bridges.iter().filter(|(_, cwd)| is_same_dir(cwd, dir));
    let (pid, _) = matched.next()?;
    matched.next().is_none().then_some(*pid)
}

// ---- 設定 ----

fn exchange_dir() -> Option<PathBuf> {
    Some(crate::platform::app_dir()?.join(EXCHANGE_DIR))
}

pub fn is_enabled() -> bool {
    crate::platform::app_dir()
        .and_then(|dir| std::fs::read_to_string(dir.join(ENABLED_FILE)).ok())
        .is_none_or(|saved| saved.trim() != "0")
}

/// 設定面板「選取程式碼時讓 Claude 知道」
#[tauri::command]
pub fn ide_bridge_enabled() -> bool {
    is_enabled()
}

/// 存開關；只影響之後新開的 agent（shim 啟動時才讀）
#[tauri::command]
pub fn set_ide_bridge(enabled: bool) -> Result<(), String> {
    let dir = crate::platform::app_dir().ok_or("找不到小程式資料夾")?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join(ENABLED_FILE), if enabled { "1" } else { "0" }).map_err(|e| e.to_string())
}

/// Claude 讀 lock 檔的資料夾：跟 Claude 一樣先看 CLAUDE_CONFIG_DIR
fn lock_dir() -> Option<PathBuf> {
    let config = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from).or_else(|| {
        let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
        Some(PathBuf::from(home).join(".claude"))
    })?;
    Some(config.join("ide"))
}

fn random_token() -> Result<String, String> {
    let mut bytes = [0u8; AUTH_TOKEN_BYTES];
    getrandom::fill(&mut bytes).map_err(|e| e.to_string())?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// 先寫暫存檔再改名：shim 不會讀到寫一半的內容
fn write_atomically(path: &Path, content: &str) -> Result<(), String> {
    let temp = path.with_extension("tmp");
    std::fs::write(&temp, content).map_err(|e| e.to_string())?;
    std::fs::rename(&temp, path).map_err(|e| e.to_string())
}

// ---- 連線 ----

/// 開始監看 shim 的請求；啟動時順便清掉以前留下的 lock 檔
pub fn start() {
    std::thread::spawn(|| {
        remove_stale_locks();
        let Some(dir) = exchange_dir() else { return };
        if std::fs::create_dir_all(&dir).is_err() {
            return;
        }
        watch_requests(&dir);
    });
}

fn watch_requests(dir: &Path) {
    use notify::{recommended_watcher, RecursiveMode, Watcher};
    let (sender, receiver) = channel::<()>();
    let Ok(mut watcher) = recommended_watcher(move |event: notify::Result<notify::Event>| {
        if event.is_ok() {
            let _ = sender.send(());
        }
    }) else {
        return;
    };
    if watcher.watch(dir, RecursiveMode::NonRecursive).is_err() {
        return;
    }
    // 開程式前就在等的 shim（很少見）也處理一次
    handle_requests(dir);
    while receiver.recv().is_ok() {
        handle_requests(dir);
    }
}

#[derive(Deserialize)]
struct ShimRequest {
    cwd: String,
}

fn handle_requests(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let requests: Vec<(u32, PathBuf)> = entries
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            Some((pid_of_request(path.file_name()?.to_str()?)?, path))
        })
        .collect();
    if requests.is_empty() {
        return;
    }
    remove_dead_bridges();
    for (shim_pid, path) in requests {
        // 讀不到（shim 還在寫）就等下一次事件；讀到就刪，只處理一次
        let Some(request) = std::fs::read_to_string(&path).ok().and_then(|text| serde_json::from_str::<ShimRequest>(&text).ok()) else {
            continue;
        };
        let _ = std::fs::remove_file(&path);
        let reply = open_bridge(shim_pid, &request.cwd).map(|port| json!({ "port": port })).unwrap_or_else(|error| json!({ "error": error }));
        let _ = write_atomically(&dir.join(format!("{REPLY_PREFIX}{shim_pid}.json")), &reply.to_string());
    }
}

/// 開一個連接埠給這個 shim 的 Claude；同一個 shim 再來要就回原本那個
fn open_bridge(shim_pid: u32, cwd: &str) -> Result<u16, String> {
    if let Some(bridge) = BRIDGES.lock().map_err(|e| e.to_string())?.get(&shim_pid) {
        return Ok(bridge.port);
    }
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let auth_token = random_token()?;
    let lock_dir = lock_dir().ok_or("找不到 ~/.claude")?;
    std::fs::create_dir_all(&lock_dir).map_err(|e| e.to_string())?;
    let lock_path = lock_dir.join(format!("{port}.lock"));
    std::fs::write(&lock_path, lock_json(LockInfo { shim_pid, cwd, auth_token: &auth_token }).to_string()).map_err(|e| e.to_string())?;
    BRIDGES
        .lock()
        .map_err(|e| e.to_string())?
        .insert(shim_pid, Bridge { port, cwd: cwd.to_string(), lock_path, clients: Vec::new(), last_selection: None });
    std::thread::spawn(move || accept_loop(AcceptArgs { listener, shim_pid, auth_token }));
    Ok(port)
}

struct AcceptArgs {
    listener: TcpListener,
    shim_pid: u32,
    auth_token: String,
}

fn accept_loop(AcceptArgs { listener, shim_pid, auth_token }: AcceptArgs) {
    for stream in listener.incoming() {
        // 連線被收掉（shim 結束）後，remove_dead_bridges 會連一下把這裡叫醒，就此結束
        let is_open = BRIDGES.lock().is_ok_and(|bridges| bridges.contains_key(&shim_pid));
        if !is_open {
            return;
        }
        let Ok(stream) = stream else { continue };
        let token = auth_token.clone();
        std::thread::spawn(move || serve_client(ClientArgs { stream, shim_pid, auth_token: token }));
    }
}

struct ClientArgs {
    stream: TcpStream,
    shim_pid: u32,
    auth_token: String,
}

fn serve_client(ClientArgs { stream, shim_pid, auth_token }: ClientArgs) {
    let check = |request: &Request, mut response: Response| -> Result<Response, ErrorResponse> {
        let token = request.headers().get(AUTH_HEADER).and_then(|value| value.to_str().ok());
        if token == Some(auth_token.as_str()) {
            // Claude 要求子協定（mcp）：沒回這個標頭，它的 WebSocket 用戶端會直接斷線
            if let Some(protocol) = request.headers().get(PROTOCOL_HEADER).and_then(|value| chosen_protocol(value.to_str().ok()?)) {
                if let Ok(value) = protocol.parse() {
                    response.headers_mut().insert(PROTOCOL_HEADER, value);
                }
            }
            return Ok(response);
        }
        let mut refused = ErrorResponse::new(Some("Unauthorized".into()));
        *refused.status_mut() = tungstenite::http::StatusCode::UNAUTHORIZED;
        Err(refused)
    };
    let Ok(mut socket) = tungstenite::accept_hdr(stream, check) else { return };
    if socket.get_ref().set_read_timeout(Some(READ_POLL)).is_err() {
        return;
    }
    let (sender, outgoing) = channel::<String>();
    let client_id = NEXT_CLIENT_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let last_selection = match BRIDGES.lock() {
        Ok(mut bridges) => match bridges.get_mut(&shim_pid) {
            Some(bridge) => {
                bridge.clients.push((client_id, sender.clone()));
                bridge.last_selection.clone()
            }
            None => return,
        },
        Err(_) => return,
    };
    // 補送目前的選取：等 Claude 處理完 initialize
    if let Some(message) = last_selection {
        std::thread::spawn(move || {
            std::thread::sleep(FIRST_SELECTION_DELAY);
            let _ = sender.send(message);
        });
    }
    talk(&mut socket, &outgoing);
    if let Ok(mut bridges) = BRIDGES.lock() {
        if let Some(bridge) = bridges.get_mut(&shim_pid) {
            bridge.clients.retain(|(id, _)| *id != client_id);
        }
    }
    // Claude 斷線多半是 agent 關了：等 shim 跟著結束，再把它的 lock 檔收掉
    std::thread::sleep(SHIM_EXIT_GRACE);
    remove_dead_bridges();
}

/// 一條連線的來回：有要推的選取就送，Claude 的請求就回；斷線或出錯就結束
fn talk(socket: &mut tungstenite::WebSocket<TcpStream>, outgoing: &Receiver<String>) {
    loop {
        while let Ok(message) = outgoing.try_recv() {
            if socket.send(Message::text(message)).is_err() {
                return;
            }
        }
        match socket.read() {
            Ok(Message::Text(text)) => {
                let reply = serde_json::from_str::<Value>(text.as_str()).ok().and_then(|request| reply_to(&request));
                if let Some(reply) = reply {
                    if socket.send(Message::text(reply.to_string())).is_err() {
                        return;
                    }
                }
            }
            Ok(Message::Close(_)) => return,
            Ok(_) => {}
            Err(tungstenite::Error::Io(error)) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => return,
        }
    }
}

/// shim 已經結束的連線：刪 lock 檔、叫醒等連線的執行緒讓它結束
fn remove_dead_bridges() {
    let running = claude_sessions::running_pids();
    let dead: Vec<(u32, Bridge)> = match BRIDGES.lock() {
        Ok(mut bridges) => {
            let pids: Vec<u32> = bridges.keys().copied().filter(|pid| !running.contains(pid)).collect();
            pids.into_iter().filter_map(|pid| Some((pid, bridges.remove(&pid)?))).collect()
        }
        Err(_) => return,
    };
    for (_, bridge) in dead {
        let _ = std::fs::remove_file(&bridge.lock_path);
        let _ = TcpStream::connect(("127.0.0.1", bridge.port));
    }
}

/// 以前（當機、被強制結束）留下、shim 已經不在的 lock 檔
fn remove_stale_locks() {
    let Some(entries) = lock_dir().and_then(|dir| std::fs::read_dir(dir).ok()) else { return };
    let running = claude_sessions::running_pids();
    entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "lock"))
        .filter(|path| {
            let Some(info) = std::fs::read_to_string(path).ok().and_then(|text| serde_json::from_str::<Value>(&text).ok()) else {
                return false;
            };
            let pid = info["pid"].as_u64().unwrap_or(0) as u32;
            info["ideName"].as_str() == Some(IDE_NAME) && !running.contains(&pid)
        })
        .for_each(|path| {
            let _ = std::fs::remove_file(path);
        });
}

/// 程式結束：自己寫的 lock 檔都刪掉（連線跟著程式消失）
pub fn shutdown() {
    if let Ok(bridges) = BRIDGES.lock() {
        bridges.values().for_each(|bridge| {
            let _ = std::fs::remove_file(&bridge.lock_path);
        });
    }
}

/// 這個 agent 對到哪條連線。session 是對話 ID（新開的 agent 第一次對話前還沒有），dir 是它的工作資料夾
fn find_bridge(session: Option<String>, dir: &str) -> Result<Lookup, String> {
    let bridges: Vec<(u32, String)> = BRIDGES.lock().map_err(|e| e.to_string())?.iter().map(|(pid, bridge)| (*pid, bridge.cwd.clone())).collect();
    let shims: Vec<u32> = bridges.iter().map(|(pid, _)| *pid).collect();
    let by_session = match session.filter(|_| !bridges.is_empty()) {
        None => BySession::Unknown,
        Some(session) => {
            let sessions = claude_sessions::session_files();
            match shim_of_session(&session, &sessions, &claude_sessions::parent_pids(), &shims) {
                Some(pid) => BySession::Shim(pid),
                // 找得到這個 Claude、它上面卻沒有連線：開功能前就開著的舊 agent。不能退回用資料夾找，會送給同資料夾的別人
                None if sessions.iter().any(|(_, info)| info["sessionId"].as_str() == Some(session.as_str())) => BySession::NoBridge,
                None => BySession::Unknown,
            }
        }
    };
    Ok(lookup_of(by_session, dir, &bridges))
}

/// 用對話 ID 找的結果
#[derive(Debug, PartialEq)]
enum BySession {
    Shim(u32),
    /// 這個 Claude 在跑，但不是從有連線的 shim 開的
    NoBridge,
    /// 沒有對話 ID，或 session 檔還沒寫：改用資料夾找
    Unknown,
}

#[derive(Debug, PartialEq)]
enum Lookup {
    Found(u32),
    /// 同一個資料夾有好幾條連線，又還沒有對話 ID 可以分
    Ambiguous,
    Missing,
}

/// 用對話 ID 找到的優先；沒有就用資料夾找（只有一條才算）（純計算）
fn lookup_of(by_session: BySession, dir: &str, bridges: &[(u32, String)]) -> Lookup {
    match by_session {
        BySession::Shim(pid) => return Lookup::Found(pid),
        BySession::NoBridge => return Lookup::Missing,
        BySession::Unknown => {}
    }
    let in_dir = bridges.iter().filter(|(_, cwd)| is_same_dir(cwd, dir)).count();
    match in_dir {
        0 => Lookup::Missing,
        1 => shim_of_dir(dir, bridges).map_or(Lookup::Missing, Lookup::Found),
        _ => Lookup::Ambiguous,
    }
}

/// 頁面的選取變了：送給這個 agent 的 Claude。找不到連線（關掉了這個功能、外部 agent、Claude 還沒連上）就什麼都不做
#[tauri::command]
pub async fn ide_selection(session: Option<String>, dir: String, selection: Selection) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let Lookup::Found(shim_pid) = find_bridge(session, &dir)? else {
            return Ok(());
        };
        let message = selection_message(&selection);
        let mut bridges = BRIDGES.lock().map_err(|e| e.to_string())?;
        if let Some(bridge) = bridges.get_mut(&shim_pid) {
            bridge.clients.iter().for_each(|(_, client)| {
                let _ = client.send(message.clone());
            });
            bridge.last_selection = Some(message);
        }
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 檢視上方的提示用：off（設定關掉）、connected（Claude 連著）、ambiguous（同資料夾好幾個 agent，還沒對話分不出來）、
/// missing（這個 agent 沒有連線：開功能之前就開著的舊 agent，或 Claude 還沒連上）
#[tauri::command]
pub async fn ide_status(session: Option<String>, dir: String) -> Result<&'static str, String> {
    tauri::async_runtime::spawn_blocking(move || {
        if !is_enabled() {
            return Ok("off");
        }
        Ok(match find_bridge(session, &dir)? {
            Lookup::Found(shim_pid) => {
                let is_connected = BRIDGES.lock().map_err(|e| e.to_string())?.get(&shim_pid).is_some_and(|bridge| !bridge.clients.is_empty());
                if is_connected {
                    "connected"
                } else {
                    "missing"
                }
            }
            Lookup::Ambiguous => "ambiguous",
            Lookup::Missing => "missing",
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn selection(start: (u32, u32), end: (u32, u32)) -> Selection {
        Selection {
            file_path: r"C:\work\my app\a.ts".into(),
            text: "abc".into(),
            start_line: start.0,
            start_character: start.1,
            end_line: end.0,
            end_character: end.1,
        }
    }

    #[test]
    fn selection_message_matches_vscode_format() {
        let message: Value = serde_json::from_str(&selection_message(&selection((2, 0), (4, 3)))).unwrap();
        assert_eq!(message["method"], "selection_changed");
        assert_eq!(message["params"]["filePath"], r"C:\work\my app\a.ts");
        assert_eq!(message["params"]["fileUrl"], "file:///C:/work/my%20app/a.ts");
        assert_eq!(message["params"]["selection"]["start"]["line"], 2);
        assert_eq!(message["params"]["selection"]["end"]["character"], 3);
        assert_eq!(message["params"]["selection"]["isEmpty"], false);
        let cursor: Value = serde_json::from_str(&selection_message(&selection((1, 1), (1, 1)))).unwrap();
        assert_eq!(cursor["params"]["selection"]["isEmpty"], true);
    }

    #[test]
    fn mac_paths_get_two_slashes() {
        assert_eq!(file_url("/Users/a/x#1.ts"), "file:///Users/a/x%231.ts");
    }

    #[test]
    fn replies_to_requests_but_not_notifications() {
        let init = reply_to(&json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": { "protocolVersion": "2025-03-26" } })).unwrap();
        assert_eq!(init["result"]["protocolVersion"], "2025-03-26");
        assert_eq!(init["result"]["serverInfo"]["name"], IDE_NAME);
        assert_eq!(reply_to(&json!({ "jsonrpc": "2.0", "id": 2, "method": "tools/list" })).unwrap()["result"]["tools"], json!([]));
        assert_eq!(reply_to(&json!({ "jsonrpc": "2.0", "id": 3, "method": "nope" })).unwrap()["error"]["code"], -32601);
        assert!(reply_to(&json!({ "jsonrpc": "2.0", "method": "notifications/initialized" })).is_none());
        let call = |name: &str| reply_to(&json!({ "jsonrpc": "2.0", "id": 4, "method": "tools/call", "params": { "name": name } })).unwrap();
        assert_eq!(call("closeAllDiffTabs")["result"]["content"][0]["text"], "CLOSED_0_DIFF_TABS");
        assert_eq!(call("getDiagnostics")["result"]["content"][0]["text"], "[]");
        assert_eq!(call("openDiff")["result"]["isError"], true);
    }

    #[test]
    fn finds_the_shim_above_the_session_process() {
        // Claude 50（對話 s1）← cmd 40 ← shim 30；Claude 51（對話 s2）沒有 shim
        let sessions = vec![(50, json!({ "sessionId": "s1" })), (51, json!({ "sessionId": "s2" }))];
        let parents = HashMap::from([(50, 40), (40, 30), (30, 1), (51, 1)]);
        assert_eq!(shim_of_session("s1", &sessions, &parents, &[30, 99]), Some(30));
        assert_eq!(shim_of_session("s2", &sessions, &parents, &[30]), None);
        assert_eq!(shim_of_session("nope", &sessions, &parents, &[30]), None);
    }

    #[test]
    fn echoes_the_first_requested_subprotocol() {
        assert_eq!(chosen_protocol("mcp"), Some("mcp".to_string()));
        assert_eq!(chosen_protocol(" mcp, other"), Some("mcp".to_string()));
        assert_eq!(chosen_protocol(""), None);
    }

    #[test]
    fn finds_the_only_shim_in_a_folder() {
        let bridges = vec![(1, r"C:\work\app".to_string()), (2, r"C:\work\web".to_string()), (3, r"C:\work\web".to_string())];
        assert_eq!(shim_of_dir("C:/work/app/", &bridges), Some(1));
        // 兩個 agent 開在同一個資料夾：分不出來就不送
        assert_eq!(shim_of_dir(r"C:\work\web", &bridges), None);
        assert_eq!(shim_of_dir(r"C:\other", &bridges), None);
    }

    #[test]
    fn lookup_prefers_the_session_then_a_unique_folder() {
        let bridges = vec![(1, "C:/a".to_string()), (2, "C:/b".to_string()), (3, "C:/b".to_string())];
        assert_eq!(lookup_of(BySession::Shim(3), "C:/b", &bridges), Lookup::Found(3));
        assert_eq!(lookup_of(BySession::Unknown, "C:/a", &bridges), Lookup::Found(1));
        assert_eq!(lookup_of(BySession::Unknown, "C:/b", &bridges), Lookup::Ambiguous);
        assert_eq!(lookup_of(BySession::Unknown, "C:/c", &bridges), Lookup::Missing);
        // 舊 agent：資料夾裡只有別人的連線，也不能送給別人
        assert_eq!(lookup_of(BySession::NoBridge, "C:/a", &bridges), Lookup::Missing);
    }

    #[test]
    fn request_file_names() {
        assert_eq!(pid_of_request("request-1234.json"), Some(1234));
        assert_eq!(pid_of_request("reply-1234.json"), None);
        assert_eq!(pid_of_request("request-abc.json"), None);
    }

    #[test]
    fn lock_file_names_us() {
        let lock = lock_json(LockInfo { shim_pid: 7, cwd: r"C:\w", auth_token: "t" });
        assert_eq!(lock["ideName"], IDE_NAME);
        assert_eq!(lock["workspaceFolders"], json!([r"C:\w"]));
        assert_eq!(lock["transport"], "ws");
        assert_eq!(lock["pid"], 7);
    }
}
