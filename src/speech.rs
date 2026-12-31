//! 語音輸入的辨識引擎（Windows）：在背景開一個無視窗的 Edge，裡面跑一個小網頁（speech-page.html）用 Edge 的 SpeechRecognition 辨識，
//! 結果經過工坊開在 127.0.0.1 的小橋接傳回來，再用 `speech-event` 事件送給前端（speech-native.js 包成跟瀏覽器一樣的介面）。
//! 為什麼繞一圈：內嵌在應用程式裡的 WebView2 連微軟的語音服務會被拒絕（WebSocket 握手回 403，工坊的 SpeechRecognition 只會得到 network 錯誤），
//! 同一台電腦的一般 Edge 就能用（2026-12-25 實測，兩邊的請求標頭、金鑰都一樣，差在服務端對內嵌 WebView2 的判斷）。
//! 離線的 System.Speech、Windows.Media.SpeechRecognition 也試過：前者太不準、後者這台聽得到聲音卻永遠不回結果。
//! Edge 只在要聽的時候開、閒置一陣子就關（常駐成本）；它是工坊的子程序，工坊結束時（工作物件 kill-on-close）會一起結束。
//! 其他平台沒有這個橋接，前端不會裝那一層，指令只回錯誤。

use serde_json::{json, Value};
use tauri::AppHandle;

const SPEECH_EVENT: &str = "speech-event";

/// 開始聽。id 由前端產生（先登記好接收事件，再呼叫這個指令，才不會漏掉第一筆）。回傳時已經真的在聽了
#[tauri::command]
pub async fn speech_start(app: AppHandle, id: u64, language: String) -> Result<(), String> {
    // 第一次要啟動 Edge、等網頁連上來，放到專用執行緒
    tauri::async_runtime::spawn_blocking(move || engine::start(&app, id, &language))
        .await
        .map_err(|e| e.to_string())?
}

/// 停止聽。cancel 為 true 時丟掉還沒送出的結果；false 時把已經說完的話辨識完才結束
#[tauri::command]
pub async fn speech_stop(id: u64, cancel: bool) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || engine::stop(id, cancel))
        .await
        .map_err(|e| e.to_string())?
}

fn emit(app: &AppHandle, payload: Value) {
    use tauri::Emitter;
    let _ = app.emit(SPEECH_EVENT, payload);
}

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, PartialEq)]
struct HttpRequest {
    method: String,
    path: String,
    body: Vec<u8>,
}

/// 讀到完整的一個請求（標頭加上 Content-Length 指定長度的內容）才回 Some；還沒收完回 None
#[cfg_attr(not(windows), allow(dead_code))]
fn parse_request(raw: &[u8]) -> Option<HttpRequest> {
    let header_end = raw.windows(4).position(|window| window == b"\r\n\r\n")?;
    let head = std::str::from_utf8(&raw[..header_end]).ok()?;
    let mut lines = head.split("\r\n");
    let mut request_line = lines.next()?.split(' ');
    let method = request_line.next()?.to_string();
    let path = request_line.next()?.to_string();
    let length = lines
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse::<usize>().ok())
        .unwrap_or(0);
    let body_start = header_end + 4;
    if raw.len() < body_start + length {
        return None;
    }
    Some(HttpRequest { method, path, body: raw[body_start..body_start + length].to_vec() })
}

#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, PartialEq)]
enum Route {
    Page,
    Command,
    Event,
    NotFound,
}

/// 網址第一段是每次執行隨機產生的暗號，不對的一律 404：同一台電腦上別的程式猜不到就沒辦法假造辨識結果
#[cfg_attr(not(windows), allow(dead_code))]
fn route_of(token: &str, method: &str, path: &str) -> Route {
    let path = path.split('?').next().unwrap_or("");
    let Some(rest) = path.strip_prefix(&format!("/{token}/")) else { return Route::NotFound };
    match (method, rest) {
        ("GET", "") => Route::Page,
        ("GET", "cmd") => Route::Command,
        ("POST", "event") => Route::Event,
        _ => Route::NotFound,
    }
}

