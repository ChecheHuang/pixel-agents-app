//! 內建瀏覽器的 DevTools 能力（走 WebView2 的 DevTools Protocol，像 Chrome DevTools 一樣操控）：
//! 主控台訊息、網路請求、滑鼠移上去、按鍵、拖曳、alert／confirm 對話框、檔案上傳、模擬裝置與視窗大小。
//! 全部在背景進行：用 DevTools 直接把輸入事件送進頁面，不需要視窗在前景、也不動使用者的焦點。
//! 純計算（事件整理、按鍵解析、對話框決策、輸出文字）與碰系統的部分分開，前者有單元測試。

use std::{
    collections::{HashMap, VecDeque},
    sync::Mutex,
};
#[cfg(windows)]
use std::time::Duration;

use serde_json::{json, Value};
use tauri::{AppHandle, Webview, Wry};

use crate::browser::{after_action, arg_str, run_script, script_with_refs, RESOLVE_BY_BODY};

// ---- 記錄（主控台與網路）----

/// 每個分頁最多留這麼多則：夠看最近發生什麼，又不會越記越大
const CONSOLE_CAP: usize = 200;
const NETWORK_CAP: usize = 300;
const TEXT_MAX_CHARS: usize = 300;
const DEFAULT_CONSOLE_LIMIT: usize = 50;
const DEFAULT_NETWORK_LIMIT: usize = 40;

struct ConsoleEntry {
    level: String,
    text: String,
}

struct NetEntry {
    id: String,
    method: String,
    url: String,
    kind: String,
    status: Option<u64>,
    mime: String,
    error: Option<String>,
    size: Option<u64>,
}

#[derive(Default)]
struct Log {
    console: VecDeque<ConsoleEntry>,
    network: VecDeque<NetEntry>,
}

// 分頁（webview label）→ 記錄
static LOGS: Mutex<Option<HashMap<String, Log>>> = Mutex::new(None);

fn with_log<T>(label: &str, f: impl FnOnce(&mut Log) -> T) -> Option<T> {
    let mut logs = LOGS.lock().ok()?;
    Some(f(logs.get_or_insert_with(HashMap::new).entry(label.to_string()).or_default()))
}

/// 分頁關掉就忘掉它的記錄
pub fn forget(label: &str) {
    if let Ok(mut logs) = LOGS.lock() {
        logs.as_mut().map(|all| all.remove(label));
    }
}

fn push_capped<T>(queue: &mut VecDeque<T>, item: T, cap: usize) {
    if queue.len() >= cap {
        queue.pop_front();
    }
    queue.push_back(item);
}

/// 壓成單行並截短：換行與連續空白變成一個空格
fn one_line(text: &str, max_chars: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= max_chars {
        return line;
    }
    format!("{}…", line.chars().take(max_chars).collect::<String>())
}

/// console.log 的一個參數（DevTools 的 RemoteObject）轉成文字
fn remote_object_text(arg: &Value) -> String {
    match &arg["value"] {
        Value::String(text) => text.clone(),
        Value::Null => arg["description"].as_str().or(arg["type"].as_str()).unwrap_or_default().to_owned(),
        other => other.to_string(),
    }
}

/// 一個 DevTools 事件寫進記錄（純計算）。不認得的事件略過
fn apply_event(log: &mut Log, method: &str, params: &Value) {
    let console = |level: &str, text: String| ConsoleEntry { level: level.to_owned(), text: one_line(&text, TEXT_MAX_CHARS) };
    match method {
        "Runtime.consoleAPICalled" => {
            let level = match params["type"].as_str().unwrap_or("log") {
                "warning" => "warning",
                "error" | "assert" => "error",
                "info" => "info",
                "debug" => "debug",
                _ => "log",
            };
            let text = params["args"].as_array().map(|args| args.iter().map(remote_object_text).collect::<Vec<_>>().join(" ")).unwrap_or_default();
            push_capped(&mut log.console, console(level, text), CONSOLE_CAP);
        }
        "Runtime.exceptionThrown" => {
            let details = &params["exceptionDetails"];
            let text = details["exception"]["description"].as_str().or(details["text"].as_str()).unwrap_or("未捕捉的例外");
            let place = details["url"].as_str().map(|url| format!("（{url}:{}）", details["lineNumber"])).unwrap_or_default();
            push_capped(&mut log.console, console("exception", format!("{text}{place}")), CONSOLE_CAP);
        }
        "Log.entryAdded" => {
            let entry = &params["entry"];
            let level = match entry["level"].as_str().unwrap_or("info") {
                "error" => "error",
                "warning" => "warning",
                _ => "info",
            };
            let url = entry["url"].as_str().map(|url| format!("（{url}）")).unwrap_or_default();
            push_capped(&mut log.console, console(level, format!("{}{url}", entry["text"].as_str().unwrap_or_default())), CONSOLE_CAP);
        }
        "Network.requestWillBeSent" => {
            let entry = NetEntry {
                id: params["requestId"].as_str().unwrap_or_default().to_owned(),
                method: params["request"]["method"].as_str().unwrap_or("GET").to_owned(),
                url: params["request"]["url"].as_str().unwrap_or_default().to_owned(),
                kind: params["type"].as_str().unwrap_or("Other").to_owned(),
                status: None,
                mime: String::new(),
                error: None,
                size: None,
            };
            // 轉址會用同一個 requestId 再送一次：換成新的那筆
            log.network.retain(|old| old.id != entry.id);
            push_capped(&mut log.network, entry, NETWORK_CAP);
        }
        "Network.responseReceived" => {
            let id = params["requestId"].as_str().unwrap_or_default();
            if let Some(entry) = log.network.iter_mut().find(|entry| entry.id == id) {
                entry.status = params["response"]["status"].as_u64();
                entry.mime = params["response"]["mimeType"].as_str().unwrap_or_default().to_owned();
            }
        }
        "Network.loadingFinished" => {
            let id = params["requestId"].as_str().unwrap_or_default();
            if let Some(entry) = log.network.iter_mut().find(|entry| entry.id == id) {
                entry.size = params["encodedDataLength"].as_f64().map(|bytes| bytes as u64);
            }
        }
        "Network.loadingFailed" => {
            let id = params["requestId"].as_str().unwrap_or_default();
            if let Some(entry) = log.network.iter_mut().find(|entry| entry.id == id) {
                let reason = params["errorText"].as_str().unwrap_or("失敗");
                entry.error = Some(if params["canceled"].as_bool().unwrap_or(false) { format!("{reason}（已取消）") } else { reason.to_owned() });
            }
        }
        _ => {}
    }
}

