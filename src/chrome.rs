//! 「我的 Chrome」：工坊自己接上使用者開著的 Chrome（登入狀態、擴充功能都在），提供 chrome_* 工具。
//! 以前靠外掛的 chrome-devtools（npx 下載、要裝 Node）加一份長長的 connect-browser 技能，連線狀態工坊看不到，接不上時使用者不知道為什麼。
//! 現在由工坊持有唯一一條連線（Chrome 144 以上在 chrome://inspect/#remote-debugging 開啟遠端除錯後，會把埠與路徑寫在使用者資料夾的
//! DevToolsActivePort；第一次連線 Chrome 會跳出「允許」提示，多個 Claude session 共用這一條，所以只會問一次），
//! MCP 的 chrome_* 工具經控制埠（browser.rs 的 dispatch）轉進來，畫面上的按鈕也靠 chrome_status 顯示是否連得上。
//!
//! 只在自己開的分頁（開在原本的 Chrome 視窗、背景分頁、不搶焦點）操作，不碰使用者原本開著的分頁。
//! 讀頁面、找元素、輸入的網頁腳本跟內建瀏覽器共用（browser.rs 的 REF_PRELUDE 等），元素編號的用法完全一樣。

use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use tungstenite::{HandshakeError, Message};

use crate::browser;

const FILE_NAME: &str = "DevToolsActivePort";
// 等使用者在 Chrome 按「允許」（第一次連線才會問）
const ALLOW_TIMEOUT: Duration = Duration::from_secs(60);
const PORT_PROBE_TIMEOUT: Duration = Duration::from_millis(400);
const CALL_TIMEOUT: Duration = Duration::from_secs(30);
const LOAD_TIMEOUT: Duration = Duration::from_secs(30);
const READ_POLL: Duration = Duration::from_millis(50);
const SETTLE_WAIT: Duration = Duration::from_millis(300);
const CLICK_SETTLE: Duration = Duration::from_millis(120);
const MAX_TEXT_CHARS: usize = 20_000;
const SETUP_URL: &str = "chrome://inspect/#remote-debugging";
const ALLOW_HINT: &str = "等了 60 秒，使用者沒有在 Chrome 按「允許」。Chrome 的視窗裡會跳出「要不要允許遠端除錯連線」的提示（可能在別的 Chrome 視窗或被蓋住了），請使用者按允許後，再叫我重試一次";
pub const NOT_ENABLED: &str = "Chrome 還沒開啟遠端除錯：在 Chrome 網址列打 chrome://inspect/#remote-debugging，開啟「Allow remote debugging」（Chrome 要 144 以上），再回來試一次。也可以按工坊工具列的 Chrome 按鈕，會幫你開那個頁面";

// ---- 純計算 ----

/// DevToolsActivePort 的內容：第一行是埠，第二行是 WebSocket 的路徑（/devtools/browser/…）
fn parse_active_port(text: &str) -> Option<(u16, String)> {
    let mut lines = text.lines();
    let port = lines.next()?.trim().parse::<u16>().ok()?;
    let path = lines.next()?.trim();
    path.starts_with('/').then(|| (port, path.to_string()))
}

fn ws_url(port: u16, path: &str) -> String {
    format!("ws://127.0.0.1:{port}{path}")
}

/// 要操作哪個分頁：有指定就用指定的（要存在），沒指定用目前的
fn resolve_tab(ids: &[u64], requested: Option<u64>, active: Option<u64>) -> Result<u64, String> {
    match requested.or(active) {
        Some(id) if ids.contains(&id) => Ok(id),
        Some(id) => Err(format!("沒有 Chrome 分頁 {id}（用 chrome_list 看有哪些；可能被使用者關掉了）")),
        None => Err("還沒有開任何 Chrome 分頁，先用 chrome_open 開網址".to_string()),
    }
}

/// 例外的第一行、去掉 "Error: " 前綴，才是我們腳本丟的那句中文訊息
fn exception_message(details: &Value) -> String {
    let text = details["exception"]["description"].as_str().or_else(|| details["text"].as_str()).unwrap_or("網頁腳本出錯");
    let first = text.lines().next().unwrap_or(text);
    first.strip_prefix("Error: ").unwrap_or(first).to_string()
}

fn user_data_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    return Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Google").join("Chrome").join("User Data"));
    #[cfg(target_os = "macos")]
    return Some(PathBuf::from(std::env::var_os("HOME")?).join("Library").join("Application Support").join("Google").join("Chrome"));
    #[cfg(not(any(windows, target_os = "macos")))]
    return Some(PathBuf::from(std::env::var_os("HOME")?).join(".config").join("google-chrome"));
}