/// 網頁回報的事件 → 送給前端的事件；started、hello 這類只給橋接自己用的不轉送
#[cfg_attr(not(windows), allow(dead_code))]
fn forward_event(page_event: &Value) -> Option<Value> {
    let id = page_event.get("id")?.as_u64()?;
    let kind = page_event.get("kind")?.as_str()?;
    match kind {
        "interim" | "final" => Some(json!({ "id": id, "kind": kind, "text": page_event.get("text")?.as_str()? })),
        "error" => Some(json!({ "id": id, "kind": "error", "error": page_event.get("error")?.as_str()? })),
        "end" => Some(json!({ "id": id, "kind": "end" })),
        _ => None,
    }
}

#[cfg(windows)]
mod engine {
    use super::{emit, forward_event, parse_request, profile_name, route_of, trim_folder, Route};
    use serde_json::{json, Value};
    use std::collections::VecDeque;
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::os::windows::process::CommandExt;
    use std::path::PathBuf;
    use std::process::{Child, Command, Stdio};
    use std::sync::{mpsc, Arc, Condvar, Mutex, OnceLock};
    use std::time::{Duration, Instant};
    use tauri::AppHandle;

    const PAGE_HTML: &str = include_str!("speech-page.html");
    // 不要為了這個 Edge 跳出視窗
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const FALLBACK_ERROR: &str = "service-not-allowed";
    // 啟動 Edge、載入網頁、連上橋接；第一次建立設定檔會慢一點
    const PAGE_READY_TIMEOUT: Duration = Duration::from_secs(20);
    const SESSION_START_TIMEOUT: Duration = Duration::from_secs(15);
    // 網頁問「有新指令嗎」的等待時間，到了沒有就回空的讓它再問
    const COMMAND_POLL: Duration = Duration::from_secs(20);
    // 沒有人在聽超過這麼久就把 Edge 關掉（常駐成本）
    const EDGE_IDLE: Duration = Duration::from_secs(120);
    const REAPER_INTERVAL: Duration = Duration::from_secs(10);
    const MAX_REQUEST_BYTES: usize = 1 << 20;
    const EDGE_RELATIVE_PATH: &str = r"Microsoft\Edge\Application\msedge.exe";
    // 語音用的 Edge 設定檔正常約 12 MB。以前沒關掉元件更新，Edge 會自己下載幾百 MB 跟語音無關的元件進來：
    // 超過這個大小就整個清掉重建（裡面沒有要留的東西，麥克風授權是啟動參數給的）
    const MAX_PROFILE_BYTES: u64 = 100 << 20;
    // 一份設定檔同時只能給一個 Edge 用，第二個會馬上自己結束（結束代碼 21）。多開的工坊（或開發版）正在聽時就換下一份
    const PROFILE_SLOTS: usize = 4;
    // 等網頁連上來時，多久看一次 Edge 是不是已經自己結束了
    const EXIT_CHECK_INTERVAL: Duration = Duration::from_millis(100);

    #[derive(Default)]
    struct State {
        edge: Option<Child>,
        is_page_ready: bool,
        // 正在等網頁回「開始聽了」的那一次
        pending: Option<(u64, mpsc::Sender<Result<(), String>>)>,
        active: Option<u64>,
        last_used: Option<Instant>,
    }

    struct Bridge {
        app: AppHandle,
        token: String,
        port: u16,
        commands: Mutex<VecDeque<Value>>,
        command_added: Condvar,
        state: Mutex<State>,
        state_changed: Condvar,
        // 啟動 Edge 到網頁連上來為止只讓一個人做：連按兩次時，後面的等前面的開好直接用
        launching: Mutex<()>,
    }

    enum PageWait {
        Ready,
        EdgeExited,
        TimedOut,
    }

    static BRIDGE: OnceLock<Arc<Bridge>> = OnceLock::new();