/// 要列哪些等級（純計算）：error 只看錯誤與例外，warning 再加警告，其他（all）全部
fn console_levels(filter: &str) -> &'static [&'static str] {
    match filter {
        "error" => &["error", "exception"],
        "warning" => &["warning", "error", "exception"],
        _ => &["log", "info", "debug", "warning", "error", "exception", "dialog"],
    }
}

fn console_text(log: &Log, filter: &str, limit: usize) -> String {
    let levels = console_levels(filter);
    let matched: Vec<&ConsoleEntry> = log.console.iter().filter(|entry| levels.contains(&entry.level.as_str())).collect();
    if matched.is_empty() {
        return format!("（沒有符合的主控台訊息。記錄從這個分頁建立後開始，每個分頁最多留最近 {CONSOLE_CAP} 則）");
    }
    let start = matched.len().saturating_sub(limit);
    let lines: Vec<String> = matched[start..].iter().map(|entry| format!("[{}] {}", entry.level, entry.text)).collect();
    let skipped = if start > 0 { format!("（只列最近 {limit} 則，更早的還有 {start} 則）\n") } else { String::new() };
    format!("{skipped}{}", lines.join("\n"))
}

fn size_text(bytes: u64) -> String {
    match bytes {
        0..=1023 => format!("{bytes}B"),
        1024..=1_048_575 => format!("{:.1}KB", bytes as f64 / 1024.0),
        _ => format!("{:.1}MB", bytes as f64 / 1_048_576.0),
    }
}

fn network_line(entry: &NetEntry) -> String {
    let state = match (&entry.error, entry.status) {
        (Some(error), _) => format!("失敗：{error}"),
        (None, Some(status)) => format!("{status} {} {}", entry.mime, entry.size.map(size_text).unwrap_or_default()),
        (None, None) => "載入中".to_owned(),
    };
    format!("{} {} [{}] {}", entry.method, one_line(&entry.url, 160), entry.kind, state.trim_end())
}

/// 失敗＝連線失敗或狀態碼 400 以上
fn is_failed(entry: &NetEntry) -> bool {
    entry.error.is_some() || entry.status.is_some_and(|status| status >= 400)
}

fn network_text(log: &Log, url_contains: &str, failed_only: bool, limit: usize) -> String {
    let wanted = url_contains.to_lowercase();
    let matched: Vec<&NetEntry> = log.network.iter().filter(|entry| entry.url.to_lowercase().contains(&wanted) && (!failed_only || is_failed(entry))).collect();
    if matched.is_empty() {
        return format!("（沒有符合的網路請求。記錄從這個分頁建立後開始，每個分頁最多留最近 {NETWORK_CAP} 筆）");
    }
    let start = matched.len().saturating_sub(limit);
    let skipped = if start > 0 { format!("（只列最近 {limit} 筆，更早的還有 {start} 筆）\n") } else { String::new() };
    format!("{skipped}{}", matched[start..].iter().map(|entry| network_line(entry)).collect::<Vec<_>>().join("\n"))
}

// ---- 按鍵 ----

pub(crate) const MODIFIER_ALT: u32 = 1;
pub(crate) const MODIFIER_CTRL: u32 = 2;
pub(crate) const MODIFIER_META: u32 = 4;
pub(crate) const MODIFIER_SHIFT: u32 = 8;

#[derive(Debug, PartialEq)]
pub(crate) struct KeyPress {
    pub key: String,
    pub code: String,
    pub virtual_key: u32,
    pub text: Option<String>,
    pub modifiers: u32,
}

/// 具名按鍵：（名稱, code, Windows 虛擬鍵碼, 會輸入的字）
const NAMED_KEYS: [(&str, &str, u32, Option<&str>); 27] = [
    ("Enter", "Enter", 13, Some("\r")),
    ("Escape", "Escape", 27, None),
    ("Tab", "Tab", 9, None),
    ("Backspace", "Backspace", 8, None),
    ("Delete", "Delete", 46, None),
    ("Space", "Space", 32, Some(" ")),
    ("ArrowUp", "ArrowUp", 38, None),
    ("ArrowDown", "ArrowDown", 40, None),
    ("ArrowLeft", "ArrowLeft", 37, None),
    ("ArrowRight", "ArrowRight", 39, None),
    ("Home", "Home", 36, None),
    ("End", "End", 35, None),
    ("PageUp", "PageUp", 33, None),
    ("PageDown", "PageDown", 34, None),
    ("Insert", "Insert", 45, None),
    ("F1", "F1", 112, None),
    ("F2", "F2", 113, None),
    ("F3", "F3", 114, None),
    ("F4", "F4", 115, None),
    ("F5", "F5", 116, None),
    ("F6", "F6", 117, None),
    ("F7", "F7", 118, None),
    ("F8", "F8", 119, None),
    ("F9", "F9", 120, None),
    ("F10", "F10", 121, None),
    ("F11", "F11", 122, None),
    ("F12", "F12", 123, None),
];