fn read_active_port() -> Option<(u16, String)> {
    parse_active_port(&std::fs::read_to_string(user_data_dir()?.join(FILE_NAME)).ok()?)
}

fn is_port_open(port: u16) -> bool {
    ("127.0.0.1", port).to_socket_addrs().ok().and_then(|mut addrs| addrs.next()).is_some_and(|addr| TcpStream::connect_timeout(&addr, PORT_PROBE_TIMEOUT).is_ok())
}

// ---- 連線 ----

struct Link {
    outgoing: mpsc::Sender<String>,
    pending: Arc<Mutex<HashMap<u64, mpsc::Sender<Value>>>>,
    next_id: AtomicU64,
    is_closed: Arc<AtomicBool>,
}

impl Link {
    fn call(&self, method: &str, params: Value, session: Option<&str>) -> Result<Value, String> {
        if self.is_closed.load(Ordering::SeqCst) {
            return Err("跟 Chrome 的連線已經斷了，再試一次會重新連".to_string());
        }
        let id = self.next_id.fetch_add(1, Ordering::SeqCst);
        let (sender, receiver) = mpsc::channel();
        self.pending.lock().map_err(|e| e.to_string())?.insert(id, sender);
        let mut request = json!({ "id": id, "method": method, "params": params });
        if let Some(session) = session {
            request["sessionId"] = json!(session);
        }
        self.outgoing.send(request.to_string()).map_err(|_| "跟 Chrome 的連線已經斷了".to_string())?;
        let reply = receiver.recv_timeout(CALL_TIMEOUT);
        if let Ok(mut pending) = self.pending.lock() {
            pending.remove(&id);
        }
        let reply = reply.map_err(|_| format!("Chrome 沒有回應（{method}）"))?;
        match reply.get("error") {
            Some(error) => Err(error["message"].as_str().unwrap_or("Chrome 回報錯誤").to_string()),
            None => Ok(reply["result"].clone()),
        }
    }
}

static LINK: Mutex<Option<Arc<Link>>> = Mutex::new(None);

#[derive(Clone)]
struct Tab {
    id: u64,
    target_id: String,
    session_id: String,
}

#[derive(Default)]
struct Tabs {
    next: u64,
    list: Vec<Tab>,
    active: Option<u64>,
}

static TABS: Mutex<Tabs> = Mutex::new(Tabs { next: 0, list: Vec::new(), active: None });

fn current_link() -> Option<Arc<Link>> {
    LINK.lock().ok()?.as_ref().filter(|link| !link.is_closed.load(Ordering::SeqCst)).cloned()
}

/// 一條 WebSocket 的來回：有要送的就送，收到的回應依編號交給等的人。斷線時把等待中的全部放掉，讓它們馬上收到錯誤
fn talk(mut socket: tungstenite::WebSocket<TcpStream>, outgoing: mpsc::Receiver<String>, pending: Arc<Mutex<HashMap<u64, mpsc::Sender<Value>>>>, is_closed: Arc<AtomicBool>) {
    'session: loop {
        while let Ok(message) = outgoing.try_recv() {
            if socket.send(Message::text(message)).is_err() {
                break 'session;
            }
        }
        match socket.read() {
            Ok(Message::Text(text)) => {
                if let Ok(reply) = serde_json::from_str::<Value>(text.as_str()) {
                    if let Some(id) = reply.get("id").and_then(Value::as_u64) {
                        let sender = pending.lock().ok().and_then(|mut pending| pending.remove(&id));
                        if let Some(sender) = sender {
                            let _ = sender.send(reply);
                        }
                    }
                }
            }
            Ok(Message::Close(_)) => break,
            Ok(_) => {}
            Err(tungstenite::Error::Io(error)) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Err(_) => break,
        }
    }
    is_closed.store(true, Ordering::SeqCst);
    if let Ok(mut pending) = pending.lock() {
        pending.clear();
    }
    if let Ok(mut tabs) = TABS.lock() {
        *tabs = Tabs::default();
    }
}