    fn bridge(app: &AppHandle) -> Result<&'static Arc<Bridge>, String> {
        if let Some(existing) = BRIDGE.get() {
            return Ok(existing);
        }
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("語音橋接開不起來：{e}"))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let mut random = [0u8; 16];
        getrandom::fill(&mut random).map_err(|e| e.to_string())?;
        let token: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
        let created = Arc::new(Bridge { app: app.clone(), token, port, commands: Mutex::default(), command_added: Condvar::new(), state: Mutex::default(), state_changed: Condvar::new(), launching: Mutex::default() });
        // 同時被叫到兩次時只有一個會留下來；另一個的監聽埠沒人用，隨著 listener 離開作用域關掉
        let stored = BRIDGE.get_or_init(|| created.clone());
        if Arc::ptr_eq(stored, &created) {
            let accepting = stored.clone();
            std::thread::spawn(move || accept_loop(&accepting, listener));
            let reaping = stored.clone();
            std::thread::spawn(move || reaper_loop(&reaping));
        }
        Ok(stored)
    }

    fn accept_loop(bridge: &Arc<Bridge>, listener: TcpListener) {
        for stream in listener.incoming().flatten() {
            let bridge = bridge.clone();
            std::thread::spawn(move || handle_connection(&bridge, stream));
        }
    }

    fn respond(mut stream: TcpStream, status: &str, content_type: &str, body: &[u8]) {
        let head = format!("HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n", body.len());
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(body);
    }

    fn handle_connection(bridge: &Arc<Bridge>, mut stream: TcpStream) {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
        let mut raw = Vec::new();
        let mut chunk = [0u8; 4096];
        let request = loop {
            if let Some(request) = parse_request(&raw) {
                break request;
            }
            match stream.read(&mut chunk) {
                Ok(0) | Err(_) => return,
                Ok(count) => raw.extend_from_slice(&chunk[..count]),
            }
            if raw.len() > MAX_REQUEST_BYTES {
                return;
            }
        };
        match route_of(&bridge.token, &request.method, &request.path) {
            Route::Page => respond(stream, "200 OK", "text/html; charset=utf-8", PAGE_HTML.as_bytes()),
            Route::Command => {
                let command = wait_for_command(bridge).unwrap_or_else(|| json!({}));
                respond(stream, "200 OK", "application/json", command.to_string().as_bytes());
            }
            Route::Event => {
                if let Ok(event) = serde_json::from_slice::<Value>(&request.body) {
                    handle_event(bridge, &event);
                }
                respond(stream, "200 OK", "text/plain", b"ok");
            }
            Route::NotFound => respond(stream, "404 Not Found", "text/plain", b"not found"),
        }
    }

    fn wait_for_command(bridge: &Bridge) -> Option<Value> {
        let mut queue = bridge.commands.lock().ok()?;
        if queue.is_empty() {
            queue = bridge.command_added.wait_timeout(queue, COMMAND_POLL).ok()?.0;
        }
        queue.pop_front()
    }

    fn push_command(bridge: &Bridge, command: Value) {
        if let Ok(mut queue) = bridge.commands.lock() {
            queue.push_back(command);
            bridge.command_added.notify_all();
        }
    }

    fn handle_event(bridge: &Bridge, event: &Value) {
        let kind = event.get("kind").and_then(Value::as_str).unwrap_or_default();
        let id = event.get("id").and_then(Value::as_u64);
        let Ok(mut state) = bridge.state.lock() else { return };
        if kind == "hello" {
            // 瀏覽器不支援（Edge 太舊之類）：不算準備好，start 等到逾時會回錯誤
            state.is_page_ready = event.get("isSupported").and_then(Value::as_bool).unwrap_or(false);
            bridge.state_changed.notify_all();
            return;
        }
        let Some(id) = id else { return };
        let is_pending = state.pending.as_ref().is_some_and(|(pending_id, _)| *pending_id == id);
        match kind {
            "started" if is_pending => {
                state.active = Some(id);
                if let Some((_, sender)) = state.pending.take() {
                    let _ = sender.send(Ok(()));
                }
                return;
            }
            // 還沒開始聽就失敗：交給 start 的回傳值，前端不會再收到一次
            "error" if is_pending => {
                let code = event.get("error").and_then(Value::as_str).unwrap_or(FALLBACK_ERROR).to_string();
                if let Some((_, sender)) = state.pending.take() {
                    let _ = sender.send(Err(code));
                }
                return;
            }
            "end" => {
                if is_pending {
                    if let Some((_, sender)) = state.pending.take() {
                        let _ = sender.send(Err(FALLBACK_ERROR.to_string()));
                    }
                    return;
                }
                if state.active == Some(id) {
                    state.active = None;
                }
                state.last_used = Some(Instant::now());
            }
            _ => {}
        }
        drop(state);
        if let Some(forwarded) = forward_event(event) {
            emit(&bridge.app, forwarded);
        }
    }

    fn edge_path() -> Option<PathBuf> {
        ["ProgramFiles(x86)", "ProgramFiles"]
            .iter()
            .filter_map(std::env::var_os)
            .map(|root| PathBuf::from(root).join(EDGE_RELATIVE_PATH))
            .find(|path| path.exists())
    }

    fn profile_dir(slot: usize) -> Option<PathBuf> {
        std::env::var_os("LOCALAPPDATA").map(|root| PathBuf::from(root).join("pixel-agents-app").join(profile_name(slot)))
    }

    fn trim_profile_at(profile: &std::path::Path) {
        // 清不掉（多開的另一個小程式正在用同一個設定檔）就照舊用，下次再試
        match trim_folder(profile, MAX_PROFILE_BYTES) {
            Ok(Some(bytes)) => eprintln!("[speech] 語音用的 Edge 設定檔長到 {} MB，已清掉重建", bytes >> 20),
            Ok(None) => {}
            Err(e) => eprintln!("[speech] 語音用的 Edge 設定檔清不掉：{e}"),
        }
    }

    pub fn trim_profile() {
        (0..PROFILE_SLOTS).filter_map(profile_dir).for_each(|profile| trim_profile_at(&profile));
    }

    // Edge 沒在跑（第一次、被閒置收掉、被使用者關掉）就開一個，並讓網頁重新連上來
    fn ensure_edge(bridge: &Bridge, slot: usize) -> Result<(), String> {
        let mut state = bridge.state.lock().map_err(|e| e.to_string())?;
        let is_running = match state.edge.as_mut() {
            Some(child) => child.try_wait().map(|status| status.is_none()).unwrap_or(false),
            None => false,
        };
        if is_running {
            return Ok(());
        }
        state.edge = None;
        state.is_page_ready = false;
        if let Ok(mut queue) = bridge.commands.lock() {
            queue.clear();
        }
        let Some(edge) = edge_path() else {
            eprintln!("[speech] 找不到 Microsoft Edge，語音輸入需要它");
            return Err(FALLBACK_ERROR.to_string());
        };
        let profile = profile_dir(slot).ok_or_else(|| FALLBACK_ERROR.to_string())?;
        trim_profile_at(&profile);
        // --disable-component-update：不讓 Edge 下載跟語音無關的元件（不關的話設定檔會長到幾百 MB）
        let child = Command::new(edge)
            .args(["--headless=new", "--no-first-run", "--no-default-browser-check", "--disable-extensions", "--disable-sync", "--disable-component-update", "--mute-audio", "--use-fake-ui-for-media-stream"])
            .arg(format!("--user-data-dir={}", profile.display()))
            .arg(format!("http://127.0.0.1:{}/{}/", bridge.port, bridge.token))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| {
                eprintln!("[speech] 啟動 Edge 失敗：{e}");
                FALLBACK_ERROR.to_string()
            })?;
        state.edge = Some(child);
        Ok(())
    }

    fn wait_until_page_ready(bridge: &Bridge) -> Result<PageWait, String> {
        let deadline = Instant::now() + PAGE_READY_TIMEOUT;
        let mut state = bridge.state.lock().map_err(|e| e.to_string())?;
        while !state.is_page_ready {
            // None：reaper_loop 先發現它結束、已經清掉了
            let exit_code = match state.edge.as_mut() {
                Some(child) => child.try_wait().map_err(|e| e.to_string())?.map(|status| status.code()),
                None => Some(None),
            };
            if let Some(code) = exit_code {
                eprintln!("[speech] Edge 還沒載入辨識網頁就結束了（代碼 {code:?}）");
                state.edge = None;
                return Ok(PageWait::EdgeExited);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                eprintln!("[speech] 等 Edge 的辨識網頁連上來逾時");
                // 卡住的要關掉，不然下次會以為它還能用，一直等同一個
                if let Some(mut child) = state.edge.take() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                return Ok(PageWait::TimedOut);
            }
            state = bridge.state_changed.wait_timeout(state, remaining.min(EXIT_CHECK_INTERVAL)).map_err(|e| e.to_string())?.0;
        }
        Ok(PageWait::Ready)
    }

    // 從第一份設定檔開始試，被別人佔用（Edge 馬上結束）就換下一份
    fn open_page(bridge: &Bridge) -> Result<(), String> {
        let _launching = bridge.launching.lock().map_err(|e| e.to_string())?;
        for slot in 0..PROFILE_SLOTS {
            ensure_edge(bridge, slot)?;
            match wait_until_page_ready(bridge)? {
                PageWait::Ready => return Ok(()),
                PageWait::EdgeExited => {}
                PageWait::TimedOut => break,
            }
        }
        Err(FALLBACK_ERROR.to_string())
    }

    pub fn start(app: &AppHandle, id: u64, language: &str) -> Result<(), String> {
        let bridge = bridge(app)?;
        open_page(bridge)?;
        let (sender, receiver) = mpsc::channel();
        {
            let mut state = bridge.state.lock().map_err(|e| e.to_string())?;
            state.pending = Some((id, sender));
            state.last_used = Some(Instant::now());
        }
        push_command(bridge, json!({ "cmd": "start", "id": id, "lang": language }));
        let result = receiver.recv_timeout(SESSION_START_TIMEOUT).unwrap_or_else(|_| Err(FALLBACK_ERROR.to_string()));
        if result.is_err() {
            // 逾時沒等到的話把登記拿掉；已經有結果的（網頁回報失敗）pending 早被清掉了
            if let Ok(mut state) = bridge.state.lock() {
                if state.pending.as_ref().is_some_and(|(pending_id, _)| *pending_id == id) {
                    state.pending = None;
                }
            }
            push_command(bridge, json!({ "cmd": "abort", "id": id }));
        }
        result
    }

    pub fn stop(id: u64, cancel: bool) -> Result<(), String> {
        let Some(bridge) = BRIDGE.get() else { return Ok(()) };
        push_command(bridge, json!({ "cmd": if cancel { "abort" } else { "stop" }, "id": id }));
        Ok(())
    }

    // 閒置就把 Edge 收掉；Edge 在聽的時候被關掉（使用者手動結束、當掉）要讓前端收到結束，不然會一直停在「聆聽中」
    fn reaper_loop(bridge: &Arc<Bridge>) {
        loop {
            std::thread::sleep(REAPER_INTERVAL);
            let Ok(mut state) = bridge.state.lock() else { continue };
            let has_exited = state.edge.as_mut().is_some_and(|child| child.try_wait().map(|status| status.is_some()).unwrap_or(true));
            if has_exited {
                state.edge = None;
                state.is_page_ready = false;
                state.pending = None;
                if let Some(id) = state.active.take() {
                    drop(state);
                    emit(&bridge.app, json!({ "id": id, "kind": "end" }));
                }
                continue;
            }
            let is_idle = state.active.is_none() && state.pending.is_none() && state.last_used.is_some_and(|at| at.elapsed() > EDGE_IDLE);
            if is_idle {
                if let Some(mut child) = state.edge.take() {
                    let _ = child.kill();
                    let _ = child.wait();
                }
                state.is_page_ready = false;
            }
        }
    }
}