/// 解析 "Enter"、"Control+A"、"Shift+Tab"、"a" 這種按鍵描述（純計算）
pub(crate) fn parse_key(description: &str) -> Result<KeyPress, String> {
    let parts: Vec<&str> = description.split('+').map(str::trim).filter(|part| !part.is_empty()).collect();
    let (main, modifier_parts) = parts.split_last().ok_or("key 是空的")?;
    let modifiers = modifier_parts.iter().try_fold(0u32, |bits, part| {
        let bit = match part.to_ascii_lowercase().as_str() {
            "alt" | "option" => MODIFIER_ALT,
            "control" | "ctrl" => MODIFIER_CTRL,
            "meta" | "cmd" | "command" | "win" => MODIFIER_META,
            "shift" => MODIFIER_SHIFT,
            other => return Err(format!("不認得的修飾鍵「{other}」（可用 Control、Shift、Alt、Meta）")),
        };
        Ok(bits | bit)
    })?;
    let has_command_modifier = modifiers & (MODIFIER_CTRL | MODIFIER_ALT | MODIFIER_META) != 0;
    if let Some((name, code, virtual_key, text)) = NAMED_KEYS.iter().find(|(name, ..)| name.eq_ignore_ascii_case(main)) {
        return Ok(KeyPress { key: (*name).to_owned(), code: (*code).to_owned(), virtual_key: *virtual_key, text: text.filter(|_| !has_command_modifier).map(str::to_owned), modifiers });
    }
    let mut chars = main.chars();
    match (chars.next(), chars.next()) {
        (Some(ch), None) if ch.is_ascii_alphabetic() => {
            let upper = ch.to_ascii_uppercase();
            let shown = if modifiers & MODIFIER_SHIFT != 0 { upper } else { ch.to_ascii_lowercase() };
            Ok(KeyPress { key: shown.to_string(), code: format!("Key{upper}"), virtual_key: upper as u32, text: (!has_command_modifier).then(|| shown.to_string()), modifiers })
        }
        (Some(ch), None) if ch.is_ascii_digit() => Ok(KeyPress { key: ch.to_string(), code: format!("Digit{ch}"), virtual_key: ch as u32, text: (!has_command_modifier).then(|| ch.to_string()), modifiers }),
        (Some(ch), None) => Ok(KeyPress { key: ch.to_string(), code: String::new(), virtual_key: 0, text: (!has_command_modifier).then(|| ch.to_string()), modifiers }),
        _ => Err(format!("不認得的按鍵「{main}」（可用 Enter、Escape、Tab、Backspace、Delete、Space、方向鍵 ArrowUp／ArrowDown／ArrowLeft／ArrowRight、Home、End、PageUp、PageDown、F1～F12，或單一個字母數字；組合鍵像 Control+A）")),
    }
}

/// 一次按鍵要送的兩個 DevTools 事件（按下、放開）的參數（純計算）
fn key_events(press: &KeyPress) -> [Value; 2] {
    let down_type = if press.text.is_some() { "keyDown" } else { "rawKeyDown" };
    let mut down = json!({ "type": down_type, "key": press.key, "code": press.code, "windowsVirtualKeyCode": press.virtual_key, "modifiers": press.modifiers });
    if let Some(text) = &press.text {
        down["text"] = json!(text);
    }
    let up = json!({ "type": "keyUp", "key": press.key, "code": press.code, "windowsVirtualKeyCode": press.virtual_key, "modifiers": press.modifiers });
    [down, up]
}

// ---- 拖曳 ----

const DRAG_STEPS: u32 = 8;

/// 從起點到終點的滑鼠事件序列（純計算）：按下、分幾步移動、放開
fn drag_events(from: (f64, f64), to: (f64, f64)) -> Vec<Value> {
    let press = json!({ "type": "mousePressed", "x": from.0, "y": from.1, "button": "left", "buttons": 1, "clickCount": 1 });
    let moves = (1..=DRAG_STEPS).map(|step| {
        let progress = f64::from(step) / f64::from(DRAG_STEPS);
        json!({ "type": "mouseMoved", "x": from.0 + (to.0 - from.0) * progress, "y": from.1 + (to.1 - from.1) * progress, "button": "left", "buttons": 1 })
    });
    let release = json!({ "type": "mouseReleased", "x": to.0, "y": to.1, "button": "left", "buttons": 0, "clickCount": 1 });
    std::iter::once(press).chain(moves).chain(std::iter::once(release)).collect()
}

// ---- 對話框 ----

#[derive(Clone, Copy, Debug, PartialEq)]
enum DialogKind {
    Alert,
    Confirm,
    Prompt,
    BeforeUnload,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum DialogMode {
    Auto,
    Accept,
    Dismiss,
    Native,
}

#[derive(Debug, PartialEq)]
enum DialogDecision {
    Native,
    Accept,
    Dismiss,
}

/// 對話框怎麼處理（純計算）。使用者自己操作時（agent 沒在用這個瀏覽器）一律照原本的方式跳出來，不替使用者決定；
/// agent 在操作時：auto＝alert 與離開頁面確認接受、confirm 與 prompt 取消（避免點到「確定要刪除？」就真的刪了），
/// 想讓 confirm 通過要用 browser_dialog 設成 accept
fn decide_dialog(mode: DialogMode, kind: DialogKind, is_agent_active: bool) -> DialogDecision {
    match (mode, is_agent_active) {
        (DialogMode::Native, _) | (_, false) => DialogDecision::Native,
        (DialogMode::Accept, true) => DialogDecision::Accept,
        (DialogMode::Dismiss, true) => DialogDecision::Dismiss,
        (DialogMode::Auto, true) => match kind {
            DialogKind::Alert | DialogKind::BeforeUnload => DialogDecision::Accept,
            DialogKind::Confirm | DialogKind::Prompt => DialogDecision::Dismiss,
        },
    }
}

fn parse_mode(text: &str) -> Result<DialogMode, String> {
    match text {
        "auto" => Ok(DialogMode::Auto),
        "accept" => Ok(DialogMode::Accept),
        "dismiss" => Ok(DialogMode::Dismiss),
        "native" => Ok(DialogMode::Native),
        other => Err(format!("mode 只能是 auto、accept、dismiss、native，不是「{other}」")),
    }
}

fn mode_text(mode: DialogMode) -> &'static str {
    match mode {
        DialogMode::Auto => "auto（alert 接受，confirm／prompt 取消）",
        DialogMode::Accept => "accept（全部接受）",
        DialogMode::Dismiss => "dismiss（全部取消）",
        DialogMode::Native => "native（照原本跳出視窗）",
    }
}