fn connect() -> Result<Arc<Link>, String> {
    let mut guard = LINK.lock().map_err(|e| e.to_string())?;
    if let Some(link) = guard.as_ref().filter(|link| !link.is_closed.load(Ordering::SeqCst)) {
        return Ok(link.clone());
    }
    let (port, path) = read_active_port().ok_or(NOT_ENABLED)?;
    let address = ("127.0.0.1", port).to_socket_addrs().ok().and_then(|mut addrs| addrs.next()).ok_or("找不到本機位址")?;
    let stream = TcpStream::connect_timeout(&address, Duration::from_secs(3)).map_err(|_| format!("連不上 Chrome 的除錯埠 {port}（Chrome 沒開著，或遠端除錯被關掉了）。{NOT_ENABLED}"))?;
    // 第一次連線 Chrome 會跳出「允許」提示，握手要等使用者按下去
    stream.set_read_timeout(Some(ALLOW_TIMEOUT)).map_err(|e| e.to_string())?;
    stream.set_write_timeout(Some(ALLOW_TIMEOUT)).map_err(|e| e.to_string())?;
    let (mut socket, _) = tungstenite::client(ws_url(port, &path), stream).map_err(|error| match error {
        HandshakeError::Interrupted(_) => ALLOW_HINT.to_string(),
        HandshakeError::Failure(tungstenite::Error::Io(io)) if matches!(io.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => ALLOW_HINT.to_string(),
        HandshakeError::Failure(error) => format!("Chrome 拒絕了連線（{error}）。如果使用者在提示按了「不允許」，請他重開 Chrome 或到 chrome://inspect/#remote-debugging 重新開關；也確認那個開關是開的"),
    })?;
    socket.get_mut().set_read_timeout(Some(READ_POLL)).map_err(|e| e.to_string())?;
    let (outgoing, receiver) = mpsc::channel();
    let pending = Arc::new(Mutex::new(HashMap::new()));
    let is_closed = Arc::new(AtomicBool::new(false));
    let link = Arc::new(Link { outgoing, pending: pending.clone(), next_id: AtomicU64::new(1), is_closed: is_closed.clone() });
    std::thread::spawn(move || talk(socket, receiver, pending, is_closed));
    *guard = Some(link.clone());
    Ok(link)
}

// ---- 狀態與設定（畫面上的按鈕用）----

fn chrome_executable() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
            .iter()
            .filter_map(std::env::var_os)
            .map(|root| PathBuf::from(root).join("Google").join("Chrome").join("Application").join("chrome.exe"))
            .find(|path| path.exists())
    }
    #[cfg(target_os = "macos")]
    {
        Some(PathBuf::from("/Applications/Google Chrome.app")).filter(|path| path.exists())
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        None
    }
}

/// off＝Chrome 沒開或沒開遠端除錯；ready＝可以連（第一次連會要在 Chrome 按允許）；connected＝已經連上了
fn state_name() -> &'static str {
    if current_link().is_some() {
        return "connected";
    }
    match read_active_port() {
        Some((port, _)) if is_port_open(port) => "ready",
        _ => "off",
    }
}

#[tauri::command]
pub async fn chrome_status() -> Value {
    tauri::async_runtime::spawn_blocking(|| json!({ "state": state_name(), "isInstalled": chrome_executable().is_some() }))
        .await
        .unwrap_or_else(|_| json!({ "state": "off", "isInstalled": false }))
}

/// 在使用者的 Chrome 打開遠端除錯的設定頁（沒有開著的 Chrome 就會順便開起來）
#[tauri::command]
pub async fn chrome_open_setup() -> Result<(), String> {
    let chrome = chrome_executable().ok_or("找不到 Google Chrome，請先安裝（要 144 以上）")?;
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = std::process::Command::new("open");
        command.arg("-a").arg(chrome).arg(SETUP_URL);
        command
    };
    #[cfg(not(target_os = "macos"))]
    let mut command = {
        let mut command = std::process::Command::new(chrome);
        command.arg(SETUP_URL);
        command
    };
    command.spawn().map(|_| ()).map_err(|e| format!("開不了 Chrome：{e}"))
}

// ---- 分頁與網頁腳本 ----

fn pick_tab(args: &Value) -> Result<Tab, String> {
    let tabs = TABS.lock().map_err(|e| e.to_string())?;
    let ids: Vec<u64> = tabs.list.iter().map(|tab| tab.id).collect();
    let id = resolve_tab(&ids, args.get("tab").and_then(Value::as_u64), tabs.active)?;
    tabs.list.iter().find(|tab| tab.id == id).cloned().ok_or_else(|| "找不到分頁".to_string())
}

/// 在分頁的網頁裡跑一段 async 函式本體，回它 return 的值
fn eval_body(link: &Link, tab: &Tab, body: &str) -> Result<Value, String> {
    let result = link.call(
        "Runtime.evaluate",
        json!({ "expression": format!("(async () => {{ {body} }})()"), "awaitPromise": true, "returnByValue": true, "userGesture": true }),
        Some(&tab.session_id),
    )?;
    if let Some(details) = result.get("exceptionDetails") {
        return Err(exception_message(details));
    }
    Ok(result["result"]["value"].clone())
}