#[cfg(not(windows))]
mod engine {
    use tauri::AppHandle;

    pub fn start(_app: &AppHandle, _id: u64, _language: &str) -> Result<(), String> {
        Err("service-not-allowed".to_string())
    }

    pub fn stop(_id: u64, _cancel: bool) -> Result<(), String> {
        Ok(())
    }

    pub fn trim_profile() {}
}

/// 啟動時清掉長太大的語音設定檔：只在開語音時清的話，不用語音的人那幾百 MB 會一直留著。要掃資料夾，放背景執行緒呼叫。
pub fn trim_profile() {
    engine::trim_profile();
}

/// 第幾份語音設定檔的資料夾名稱；第一份沿用原本的名字
#[cfg_attr(not(windows), allow(dead_code))]
fn profile_name(slot: usize) -> String {
    if slot == 0 {
        return "speech-edge".to_string();
    }
    format!("speech-edge-{}", slot + 1)
}

/// 資料夾超過上限就整個刪掉，回傳刪掉前的大小；沒超過（或不存在）回 None。
#[cfg_attr(not(windows), allow(dead_code))]
fn trim_folder(dir: &std::path::Path, max_bytes: u64) -> std::io::Result<Option<u64>> {
    let bytes = folder_bytes(dir);
    if bytes <= max_bytes {
        return Ok(None);
    }
    std::fs::remove_dir_all(dir).map(|()| Some(bytes))
}