#[derive(Clone)]
struct DialogSetting {
    mode: DialogMode,
    prompt_text: String,
}

// 瀏覽器角色 id → 對話框設定；沒設過就是 auto
static DIALOGS: Mutex<Option<HashMap<u64, DialogSetting>>> = Mutex::new(None);

fn dialog_setting(id: u64) -> DialogSetting {
    DIALOGS.lock().ok().and_then(|all| all.as_ref().and_then(|settings| settings.get(&id).cloned())).unwrap_or(DialogSetting { mode: DialogMode::Auto, prompt_text: String::new() })
}

// ---- 模擬裝置 ----

struct Device {
    width: u32,
    height: u32,
    scale: f64,
    user_agent: &'static str,
}

const MOBILE_SAFARI: &str = "Mozilla/5.0 (iPhone; CPU iPhone OS 17_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Mobile/15E148 Safari/604.1";
const MOBILE_CHROME: &str = "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/124.0 Mobile Safari/537.36";
const TABLET_SAFARI: &str = "Mozilla/5.0 (iPad; CPU OS 17_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.0 Mobile/15E148 Safari/604.1";

fn device_preset(name: &str) -> Option<Device> {
    match name {
        "iphone" => Some(Device { width: 390, height: 844, scale: 3.0, user_agent: MOBILE_SAFARI }),
        "android" => Some(Device { width: 412, height: 915, scale: 2.625, user_agent: MOBILE_CHROME }),
        "ipad" => Some(Device { width: 820, height: 1180, scale: 2.0, user_agent: TABLET_SAFARI }),
        _ => None,
    }
}

const MAX_VIEWPORT_PX: u64 = 4000;

// ---- 碰系統：DevTools Protocol ----

#[cfg(windows)]
const CDP_TIMEOUT: Duration = Duration::from_secs(10);

/// 呼叫一個 DevTools Protocol 方法並等結果
#[cfg(windows)]
fn cdp(webview: &Webview<Wry>, method: &str, params: &Value) -> Result<Value, String> {
    use webview2_com::CallDevToolsProtocolMethodCompletedHandler;

    let (sender, receiver) = std::sync::mpsc::channel::<Result<Value, String>>();
    let (name, body) = (method.to_owned(), params.to_string());
    webview
        .with_webview(move |platform| unsafe {
            let started = (|| -> Result<(), String> {
                let core = platform.controller().CoreWebView2().map_err(|e| e.to_string())?;
                let done = sender.clone();
                let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, json| {
                    let outcome = result.map_err(|e| e.to_string()).and_then(|()| serde_json::from_str::<Value>(&json).map_err(|e| e.to_string()));
                    let _ = done.send(outcome);
                    Ok(())
                }));
                core.CallDevToolsProtocolMethod(&windows_core::HSTRING::from(name), &windows_core::HSTRING::from(body), &handler).map_err(|e| e.to_string())
            })();
            if let Err(e) = started {
                let _ = sender.send(Err(e));
            }
        })
        .map_err(|e| e.to_string())?;
    receiver.recv_timeout(CDP_TIMEOUT).map_err(|_| format!("{method} 逾時"))?
}

#[cfg(not(windows))]
fn cdp(_webview: &Webview<Wry>, _method: &str, _params: &Value) -> Result<Value, String> {
    Err("這個功能目前只有 Windows 版支援".to_string())
}

const SUBSCRIBED_EVENTS: [&str; 8] = [
    "Page.javascriptDialogOpening",
    "Runtime.consoleAPICalled",
    "Runtime.exceptionThrown",
    "Log.entryAdded",
    "Network.requestWillBeSent",
    "Network.responseReceived",
    "Network.loadingFailed",
    "Network.loadingFinished",
];