fn run_with_refs(link: &Link, tab: &Tab, body: &str) -> Result<Value, String> {
    eval_body(link, tab, &browser::script_with_refs(body))
}

/// 等頁面載完；換頁剛開始時舊文件可能還說自己是 complete，所以先等一下
fn wait_for_load(link: &Link, tab: &Tab) {
    std::thread::sleep(Duration::from_millis(200));
    let deadline = Instant::now() + LOAD_TIMEOUT;
    while Instant::now() < deadline {
        if eval_body(link, tab, "return document.readyState;").ok().and_then(|state| state.as_str().map(|state| state == "complete")).unwrap_or(false) {
            return;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

fn forget_tab_on_error(tab: &Tab, error: String) -> String {
    let is_gone = error.contains("No target") || error.contains("Session with given id not found") || error.contains("Target closed");
    if !is_gone {
        return error;
    }
    if let Ok(mut tabs) = TABS.lock() {
        tabs.list.retain(|other| other.id != tab.id);
        if tabs.active == Some(tab.id) {
            tabs.active = tabs.list.last().map(|other| other.id);
        }
    }
    format!("Chrome 分頁 {} 已經被關掉了（用 chrome_list 看還有哪些，或 chrome_open 重開）", tab.id)
}

/// 開一個新分頁（開在使用者原本的 Chrome 視窗、background 不切過去、不搶目前的畫面），回分頁
/// 不另開視窗：每個任務都開新視窗會越積越多；代價是背景分頁可能被 Chrome 降速，所以下面開焦點模擬
fn create_tab(link: &Link) -> Result<Tab, String> {
    let created = link.call("Target.createTarget", json!({ "url": "about:blank", "background": true }), None)?;
    let target_id = created["targetId"].as_str().ok_or("Chrome 沒回傳新分頁的編號")?.to_string();
    adopt_tab(link, target_id, true)
}

/// 接手一個已存在的分頁（自己開的，或點連結時由頁面另開的），編進分頁清單；is_active 決定要不要把它變成目前的分頁
fn adopt_tab(link: &Link, target_id: String, is_active: bool) -> Result<Tab, String> {
    let attached = link.call("Target.attachToTarget", json!({ "targetId": target_id, "flatten": true }), None)?;
    let session_id = attached["sessionId"].as_str().ok_or("Chrome 沒回傳分頁的連線編號")?.to_string();
    // 背景分頁也讓頁面以為自己有焦點，不然計時器、動畫會被降速
    let _ = link.call("Emulation.setFocusEmulationEnabled", json!({ "enabled": true }), Some(&session_id));
    let mut tabs = TABS.lock().map_err(|e| e.to_string())?;
    tabs.next += 1;
    let tab = Tab { id: tabs.next, target_id, session_id };
    tabs.list.push(tab.clone());
    if is_active {
        tabs.active = Some(tab.id);
    }
    Ok(tab)
}

fn page_target_ids(link: &Link) -> Result<Vec<Value>, String> {
    let targets = link.call("Target.getTargets", json!({}), None)?;
    Ok(targets["targetInfos"].as_array().cloned().unwrap_or_default())
}

/// 點擊前後比對分頁清單：找出由 opener 另開、而且點之前不存在的新分頁（target=_blank、window.open）
fn newly_opened_targets(before: &[String], after: &[Value], opener: &str) -> Vec<String> {
    after
        .iter()
        .filter(|info| info["type"] == "page" && info["openerId"] == opener)
        .filter_map(|info| info["targetId"].as_str())
        .filter(|id| !before.iter().any(|known| known == id))
        .map(str::to_string)
        .collect()
}

/// 把點擊另開的新分頁納入自己的分頁，回報編號與網址；不切換目前的分頁，要用的人自己帶 tab 編號
fn adopt_opened_tabs(link: &Link, before: &[String], opener: &Tab) -> String {
    let after = page_target_ids(link).unwrap_or_default();
    let adopted: Vec<String> = newly_opened_targets(before, &after, &opener.target_id)
        .into_iter()
        .filter_map(|target_id| {
            let tab = adopt_tab(link, target_id, false).ok()?;
            wait_for_load(link, &tab);
            let summary = tab_summary(link, &tab).map(|text| text.replace('\n', "　")).unwrap_or_default();
            Some(format!("分頁 [{}] {summary}", tab.id))
        })
        .collect();
    if adopted.is_empty() {
        return String::new();
    }
    format!("\n這次點擊另開了新分頁，已納入我開的分頁（目前的分頁沒變，要讀或操作請帶 tab 編號，用完用 chrome_close_tab 關掉）：\n{}", adopted.join("\n"))
}

fn tab_summary(link: &Link, tab: &Tab) -> Result<String, String> {
    let page = eval_body(link, tab, "return { title: document.title, url: location.href };")?;
    Ok(format!("標題：{}\n網址：{}", page["title"].as_str().unwrap_or(""), page["url"].as_str().unwrap_or("")))
}

// ---- 工具 ----

fn list() -> Result<String, String> {
    let state = state_name();
    let header = match state {
        "connected" => "已連上你的 Chrome。".to_string(),
        "ready" => "Chrome 可以連線（第一次連時 Chrome 會跳出「允許」提示，請使用者按允許）。".to_string(),
        _ => format!("連不上 Chrome。{NOT_ENABLED}"),
    };
    let Some(link) = current_link() else { return Ok(header) };
    let tabs = TABS.lock().map_err(|e| e.to_string())?.clone_list();
    if tabs.is_empty() {
        return Ok(format!("{header}\n還沒有開任何分頁，用 chrome_open 開網址。"));
    }
    let lines: Vec<String> = tabs
        .iter()
        .map(|(tab, is_active)| {
            let summary = tab_summary(&link, tab).map(|text| text.replace('\n', "　")).unwrap_or_else(|_| "（讀不到，可能被關掉了）".to_string());
            format!("{}[{}] {summary}", if *is_active { "* " } else { "  " }, tab.id)
        })
        .collect();
    Ok(format!("{header}\n我開的分頁（* 是目前的）：\n{}\n（只會操作自己開的分頁，不碰你原本開著的分頁）", lines.join("\n")))
}

impl Tabs {
    fn clone_list(&self) -> Vec<(Tab, bool)> {
        self.list.iter().map(|tab| (tab.clone(), self.active == Some(tab.id))).collect()
    }
}

fn open(args: &Value) -> Result<String, String> {
    let url = args.get("url").and_then(Value::as_str).filter(|url| !url.trim().is_empty()).ok_or("缺少 url（網址或搜尋字）")?;
    let link = connect()?;
    let wants_new = args.get("new").and_then(Value::as_bool).unwrap_or(false);
    let existing = pick_tab(args).ok();
    let tab = match (existing, wants_new, args.get("tab").is_some()) {
        (Some(tab), false, _) => tab,
        (None, false, true) => return Err(pick_tab(args).err().unwrap_or_default()),
        _ => create_tab(&link)?,
    };
    if let Ok(mut tabs) = TABS.lock() {
        tabs.active = Some(tab.id);
    }
    let navigated = link.call("Page.navigate", json!({ "url": browser::to_url(url) }), Some(&tab.session_id)).map_err(|e| forget_tab_on_error(&tab, e))?;
    if let Some(error) = navigated["errorText"].as_str() {
        return Err(format!("打不開 {url}：{error}"));
    }
    wait_for_load(&link, &tab);
    Ok(format!("已在你的 Chrome 開啟分頁 {}（開在你原本的視窗、背景分頁，不會切走你正在看的畫面）。\n{}\n用 chrome_read 讀內容。", tab.id, tab_summary(&link, &tab)?))
}

fn read(args: &Value) -> Result<String, String> {
    let link = connect()?;
    let tab = pick_tab(args)?;
    let mode = args.get("mode").and_then(Value::as_str).unwrap_or("full");
    if !matches!(mode, "full" | "elements" | "content") {
        return Err(format!("不認得的 mode：{mode}（full｜elements｜content）"));
    }
    let max_chars = args.get("max_chars").and_then(Value::as_u64).map_or(MAX_TEXT_CHARS, |n| (n as usize).clamp(200, MAX_TEXT_CHARS));
    let options = json!({ "mode": mode, "selector": args.get("selector").and_then(Value::as_str), "maxChars": max_chars });
    let page = run_with_refs(&link, &tab, &browser::READ_BODY.replace("__OPTIONS__", &options.to_string())).map_err(|e| forget_tab_on_error(&tab, e))?;
    let elements = page["elements"].as_array().map(|list| list.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n")).unwrap_or_default();
    let text = page["text"].as_str().unwrap_or("");
    Ok(format!(
        "Chrome 分頁 {}\n標題：{}\n網址：{}{}{}",
        tab.id,
        page["title"].as_str().unwrap_or(""),
        page["url"].as_str().unwrap_or(""),
        if text.is_empty() { String::new() } else { format!("\n\n== 頁面文字 ==\n{text}") },
        if elements.is_empty() { String::new() } else { format!("\n\n== 可操作的元素（用編號點擊或輸入；編號在同一頁內不會變）==\n{elements}") },
    ))
}

/// 動作做完回「變化」：新網址、標題，加上元素的新增與消失（不是整頁）
fn after_action(link: &Link, tab: &Tab, did: &str) -> Result<String, String> {
    std::thread::sleep(SETTLE_WAIT);
    let page = run_with_refs(link, tab, browser::DIFF_BODY)?;
    let is_fresh = page["isFresh"].as_bool().unwrap_or(false);
    let added: Vec<&str> = page["added"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let summary = if is_fresh {
        format!("（換了頁，或還沒讀過這頁）元素共 {} 個；用 chrome_read 讀", page["total"])
    } else {
        format!("元素共 {} 個，新增 {}、消失 {}（沒變的元素編號不變，可以直接用）", page["total"], page["addedTotal"], page["removed"])
    };
    Ok(format!(
        "{did}\n標題：{}\n網址：{}\n{summary}{}",
        page["title"].as_str().unwrap_or(""),
        page["url"].as_str().unwrap_or(""),
        if added.is_empty() || is_fresh { String::new() } else { format!("\n新增的元素：\n{}", added.join("\n")) }
    ))
}

fn element_script(reference: u64, action: &str) -> String {
    format!(
        "const el = document.querySelector('[data-pa-ref=\"{reference}\"]'); \
         if (!el) throw new Error('找不到編號 {reference} 的元素，先用 chrome_read 重新讀一次頁面'); \
         el.scrollIntoView({{ block: 'center' }}); {action}"
    )
}

/// 送真實的滑鼠事件（只聽 pointerdown／mousedown 的網站才點得動）
fn click_at(link: &Link, tab: &Tab, (x, y): (f64, f64)) -> Result<(), String> {
    for (kind, buttons) in [("mouseMoved", 0), ("mousePressed", 1), ("mouseReleased", 0)] {
        let mut params = json!({ "type": kind, "x": x, "y": y, "buttons": buttons });
        if kind != "mouseMoved" {
            params["button"] = json!("left");
            params["clickCount"] = json!(1);
        }
        link.call("Input.dispatchMouseEvent", params, Some(&tab.session_id))?;
    }
    Ok(())
}

fn point_of(value: &Value) -> Result<(f64, f64), String> {
    match (value["x"].as_f64(), value["y"].as_f64()) {
        (Some(x), Some(y)) => Ok((x, y)),
        _ => Err("量不到元素的位置（元素可能被隱藏了）".to_string()),
    }
}

fn click(args: &Value) -> Result<String, String> {
    let link = connect()?;
    let tab = pick_tab(args)?;
    let non_empty = |key: &str| args.get(key).and_then(Value::as_str).filter(|value| !value.trim().is_empty());
    let (what, point) = if let Some(reference) = args.get("ref").and_then(Value::as_u64) {
        let located = eval_body(&link, &tab, &element_script(reference, "await new Promise((r) => setTimeout(r, 120)); const r = el.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2 };")).map_err(|e| forget_tab_on_error(&tab, e))?;
        (format!("[{reference}]"), point_of(&located)?)
    } else if non_empty("selector").is_some() || non_empty("text").is_some() {
        let body = format!("{}{}", browser::RESOLVE_BY_BODY, browser::CLICK_BY_POINT_TAIL)
            .replace("__SELECTOR__", &json!(non_empty("selector").unwrap_or("")).to_string())
            .replace("__TEXT__", &json!(non_empty("text").unwrap_or("")).to_string());
        let located = run_with_refs(&link, &tab, &body).map_err(|e| forget_tab_on_error(&tab, e))?;
        let matched = located["matched"].as_u64().unwrap_or(1);
        let note = if matched > 1 { format!("（符合 {matched} 個，點了第一個；要點別個請用編號）") } else { String::new() };
        (format!("{}{note}", located["what"].as_str().unwrap_or("元素")), point_of(&located)?)
    } else {
        return Err("chrome_click 要給 ref（編號）、selector 或 text 其中一個".to_string());
    };
    std::thread::sleep(CLICK_SETTLE);
    let known_targets: Vec<String> = page_target_ids(&link).unwrap_or_default().iter().filter_map(|info| info["targetId"].as_str().map(str::to_string)).collect();
    click_at(&link, &tab, point).map_err(|e| forget_tab_on_error(&tab, e))?;
    // 點下去可能換頁：等新頁載完再掃元素，不然會回報 0 個
    wait_for_load(&link, &tab);
    let opened = adopt_opened_tabs(&link, &known_targets, &tab);
    Ok(format!("{}{opened}", after_action(&link, &tab, &format!("已點擊 {what}。"))?))
}

fn type_text(args: &Value) -> Result<String, String> {
    let link = connect()?;
    let tab = pick_tab(args)?;
    let reference = args.get("ref").and_then(Value::as_u64).ok_or("缺少 ref（元素編號，用 chrome_read 看）")?;
    let text = args.get("text").and_then(Value::as_str).ok_or("缺少 text（要輸入的文字）")?;
    let is_submit = args.get("submit").and_then(Value::as_bool).unwrap_or(false);
    // React 等框架的受控輸入框要走原生 setter 再發 input 事件；<select> 要先把文字換成 option 的 value
    let action = format!(
        "const value = {text}; el.focus(); {pick_option} \
         if (el.isContentEditable) {{ el.textContent = value; }} \
         else {{ const proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : el instanceof HTMLSelectElement ? HTMLSelectElement.prototype : HTMLInputElement.prototype; \
           Object.getOwnPropertyDescriptor(proto, 'value').set.call(el, el instanceof HTMLSelectElement ? pickOption(el, value) : value); }} \
         el.dispatchEvent(new Event('input', {{ bubbles: true }})); el.dispatchEvent(new Event('change', {{ bubbles: true }})); \
         if ({is_submit}) {{ const opts = {{ key: 'Enter', code: 'Enter', keyCode: 13, which: 13, bubbles: true }}; \
           el.dispatchEvent(new KeyboardEvent('keydown', opts)); el.dispatchEvent(new KeyboardEvent('keyup', opts)); \
           if (el.form) el.form.requestSubmit ? el.form.requestSubmit() : el.form.submit(); }} \
         return 'ok';",
        text = json!(text),
        pick_option = browser::PICK_OPTION,
    );
    eval_body(&link, &tab, &element_script(reference, &action)).map_err(|e| forget_tab_on_error(&tab, e))?;
    if is_submit {
        wait_for_load(&link, &tab);
    }
    after_action(&link, &tab, &format!("已在 [{reference}] 輸入文字{}。", if is_submit { "並送出" } else { "" }))
}

fn screenshot(args: &Value) -> Result<String, String> {
    let link = connect()?;
    let tab = pick_tab(args)?;
    let selector = args.get("selector").and_then(Value::as_str).filter(|s| !s.trim().is_empty());
    let is_full_page = args.get("full_page").and_then(Value::as_bool).unwrap_or(false);
    if is_full_page && selector.is_some() {
        return Err("full_page 和 selector 不能同時用（要整頁就不要給 selector）".to_string());
    }
    let mut params = json!({ "format": "png" });
    if let Some(selector) = selector {
        let rect = eval_body(&link, &tab, &browser::ELEMENT_RECT_BODY.replace("__SELECTOR__", &json!(selector).to_string())).map_err(|e| forget_tab_on_error(&tab, e))?;
        if rect["error"].is_string() {
            return Err(format!("找不到符合 {selector} 的元素（先用 chrome_read 確認選擇器）"));
        }
        let number = |key: &str| rect[key].as_f64().unwrap_or(0.0);
        if number("width") < 1.0 || number("height") < 1.0 {
            return Err(format!("{selector} 的大小是 0（元素被隱藏或還沒顯示），截不到"));
        }
        params["clip"] = json!({ "x": number("x"), "y": number("y"), "width": number("width"), "height": number("height"), "scale": 1 });
    } else if is_full_page {
        params["captureBeyondViewport"] = json!(true);
        let metrics = link.call("Page.getLayoutMetrics", json!({}), Some(&tab.session_id)).map_err(|e| forget_tab_on_error(&tab, e))?;
        let size = &metrics["cssContentSize"];
        params["clip"] = json!({ "x": 0, "y": 0, "width": size["width"], "height": size["height"], "scale": 1 });
    }
    let shot = link.call("Page.captureScreenshot", params, Some(&tab.session_id)).map_err(|e| forget_tab_on_error(&tab, e))?;
    let data = shot["data"].as_str().ok_or("Chrome 沒回傳圖片")?;
    let png = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, data).map_err(|e| format!("圖片解碼失敗：{e}"))?;
    let dir = crate::platform::app_dir().ok_or("找不到小程式資料夾")?.join(browser::SCREENSHOT_DIR);
    std::fs::create_dir_all(&dir).map_err(|e| format!("建不了截圖資料夾：{e}"))?;
    browser::remove_old_screenshots(&dir);
    let millis = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let path = dir.join(format!("chrome-{millis}.png"));
    std::fs::write(&path, &png).map_err(|e| format!("存不了截圖：{e}"))?;
    let what = selector.map_or(if is_full_page { "整頁".to_string() } else { "可視範圍".to_string() }, |s| format!("元素 {s}"));
    Ok(format!("已截圖（{what}，Chrome 分頁 {}）：{}\n用 Read 工具讀這個檔案就能看到畫面。", tab.id, path.to_string_lossy()))
}

fn close_tab(args: &Value) -> Result<String, String> {
    let link = connect()?;
    let tab = pick_tab(args)?;
    let _ = link.call("Target.closeTarget", json!({ "targetId": tab.target_id }), None);
    let mut tabs = TABS.lock().map_err(|e| e.to_string())?;
    tabs.list.retain(|other| other.id != tab.id);
    if tabs.active == Some(tab.id) {
        tabs.active = tabs.list.last().map(|other| other.id);
    }
    Ok(format!("已關掉 Chrome 分頁 {}。還剩 {} 個我開的分頁。", tab.id, tabs.list.len()))
}

/// 控制埠轉進來的 chrome_* 操作（browser.rs 的 dispatch）
pub fn handle(op: &str, args: &Value) -> Result<String, String> {
    match op {
        "chrome_list" => list(),
        "chrome_open" => open(args),
        "chrome_read" => read(args),
        "chrome_click" => click(args),
        "chrome_type" => type_text(args),
        "chrome_screenshot" => screenshot(args),
        "chrome_close_tab" => close_tab(args),
        other => Err(format!("不認得的 Chrome 操作：{other}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 解析除錯埠檔案() {
        assert_eq!(parse_active_port("9222\n/devtools/browser/abc-123\n"), Some((9222, "/devtools/browser/abc-123".to_string())));
        assert_eq!(parse_active_port("9222\r\n/devtools/browser/x\r\n"), Some((9222, "/devtools/browser/x".to_string())));
    }

    #[test]
    fn 壞掉的除錯埠檔案回_none() {
        assert_eq!(parse_active_port(""), None);
        assert_eq!(parse_active_port("9222"), None);
        assert_eq!(parse_active_port("abc\n/devtools/browser/x"), None);
        assert_eq!(parse_active_port("9222\nnot-a-path"), None);
        assert_eq!(parse_active_port("99999\n/devtools/browser/x"), None);
    }

    #[test]
    fn 組出連線網址() {
        assert_eq!(ws_url(9222, "/devtools/browser/abc"), "ws://127.0.0.1:9222/devtools/browser/abc");
    }

    #[test]
    fn 選分頁_指定的優先_沒指定用目前的() {
        assert_eq!(resolve_tab(&[1, 2, 3], Some(2), Some(3)), Ok(2));
        assert_eq!(resolve_tab(&[1, 2, 3], None, Some(3)), Ok(3));
    }

    #[test]
    fn 點擊另開的新分頁_只認同一個來源開的_點之前沒有的頁面() {
        let after = vec![
            json!({ "targetId": "old", "type": "page", "openerId": "me" }),
            json!({ "targetId": "new", "type": "page", "openerId": "me" }),
            json!({ "targetId": "other", "type": "page", "openerId": "someone" }),
            json!({ "targetId": "worker", "type": "service_worker", "openerId": "me" }),
            json!({ "targetId": "manual", "type": "page" }),
        ];
        assert_eq!(newly_opened_targets(&["old".to_string()], &after, "me"), vec!["new".to_string()]);
        assert!(newly_opened_targets(&[], &[], "me").is_empty());
    }

    #[test]
    fn 選分頁_不存在或沒有分頁要給清楚的錯誤() {
        assert!(resolve_tab(&[1, 2], Some(9), Some(1)).unwrap_err().contains("沒有 Chrome 分頁 9"));
        assert!(resolve_tab(&[], None, None).unwrap_err().contains("chrome_open"));
    }

    #[test]
    fn 例外訊息取第一行並去掉_error_前綴() {
        assert_eq!(exception_message(&json!({ "exception": { "description": "Error: 找不到編號 3 的元素\n    at <anonymous>:1:1" } })), "找不到編號 3 的元素");
        assert_eq!(exception_message(&json!({ "text": "Uncaught" })), "Uncaught");
        assert_eq!(exception_message(&json!({})), "網頁腳本出錯");
    }
}