/// 資料夾裡所有檔案加起來多大（讀不到的當 0）。啟動時與要開語音用的 Edge 時各量一次
#[cfg_attr(not(windows), allow(dead_code))]
fn folder_bytes(dir: &std::path::Path) -> u64 {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => folder_bytes(&entry.path()),
            Ok(_) => entry.metadata().map_or(0, |meta| meta.len()),
            Err(_) => 0,
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 資料夾大小包含子資料夾() {
        let root = std::env::temp_dir().join(format!("pa-speech-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("a/b")).unwrap();
        std::fs::write(root.join("top.bin"), [0u8; 10]).unwrap();
        std::fs::write(root.join("a/b/deep.bin"), [0u8; 32]).unwrap();
        assert_eq!(folder_bytes(&root), 42);
        assert_eq!(folder_bytes(&root.join("missing")), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn 第一份設定檔沿用原本的名字() {
        assert_eq!(profile_name(0), "speech-edge");
        assert_eq!(profile_name(1), "speech-edge-2");
    }

    #[test]
    fn 超過上限的資料夾才刪掉() {
        let root = std::env::temp_dir().join(format!("pa-speech-trim-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("a.bin"), [0u8; 32]).unwrap();
        assert_eq!(trim_folder(&root, 32).unwrap(), None);
        assert!(root.exists());
        assert_eq!(trim_folder(&root, 31).unwrap(), Some(32));
        assert!(!root.exists());
        assert_eq!(trim_folder(&root, 31).unwrap(), None);
    }

    #[test]
    fn 完整的請求才解析得出來() {
        let raw = b"POST /abc/event HTTP/1.1\r\nHost: x\r\nContent-Length: 5\r\n\r\nhello";
        assert_eq!(parse_request(raw), Some(HttpRequest { method: "POST".into(), path: "/abc/event".into(), body: b"hello".to_vec() }));
        assert_eq!(parse_request(b"GET /abc/cmd HTTP/1.1\r\nHost: x\r\n\r\n").map(|r| r.body), Some(vec![]));
    }

    #[test]
    fn 還沒收完的請求回_none() {
        assert_eq!(parse_request(b"POST /a/event HTTP/1.1\r\nContent-Le"), None);
        assert_eq!(parse_request(b"POST /a/event HTTP/1.1\r\nContent-Length: 5\r\n\r\nhel"), None);
    }

    #[test]
    fn 內容長度的欄位名稱不分大小寫() {
        let raw = b"POST /a/event HTTP/1.1\r\ncontent-length: 2\r\n\r\nok";
        assert_eq!(parse_request(raw).map(|r| r.body), Some(b"ok".to_vec()));
    }

    #[test]
    fn 暗號不對一律_404() {
        assert_eq!(route_of("secret", "GET", "/secret/"), Route::Page);
        assert_eq!(route_of("secret", "GET", "/secret/cmd?x=1"), Route::Command);
        assert_eq!(route_of("secret", "POST", "/secret/event"), Route::Event);
        assert_eq!(route_of("secret", "GET", "/wrong/"), Route::NotFound);
        assert_eq!(route_of("secret", "GET", "/"), Route::NotFound);
        assert_eq!(route_of("secret", "POST", "/secret/cmd"), Route::NotFound);
    }

    #[test]
    fn 暫時與完成的結果轉成前端事件() {
        assert_eq!(forward_event(&json!({ "id": 3, "kind": "interim", "text": "你好" })), Some(json!({ "id": 3, "kind": "interim", "text": "你好" })));
        assert_eq!(forward_event(&json!({ "id": 3, "kind": "final", "text": "你好嗎" })), Some(json!({ "id": 3, "kind": "final", "text": "你好嗎" })));
    }

    #[test]
    fn 錯誤與結束轉成前端事件() {
        assert_eq!(forward_event(&json!({ "id": 3, "kind": "error", "error": "network" })), Some(json!({ "id": 3, "kind": "error", "error": "network" })));
        assert_eq!(forward_event(&json!({ "id": 3, "kind": "end" })), Some(json!({ "id": 3, "kind": "end" })));
    }

    #[test]
    fn 橋接自己用的事件與缺欄位的不轉送() {
        assert_eq!(forward_event(&json!({ "id": 3, "kind": "started" })), None);
        assert_eq!(forward_event(&json!({ "kind": "hello" })), None);
        assert_eq!(forward_event(&json!({ "id": 3, "kind": "interim" })), None);
    }
}