// 分頁建立時就開始記錄（不然 agent 要看載入過程的錯誤時，記錄是空的）；網路記錄不留回應內容，緩衝開最小
const ENABLE_CALLS: [(&str, &str); 5] = [
    ("Page.enable", "{}"),
    ("Runtime.enable", "{}"),
    ("Log.enable", "{}"),
    ("Network.enable", r#"{"maxTotalBufferSize":1000000,"maxResourceBufferSize":100000}"#),
    // 讓頁面以為自己有焦點：分頁在背景（沒有焦點）時，按鍵、hover 也照常運作
    ("Emulation.setFocusEmulationEnabled", r#"{"enabled":true}"#),
];

/// 分頁建立時呼叫一次：訂閱 DevTools 事件寫進記錄、接管對話框事件
#[cfg(windows)]
pub fn attach(webview: &Webview<Wry>) {
    use webview2_com::{take_pwstr, CallDevToolsProtocolMethodCompletedHandler, DevToolsProtocolEventReceivedEventHandler};
    use windows_core::PWSTR;

    /// 網頁跳出對話框（DevTools 的 Page.javascriptDialogOpening）：照設定接受或取消；要照原本的就什麼都不做，讓視窗自己跳出來
    fn on_dialog(label: &str, core: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2, params: &Value) {
        let kind = match params["type"].as_str().unwrap_or("alert") {
            "confirm" => DialogKind::Confirm,
            "prompt" => DialogKind::Prompt,
            "beforeunload" => DialogKind::BeforeUnload,
            _ => DialogKind::Alert,
        };
        let browser_id = crate::browser::parse_label(label).map(|(id, _)| id);
        let setting = browser_id.map(dialog_setting).unwrap_or(DialogSetting { mode: DialogMode::Native, prompt_text: String::new() });
        let decision = decide_dialog(setting.mode, kind, browser_id.is_some_and(crate::browser::is_agent_active));
        let outcome = match decision {
            DialogDecision::Native => "（照原本跳出視窗）",
            DialogDecision::Accept => "→ 已接受",
            DialogDecision::Dismiss => "→ 已取消",
        };
        let kind_text = match kind {
            DialogKind::Alert => "alert",
            DialogKind::Confirm => "confirm",
            DialogKind::Prompt => "prompt",
            DialogKind::BeforeUnload => "離開頁面確認",
        };
        let message = params["message"].as_str().unwrap_or_default();
        with_log(label, |log| push_capped(&mut log.console, ConsoleEntry { level: "dialog".to_owned(), text: one_line(&format!("{kind_text}「{message}」{outcome}"), TEXT_MAX_CHARS) }, CONSOLE_CAP));
        if decision == DialogDecision::Native {
            return;
        }
        let prompt_text = if setting.prompt_text.is_empty() { params["defaultPrompt"].as_str().unwrap_or_default().to_owned() } else { setting.prompt_text };
        let reply = json!({ "accept": decision == DialogDecision::Accept, "promptText": prompt_text }).to_string();
        let ignore = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| Ok(())));
        unsafe {
            let _ = core.CallDevToolsProtocolMethod(&windows_core::HSTRING::from("Page.handleJavaScriptDialog"), &windows_core::HSTRING::from(reply), &ignore);
        }
    }

    let label = webview.label().to_string();
    let result = webview.with_webview(move |platform| unsafe {
        let Ok(core) = platform.controller().CoreWebView2() else {
            return;
        };
        for event in SUBSCRIBED_EVENTS {
            let Ok(receiver) = core.GetDevToolsProtocolEventReceiver(&windows_core::HSTRING::from(event)) else {
                continue;
            };
            let (event_label, method) = (label.clone(), event.to_owned());
            let handler = DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |sender, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let mut json = PWSTR::null();
                if args.ParameterObjectAsJson(&mut json).is_ok() {
                    if let Ok(params) = serde_json::from_str::<Value>(&take_pwstr(json)) {
                        match (method.as_str(), sender) {
                            ("Page.javascriptDialogOpening", Some(core)) => on_dialog(&event_label, &core, &params),
                            _ => {
                                with_log(&event_label, |log| apply_event(log, &method, &params));
                            }
                        }
                    }
                }
                Ok(())
            }));
            let mut token = 0i64;
            let _ = receiver.add_DevToolsProtocolEventReceived(&handler, &mut token);
        }
        for (method, params) in ENABLE_CALLS {
            let ignore = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| Ok(())));
            let _ = core.CallDevToolsProtocolMethod(&windows_core::HSTRING::from(method), &windows_core::HSTRING::from(params), &ignore);
        }
    });
    if let Err(e) = result {
        eprintln!("[browser] 開 DevTools 記錄失敗：{e}");
    }
}

#[cfg(not(windows))]
pub fn attach(_webview: &Webview<Wry>) {}

// ---- 工具 ----

fn webview_of(app: &AppHandle, id: u64) -> Result<Webview<Wry>, String> {
    crate::browser::active_webview(app, id).ok_or_else(|| "這個瀏覽器還沒有分頁".to_string())
}

fn label_of_active(id: u64) -> Result<String, String> {
    crate::browser::active_label(id).ok_or_else(|| "這個瀏覽器還沒有分頁".to_string())
}

fn limit_arg(args: &Value, default: usize) -> usize {
    args.get("limit").and_then(Value::as_u64).map_or(default, |limit| limit.clamp(1, 500) as usize)
}

/// browser_console：目前分頁的主控台訊息
pub fn console(id: u64, args: &Value) -> Result<String, String> {
    let label = label_of_active(id)?;
    let filter = args.get("level").and_then(Value::as_str).unwrap_or("all");
    let text = with_log(&label, |log| console_text(log, filter, limit_arg(args, DEFAULT_CONSOLE_LIMIT))).ok_or("讀不到記錄")?;
    if args.get("clear").and_then(Value::as_bool).unwrap_or(false) {
        with_log(&label, |log| log.console.clear());
    }
    Ok(text)
}

/// browser_network：目前分頁發出的網路請求
pub fn network(id: u64, args: &Value) -> Result<String, String> {
    let label = label_of_active(id)?;
    let contains = args.get("url_contains").and_then(Value::as_str).unwrap_or("");
    let failed_only = args.get("failed_only").and_then(Value::as_bool).unwrap_or(false);
    let text = with_log(&label, |log| network_text(log, contains, failed_only, limit_arg(args, DEFAULT_NETWORK_LIMIT))).ok_or("讀不到記錄")?;
    if args.get("clear").and_then(Value::as_bool).unwrap_or(false) {
        with_log(&label, |log| log.network.clear());
    }
    Ok(text)
}

// 找到元素（RESOLVE_BY_BODY）之後：（要的話先聚焦）只在看不到時才捲動（拖曳要連續算起點與終點，已經看得到就不能動畫面），回傳中心點（網頁座標）
const POINT_TAIL: &str = "__FOCUS__el.scrollIntoView({ block: 'nearest', inline: 'nearest' }); await new Promise((resolve) => setTimeout(resolve, 120)); const r = el.getBoundingClientRect(); return { x: r.left + r.width / 2, y: r.top + r.height / 2, what: el.tagName.toLowerCase() + ' ' + clean(textOf(el)) };";

/// 用 ref（編號）、selector 或 text 找元素，回傳中心點（網頁座標）。key_prefix 讓拖曳能分「起點」「終點」
fn point_of(app: &AppHandle, id: u64, args: &Value, key_prefix: &str, should_focus: bool) -> Result<(f64, f64), String> {
    let text_of = |key: &str| args.get(format!("{key_prefix}{key}")).and_then(Value::as_str).filter(|value| !value.trim().is_empty());
    let selector = match args.get(format!("{key_prefix}ref")).and_then(Value::as_u64) {
        Some(reference) => Some(format!("[data-pa-ref=\"{reference}\"]")),
        None => text_of("selector").map(str::to_owned),
    };
    let text = text_of("text");
    if selector.is_none() && text.is_none() {
        let name = if key_prefix.is_empty() { String::new() } else { format!("{key_prefix}（起點用 from_、終點用 to_）") };
        return Err(format!("要用 {key_prefix}ref（編號）、{key_prefix}selector 或 {key_prefix}text 指定元素{name}"));
    }
    let focus = if should_focus { "el.focus?.(); " } else { "" };
    let tail = POINT_TAIL.replace("__FOCUS__", focus);
    let body = format!("{RESOLVE_BY_BODY}{tail}")
        .replace("__SELECTOR__", &json!(selector.unwrap_or_default()).to_string())
        .replace("__TEXT__", &json!(text.unwrap_or_default()).to_string());
    let raw = run_script(app, id, &script_with_refs(&body))?;
    let point: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    match (point["x"].as_f64(), point["y"].as_f64()) {
        (Some(x), Some(y)) => Ok((x, y)),
        _ => Err("算不出元素的位置".to_string()),
    }
}

fn dispatch_mouse(webview: &Webview<Wry>, event: &Value) -> Result<(), String> {
    cdp(webview, "Input.dispatchMouseEvent", event).map(|_| ())
}

/// 一次真實點擊要送的滑鼠事件（移到、按下、放開）（純計算）
fn click_events(at: (f64, f64)) -> [Value; 3] {
    [
        json!({ "type": "mouseMoved", "x": at.0, "y": at.1, "pointerType": "mouse" }),
        json!({ "type": "mousePressed", "x": at.0, "y": at.1, "button": "left", "buttons": 1, "clickCount": 1 }),
        json!({ "type": "mouseReleased", "x": at.0, "y": at.1, "button": "left", "buttons": 0, "clickCount": 1 }),
    ]
}

/// 在網頁座標點一下（真實滑鼠事件：pointerdown、mousedown、pointerup、mouseup、click 都會觸發）
pub(crate) fn mouse_click_at(app: &AppHandle, id: u64, at: (f64, f64)) -> Result<(), String> {
    let webview = webview_of(app, id)?;
    click_events(at).iter().try_for_each(|event| dispatch_mouse(&webview, event))
}

/// 用 ref／selector／text 找到元素並點它的中心
pub(crate) fn mouse_click(app: &AppHandle, id: u64, args: &Value) -> Result<(), String> {
    mouse_click_at(app, id, point_of(app, id, args, "", true)?)
}

/// browser_hover：把滑鼠移到元素上（開下拉選單、顯示提示）
pub fn hover(app: &AppHandle, id: u64, args: &Value) -> Result<String, String> {
    let (x, y) = point_of(app, id, args, "", false)?;
    dispatch_mouse(&webview_of(app, id)?, &json!({ "type": "mouseMoved", "x": x, "y": y, "pointerType": "mouse" }))?;
    after_action(app, id, "已把滑鼠移到元素上。")
}

/// browser_press_key：按一個鍵或組合鍵；有指定元素就先讓它取得焦點
pub fn press_key(app: &AppHandle, id: u64, args: &Value) -> Result<String, String> {
    let description = arg_str(args, "key")?;
    let press = parse_key(description)?;
    let has_target = ["ref", "selector", "text"].iter().any(|key| args.get(key).is_some_and(|value| !value.is_null()));
    if has_target {
        point_of(app, id, args, "", true)?;
    }
    let webview = webview_of(app, id)?;
    key_events(&press).iter().try_for_each(|event| cdp(&webview, "Input.dispatchKeyEvent", event).map(|_| ()))?;
    after_action(app, id, &format!("已按下 {description}。"))
}

/// browser_drag：按住起點元素、拖到終點元素再放開（用滑鼠事件，適用大多數拖曳排序；原生 HTML5 拖放不一定支援）
pub fn drag(app: &AppHandle, id: u64, args: &Value) -> Result<String, String> {
    let from = point_of(app, id, args, "from_", false)?;
    let to = point_of(app, id, args, "to_", false)?;
    let webview = webview_of(app, id)?;
    drag_events(from, to).iter().try_for_each(|event| dispatch_mouse(&webview, event))?;
    after_action(app, id, "已拖曳。")
}

/// browser_dialog：設定 alert／confirm／prompt 的處理方式，並列出最近跳過哪些對話框
pub fn dialog(id: u64, args: &Value) -> Result<String, String> {
    let label = label_of_active(id)?;
    if let Some(mode) = args.get("mode").and_then(Value::as_str) {
        let mode = parse_mode(mode)?;
        let prompt_text = args.get("prompt_text").and_then(Value::as_str).unwrap_or_default().to_owned();
        DIALOGS.lock().map_err(|e| e.to_string())?.get_or_insert_with(HashMap::new).insert(id, DialogSetting { mode, prompt_text });
    }
    let setting = dialog_setting(id);
    let recent = with_log(&label, |log| log.console.iter().filter(|entry| entry.level == "dialog").map(|entry| entry.text.clone()).collect::<Vec<_>>()).unwrap_or_default();
    let history = if recent.is_empty() { "最近沒有對話框。".to_owned() } else { format!("最近的對話框：\n{}", recent.iter().rev().take(10).cloned().collect::<Vec<_>>().join("\n")) };
    Ok(format!("對話框處理方式：{}\n{history}", mode_text(setting.mode)))
}

/// browser_upload：把本機檔案放進頁面的檔案輸入框（<input type=file>）
pub fn upload(app: &AppHandle, id: u64, args: &Value) -> Result<String, String> {
    let files: Vec<String> = args.get("files").and_then(Value::as_array).map(|files| files.iter().filter_map(Value::as_str).map(str::to_owned).collect()).unwrap_or_default();
    if files.is_empty() {
        return Err("缺少 files（檔案的完整路徑，可以多個）".to_string());
    }
    if let Some(missing) = files.iter().find(|path| !std::path::Path::new(path).is_absolute() || !std::path::Path::new(path).is_file()) {
        return Err(format!("找不到檔案（要給完整路徑，而且要是檔案）：{missing}"));
    }
    let selector = match (args.get("ref").and_then(Value::as_u64), args.get("selector").and_then(Value::as_str)) {
        (Some(reference), _) => format!("[data-pa-ref=\"{reference}\"]"),
        (None, Some(selector)) if !selector.trim().is_empty() => selector.to_owned(),
        _ => "input[type=file]".to_owned(),
    };
    let webview = webview_of(app, id)?;
    let found = cdp(&webview, "Runtime.evaluate", &json!({ "expression": format!("document.querySelector({})", json!(selector)), "returnByValue": false }))?;
    let object_id = found["result"]["objectId"].as_str().ok_or_else(|| format!("找不到符合 {selector} 的檔案輸入框（先用 browser_find 確認）"))?;
    cdp(&webview, "DOM.setFileInputFiles", &json!({ "objectId": object_id, "files": files }))?;
    Ok(format!("已把 {} 個檔案放進 {selector}：{}", files.len(), files.join("、")))
}

/// browser_emulate：模擬手機、平板或指定的視窗大小；reset 還原
pub fn emulate(app: &AppHandle, id: u64, args: &Value) -> Result<String, String> {
    let webview = webview_of(app, id)?;
    if args.get("reset").and_then(Value::as_bool).unwrap_or(false) || args.get("device").and_then(Value::as_str) == Some("desktop") {
        cdp(&webview, "Emulation.clearDeviceMetricsOverride", &json!({}))?;
        cdp(&webview, "Emulation.setTouchEmulationEnabled", &json!({ "enabled": false }))?;
        cdp(&webview, "Emulation.setUserAgentOverride", &json!({ "userAgent": "" }))?;
        return Ok("已還原成一般桌面瀏覽。".to_string());
    }
    let preset = args.get("device").and_then(Value::as_str).map(|name| device_preset(name).ok_or_else(|| format!("device 只能是 iphone、android、ipad、desktop，不是「{name}」"))).transpose()?;
    let dimension = |key: &str, fallback: Option<u32>| -> Result<u32, String> {
        match args.get(key).and_then(Value::as_u64) {
            Some(value) if (1..=MAX_VIEWPORT_PX).contains(&value) => Ok(value as u32),
            Some(value) => Err(format!("{key} 要在 1 到 {MAX_VIEWPORT_PX} 之間，不是 {value}")),
            None => fallback.ok_or_else(|| "要給 device（iphone／android／ipad）或 width 與 height".to_string()),
        }
    };
    let width = dimension("width", preset.as_ref().map(|device| device.width))?;
    let height = dimension("height", preset.as_ref().map(|device| device.height))?;
    let scale = args.get("scale").and_then(Value::as_f64).or(preset.as_ref().map(|device| device.scale)).unwrap_or(1.0);
    let is_mobile = args.get("mobile").and_then(Value::as_bool).unwrap_or(preset.is_some());
    cdp(&webview, "Emulation.setDeviceMetricsOverride", &json!({ "width": width, "height": height, "deviceScaleFactor": scale, "mobile": is_mobile }))?;
    cdp(&webview, "Emulation.setTouchEmulationEnabled", &json!({ "enabled": is_mobile, "maxTouchPoints": 5 }))?;
    if let Some(device) = &preset {
        cdp(&webview, "Emulation.setUserAgentOverride", &json!({ "userAgent": device.user_agent }))?;
    }
    Ok(format!("已模擬 {width}×{height}（縮放 {scale}，{}）。要還原用 reset: true。重新整理後仍然有效。", if is_mobile { "手機模式" } else { "桌面模式" }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn applied(events: &[(&str, Value)]) -> Log {
        let mut log = Log::default();
        events.iter().for_each(|(method, params)| apply_event(&mut log, method, params));
        log
    }

    #[test]
    fn click_is_move_press_release_at_the_same_point() {
        let events = click_events((10.0, 20.0));
        assert_eq!(events.iter().map(|e| e["type"].as_str().unwrap()).collect::<Vec<_>>(), ["mouseMoved", "mousePressed", "mouseReleased"]);
        assert!(events.iter().all(|e| e["x"] == 10.0 && e["y"] == 20.0));
    }

    #[test]
    fn function_keys_f1_to_f12_are_known() {
        assert_eq!(parse_key("F2").unwrap().virtual_key, 113);
        assert_eq!(parse_key("f12").unwrap().virtual_key, 123);
        let press = parse_key("Control+Alt+E").unwrap();
        assert_eq!((press.modifiers, press.code.as_str()), (MODIFIER_CTRL | MODIFIER_ALT, "KeyE"));
    }

    #[test]
    fn console_calls_become_lines() {
        let log = applied(&[
            ("Runtime.consoleAPICalled", json!({ "type": "log", "args": [{ "type": "string", "value": "hello" }, { "type": "number", "value": 3 }] })),
            ("Runtime.consoleAPICalled", json!({ "type": "error", "args": [{ "type": "object", "description": "Error: boom\n  at x" }] })),
        ]);
        assert_eq!(console_text(&log, "all", 50), "[log] hello 3\n[error] Error: boom at x");
        assert_eq!(console_text(&log, "error", 50), "[error] Error: boom at x");
    }

    #[test]
    fn exceptions_and_log_entries_are_recorded() {
        let log = applied(&[
            ("Runtime.exceptionThrown", json!({ "exceptionDetails": { "text": "Uncaught", "exception": { "description": "TypeError: x is undefined" }, "url": "https://a.test/app.js", "lineNumber": 7 } })),
            ("Log.entryAdded", json!({ "entry": { "level": "error", "text": "Failed to load resource: 404", "url": "https://a.test/missing.png" } })),
        ]);
        let text = console_text(&log, "error", 50);
        assert!(text.contains("[exception] TypeError: x is undefined（https://a.test/app.js:7）"));
        assert!(text.contains("[error] Failed to load resource: 404（https://a.test/missing.png）"));
    }

    #[test]
    fn console_keeps_only_the_latest_entries() {
        let mut log = Log::default();
        (0..CONSOLE_CAP + 10).for_each(|n| apply_event(&mut log, "Runtime.consoleAPICalled", &json!({ "type": "log", "args": [{ "value": format!("m{n}") }] })));
        assert_eq!(log.console.len(), CONSOLE_CAP);
        assert_eq!(log.console.front().unwrap().text, "m10");
        assert!(console_text(&log, "all", 5).starts_with("（只列最近 5 則"));
    }

    #[test]
    fn network_requests_collect_response_and_failure() {
        let log = applied(&[
            ("Network.requestWillBeSent", json!({ "requestId": "1", "type": "Document", "request": { "method": "GET", "url": "https://a.test/" } })),
            ("Network.responseReceived", json!({ "requestId": "1", "response": { "status": 200, "mimeType": "text/html" } })),
            ("Network.loadingFinished", json!({ "requestId": "1", "encodedDataLength": 2048.0 })),
            ("Network.requestWillBeSent", json!({ "requestId": "2", "type": "XHR", "request": { "method": "POST", "url": "https://a.test/api" } })),
            ("Network.responseReceived", json!({ "requestId": "2", "response": { "status": 500, "mimeType": "application/json" } })),
            ("Network.requestWillBeSent", json!({ "requestId": "3", "type": "Image", "request": { "method": "GET", "url": "https://cdn.test/x.png" } })),
            ("Network.loadingFailed", json!({ "requestId": "3", "errorText": "net::ERR_BLOCKED_BY_CLIENT" })),
            ("Network.requestWillBeSent", json!({ "requestId": "4", "type": "Script", "request": { "method": "GET", "url": "https://a.test/slow.js" } })),
        ]);
        let all = network_text(&log, "", false, 40);
        assert!(all.contains("GET https://a.test/ [Document] 200 text/html 2.0KB"));
        assert!(all.contains("POST https://a.test/api [XHR] 500 application/json"));
        assert!(all.contains("失敗：net::ERR_BLOCKED_BY_CLIENT"));
        assert!(all.contains("載入中"));
        let failed = network_text(&log, "", true, 40);
        assert_eq!(failed.lines().count(), 2);
        assert_eq!(network_text(&log, "CDN.test", false, 40).lines().count(), 1);
    }

    #[test]
    fn a_redirect_replaces_the_request_with_the_same_id() {
        let log = applied(&[
            ("Network.requestWillBeSent", json!({ "requestId": "1", "request": { "method": "GET", "url": "http://a.test/" } })),
            ("Network.requestWillBeSent", json!({ "requestId": "1", "request": { "method": "GET", "url": "https://a.test/" } })),
        ]);
        assert_eq!(log.network.len(), 1);
        assert_eq!(log.network[0].url, "https://a.test/");
    }

    #[test]
    fn keys_are_parsed_into_dev_tools_events() {
        let enter = parse_key("Enter").unwrap();
        assert_eq!((enter.key.as_str(), enter.virtual_key, enter.text.as_deref()), ("Enter", 13, Some("\r")));
        let select_all = parse_key("Control+a").unwrap();
        assert_eq!((select_all.code.as_str(), select_all.modifiers, select_all.text), ("KeyA", MODIFIER_CTRL, None));
        let shift_a = parse_key("Shift+a").unwrap();
        assert_eq!((shift_a.key.as_str(), shift_a.text.as_deref()), ("A", Some("A")));
        assert_eq!(parse_key("5").unwrap().code, "Digit5");
        assert!(parse_key("Hyper+x").is_err());
        assert!(parse_key("NoSuchKey").is_err());
        assert!(parse_key("").is_err());
    }

    #[test]
    fn a_key_press_is_a_down_and_an_up() {
        let [down, up] = key_events(&parse_key("Escape").unwrap());
        assert_eq!((down["type"].as_str(), up["type"].as_str()), (Some("rawKeyDown"), Some("keyUp")));
        let [typed, _] = key_events(&parse_key("a").unwrap());
        assert_eq!((typed["type"].as_str(), typed["text"].as_str()), (Some("keyDown"), Some("a")));
    }

    #[test]
    fn a_drag_presses_moves_then_releases() {
        let events = drag_events((10.0, 10.0), (110.0, 50.0));
        assert_eq!(events.len() as u32, DRAG_STEPS + 2);
        assert_eq!(events[0]["type"], "mousePressed");
        assert_eq!(events.last().unwrap()["type"], "mouseReleased");
        assert_eq!(events[events.len() - 2]["x"], 110.0);
    }

    #[test]
    fn dialogs_are_only_handled_while_the_agent_is_using_the_browser() {
        use DialogDecision as D;
        use DialogKind::*;
        use DialogMode as M;
        assert_eq!(decide_dialog(M::Auto, Confirm, false), D::Native);
        assert_eq!(decide_dialog(M::Accept, Alert, false), D::Native);
        assert_eq!(decide_dialog(M::Auto, Alert, true), D::Accept);
        assert_eq!(decide_dialog(M::Auto, BeforeUnload, true), D::Accept);
        assert_eq!(decide_dialog(M::Auto, Confirm, true), D::Dismiss);
        assert_eq!(decide_dialog(M::Auto, Prompt, true), D::Dismiss);
        assert_eq!(decide_dialog(M::Accept, Confirm, true), D::Accept);
        assert_eq!(decide_dialog(M::Dismiss, Alert, true), D::Dismiss);
        assert_eq!(decide_dialog(M::Native, Confirm, true), D::Native);
    }

    #[test]
    fn device_presets_and_modes_parse() {
        assert_eq!(device_preset("iphone").unwrap().width, 390);
        assert!(device_preset("fax").is_none());
        assert_eq!(parse_mode("accept"), Ok(DialogMode::Accept));
        assert!(parse_mode("maybe").is_err());
    }
}
