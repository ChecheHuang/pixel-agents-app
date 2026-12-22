//! 內建瀏覽器錄影（目前只有 Windows）：用 WebView2 的 DevTools 協定 Page.startScreencast 收「目前分頁」的畫面（JPEG），
//! 收到一張就存進暫存資料夾並記下時間；停止時用 ffmpeg 依時間合成 MP4，存到「下載」資料夾。
//! 只錄網頁本身：小程式視窗被擋住、瀏覽器在背景操作都錄得到，也不會錄到網頁以外的畫面。
//! 畫面沒變時 WebView2 不送新畫面，所以每張圖要停多久用「到下一張的時間」算（ffmpeg concat 的 duration）。
//! ffmpeg：系統有裝就用；沒有就在第一次錄影時下載到小程式資料夾（開始錄就先在背景下載，停止時多半已經好了）。

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

use serde_json::json;
use tauri::{AppHandle, Manager, Webview, Wry};

/// 忘了停也不會一直錄下去
pub const MAX_DURATION: Duration = Duration::from_secs(30 * 60);
// 跟 ffmpeg 讀圖片的預設一格長度（1/25 秒）一樣，每張圖的停留時間剛好是整數格
const OUTPUT_FPS: u32 = 25;
const MAX_WIDTH: u32 = 1920;
const MAX_HEIGHT: u32 = 1080;
const JPEG_QUALITY: u32 = 80;
const FFMPEG_DIR: &str = "ffmpeg";
// ffmpeg 官網列的 Windows 版本來源之一（gyan.dev，只含常用編碼器的精簡版，約 120MB）。
// 固定版本＋SHA-256（見 verified_download.rs）；升級時網址與雜湊一起改，雜湊在 GyanD/codexffmpeg 的 release assets 有列
#[cfg(windows)]
const FFMPEG_DOWNLOAD: crate::verified_download::PinnedDownload = crate::verified_download::PinnedDownload {
    url: "https://github.com/GyanD/codexffmpeg/releases/download/9.1/ffmpeg-9.1-essentials_build.zip",
    sha256: "b9bbbb3acece000cbeec994f856649354e52c773807841e78908374b24d658fd",
};
const START_TIMEOUT: Duration = Duration::from_secs(5);
// 錄影快捷鍵 F9 的虛擬鍵碼
#[cfg(windows)]
const VK_F9: u32 = 0x78;
const VK_F1: u32 = 0x70;
#[cfg(windows)]
const VK_H: u32 = 0x48;
#[cfg(windows)]
const VK_T: u32 = 0x54;

enum Message {
    Frame { data: String, at: Duration },
    Stop,
}

struct Recording {
    seq: u64,
    started: Instant,
    dir: PathBuf,
    // 目前在錄的分頁（webview label）；切分頁時換過去
    label: String,
    sender: mpsc::Sender<Message>,
    writer: thread::JoinHandle<Vec<Duration>>,
    // 系統音效與麥克風（recording_audio.rs）；都關掉或開不起來就是 None，影片照錄
    #[cfg(windows)]
    audio: Option<crate::recording_audio::AudioRecorder>,
}

static RECORDINGS: Mutex<Option<HashMap<u64, Recording>>> = Mutex::new(None);
static NEXT_SEQ: AtomicU64 = AtomicU64::new(1);
// 錄好的影片：提示上的「在資料夾中顯示」只收這些路徑
static SAVED: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
// ffmpeg 一次只讓一條執行緒去找／下載
static FFMPEG: Mutex<Option<PathBuf>> = Mutex::new(None);

fn with_recordings<T>(f: impl FnOnce(&mut HashMap<u64, Recording>) -> T) -> Option<T> {
    RECORDINGS.lock().ok().map(|mut guard| f(guard.get_or_insert_with(HashMap::new)))
}

// ---- Calculations ----

/// 把收到的畫面對齊到影片的每一格：每格用「那個時間點最新的一張」，連續同一張合併成 (圖片編號, 格數)。
/// ffmpeg 讀圖片時每張至少算一格（1/25 秒），畫面一秒來幾十張時不先合併，影片會比實際錄的長
fn to_slots(frames: &[Duration], end: Duration) -> Vec<(usize, u32)> {
    let total = (end.as_secs_f64() * OUTPUT_FPS as f64).ceil().max(1.0) as u32;
    let latest_at = |slot: u32| {
        let time = Duration::from_secs_f64(slot as f64 / OUTPUT_FPS as f64);
        frames.iter().rposition(|at| *at <= time).unwrap_or(0)
    };
    (0..total).map(latest_at).fold(Vec::new(), |mut runs: Vec<(usize, u32)>, index| {
        match runs.last_mut() {
            Some((last, count)) if *last == index => *count += 1,
            _ => runs.push((index, 1)),
        }
        runs
    })
}

/// ffmpeg concat 清單：每張圖停留「格數 ÷ 每秒格數」秒。最後一張再列一次：舊版 ffmpeg 要這樣最後一張的 duration 才生效，
/// 新版則會多算一段，所以合成時另外用 -t 切在錄影長度（見 ffmpeg_args）
fn concat_list(frames: &[Duration], end: Duration) -> String {
    let name = |index: usize| format!("file 'frame_{index:06}.jpg'");
    let runs = to_slots(frames, end);
    let lines: Vec<String> = runs
        .iter()
        .map(|(index, count)| format!("{}\nduration {:.4}", name(*index), *count as f64 / OUTPUT_FPS as f64))
        .collect();
    let last = runs.last().map(|(index, _)| name(*index)).unwrap_or_default();
    format!("{}\n{last}\n", lines.join("\n"))
}

/// JPEG 的寬高（讀 SOF 區段）；影片尺寸用第一張圖的，之後的圖大小不同就縮放補邊
fn jpeg_size(bytes: &[u8]) -> Option<(u32, u32)> {
    // SOF0～SOF15，但 C4（DHT）、C8（JPG）、CC（DAC）不是
    let is_frame_header = |marker: u8| (0xC0..=0xCF).contains(&marker) && ![0xC4, 0xC8, 0xCC].contains(&marker);
    let read_u16 = |at: usize| Some(u16::from_be_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]) as usize);
    let mut at = 2;
    while at + 4 <= bytes.len() {
        if bytes[at] != 0xFF {
            return None;
        }
        let marker = bytes[at + 1];
        let length = read_u16(at + 2)?;
        if is_frame_header(marker) {
            let height = read_u16(at + 5)? as u32;
            let width = read_u16(at + 7)? as u32;
            return Some((width, height));
        }
        at += 2 + length;
    }
    None
}

/// H.264（yuv420p）的寬高要是偶數
fn even(n: u32) -> u32 {
    (n.max(2) / 2) * 2
}

// 錄到的聲音統一成這個取樣率再混（系統音效與麥克風常常不一樣）
const AUDIO_RATE: u32 = 48_000;

struct FfmpegJob<'a> {
    list: &'a Path,
    output: &'a Path,
    size: (u32, u32),
    length: Duration,
    // 0～2 個 WAV（系統音效、麥克風）；有的話混成一條聲音
    audio: &'a [PathBuf],
}

/// 聲音的濾鏡：每條先統一取樣率，兩條以上用 amix 疊在一起（不自動降音量）
fn audio_filter(count: usize) -> String {
    let inputs: String = (1..=count).map(|index| format!("[{index}:a]aresample={AUDIO_RATE}[a{index}];")).collect();
    let labels: String = (1..=count).map(|index| format!("[a{index}]")).collect();
    format!("{inputs}{labels}amix=inputs={count}:duration=longest:normalize=0[a]")
}

fn ffmpeg_args(FfmpegJob { list, output, size, length, audio }: FfmpegJob) -> Vec<String> {
    let length = format!("{:.3}", length.as_secs_f64());
    let (width, height) = (even(size.0), even(size.1));
    let filter = format!(
        "fps={OUTPUT_FPS},scale={width}:{height}:force_original_aspect_ratio=decrease,pad={width}:{height}:(ow-iw)/2:(oh-ih)/2,format=yuv420p"
    );
    let head = ["-y", "-loglevel", "error", "-f", "concat", "-safe", "0", "-i", &list.to_string_lossy()].map(str::to_string);
    let audio_inputs = audio.iter().flat_map(|path| ["-i".to_string(), path.to_string_lossy().to_string()]);
    // 有聲音時畫面與聲音的濾鏡都放進 filter_complex（-vf 不能跟 -filter_complex 一起用）
    let filters: Vec<String> = if audio.is_empty() {
        ["-vf", &filter].map(str::to_string).to_vec()
    } else {
        let graph = format!("[0:v]{filter}[v];{}", audio_filter(audio.len()));
        ["-filter_complex", &graph, "-map", "[v]", "-map", "[a]", "-c:a", "aac", "-b:a", "160k"].map(str::to_string).to_vec()
    };
    let tail = ["-t", &length, "-c:v", "libx264", "-preset", "veryfast", "-crf", "23", "-movflags", "+faststart", &output.to_string_lossy()].map(str::to_string);
    head.into_iter().chain(audio_inputs).chain(filters).chain(tail).collect()
}

/// 例：瀏覽器錄影_2026-12-10_20-15-03.mp4
fn output_name((year, month, day, hour, minute, second): (u16, u16, u16, u16, u16, u16)) -> String {
    format!("瀏覽器錄影_{year:04}-{month:02}-{day:02}_{hour:02}-{minute:02}-{second:02}.mp4")
}

fn format_length(length: Duration) -> String {
    let seconds = length.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

// ---- Actions ----

#[cfg(windows)]
fn local_time() -> (u16, u16, u16, u16, u16, u16) {
    let now = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    (now.wYear, now.wMonth, now.wDay, now.wHour, now.wMinute, now.wSecond)
}

#[cfg(windows)]
fn hidden(command: &mut std::process::Command) -> &mut std::process::Command {
    std::os::windows::process::CommandExt::creation_flags(command, 0x0800_0000)
}

fn app_ffmpeg() -> Option<PathBuf> {
    Some(crate::platform::app_dir()?.join(FFMPEG_DIR).join("ffmpeg.exe"))
}

/// 系統或小程式資料夾裡已經有 ffmpeg（不用下載）
#[cfg(windows)]
fn has_ffmpeg() -> bool {
    FFMPEG.lock().is_ok_and(|cached| cached.is_some())
        || app_ffmpeg().is_some_and(|path| path.is_file())
        || hidden(std::process::Command::new("ffmpeg").arg("-version")).output().is_ok_and(|o| o.status.success())
}

/// 找 ffmpeg：系統的 → 小程式資料夾裡的 → 下載
#[cfg(windows)]
fn ffmpeg() -> Result<PathBuf, String> {
    let mut cached = FFMPEG.lock().map_err(|_| "ffmpeg 狀態壞了".to_string())?;
    if let Some(path) = cached.as_ref() {
        return Ok(path.clone());
    }
    let works = |program: &Path| hidden(std::process::Command::new(program).arg("-version")).output().is_ok_and(|o| o.status.success());
    let system = PathBuf::from("ffmpeg");
    let local = app_ffmpeg().ok_or("找不到小程式資料夾")?;
    let found = if works(&system) {
        system
    } else if local.is_file() {
        local
    } else {
        download_ffmpeg(&local)?;
        local
    };
    *cached = Some(found.clone());
    Ok(found)
}

/// 用 Windows 內建的 curl 與 tar 下載、解壓（不用多帶套件）
#[cfg(windows)]
fn download_ffmpeg(target: &Path) -> Result<(), String> {
    let dir = target.parent().ok_or("ffmpeg 路徑不對")?;
    let work = dir.with_extension("download");
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).map_err(|e| e.to_string())?;
    let zip = work.join("ffmpeg.zip");
    let run = |command: &mut std::process::Command, what: &str| -> Result<(), String> {
        let output = hidden(command).output().map_err(|e| format!("{what}失敗：{e}"))?;
        if output.status.success() {
            return Ok(());
        }
        Err(format!("{what}失敗：{}", String::from_utf8_lossy(&output.stderr).trim()))
    };
    // 解壓前先驗：雜湊不符的壓縮檔不交給 tar 處理
    crate::verified_download::download(crate::verified_download::DownloadTo { pinned: &FFMPEG_DOWNLOAD, destination: &zip }).map_err(|e| format!("ffmpeg：{e}"))?;
    run(std::process::Command::new("tar.exe").arg("-xf").arg(&zip).arg("-C").arg(&work), "解壓 ffmpeg ")?;
    // 壓縮檔裡是 ffmpeg-<版本>-essentials_build/bin/ffmpeg.exe
    let extracted = std::fs::read_dir(&work)
        .map_err(|e| e.to_string())?
        .filter_map(|entry| Some(entry.ok()?.path().join("bin").join("ffmpeg.exe")))
        .find(|path| path.is_file())
        .ok_or("下載的 ffmpeg 裡找不到 ffmpeg.exe")?;
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    std::fs::rename(&extracted, target).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&work);
    Ok(())
}

/// 主畫面與彈出視窗的工具列：錄影狀態（按鈕變紅、計時）與完成提示
fn notify_page(app: &AppHandle, script: String) {
    crate::browser::eval_everywhere(app, &script);
}

fn notify_state(app: &AppHandle, id: u64, state: &str, elapsed: Duration) {
    let payload = json!({ "id": id, "state": state, "elapsedMs": elapsed.as_millis() as u64 });
    notify_page(app, format!("window.__paRecordingChanged?.({payload})"));
}

/// 收畫面的執行緒：解 base64、存檔、記時間；收到 Stop 就回傳每張圖的時間
fn spawn_writer(dir: PathBuf, receiver: mpsc::Receiver<Message>) -> thread::JoinHandle<Vec<Duration>> {
    use base64::Engine;
    thread::spawn(move || {
        let mut frames = Vec::new();
        while let Ok(Message::Frame { data, at }) = receiver.recv() {
            let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(data) else { continue };
            if std::fs::write(dir.join(format!("frame_{:06}.jpg", frames.len())), bytes).is_ok() {
                frames.push(at);
            }
        }
        frames
    })
}

#[cfg(windows)]
thread_local! {
    // 每個在錄的分頁（label）註冊的事件；只在主執行緒（with_webview 的回呼）裡用
    static HANDLERS: std::cell::RefCell<HashMap<String, (webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2DevToolsProtocolEventReceiver, i64)>> =
        std::cell::RefCell::new(HashMap::new());
}

#[cfg(windows)]
fn call_devtools(core: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2, method: &str, params: serde_json::Value) {
    use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
    let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(|_, _| Ok(())));
    let method = windows_core::HSTRING::from(method);
    let params = windows_core::HSTRING::from(params.to_string());
    let _ = unsafe { core.CallDevToolsProtocolMethod(&method, &params, &done) };
}

/// 開始收某個分頁的畫面（在主執行緒做；結果用 reply 送回）
#[cfg(windows)]
fn attach(webview: &Webview<Wry>, sender: mpsc::Sender<Message>, started: Instant, reply: Option<mpsc::Sender<Result<(), String>>>) -> Result<(), String> {
    use webview2_com::{take_pwstr, DevToolsProtocolEventReceivedEventHandler};
    let label = webview.label().to_string();
    webview
        .with_webview(move |platform| {
            let result = (|| -> Result<(), String> {
                let core = unsafe { platform.controller().CoreWebView2() }.map_err(|e| e.to_string())?;
                let receiver = unsafe { core.GetDevToolsProtocolEventReceiver(&windows_core::HSTRING::from("Page.screencastFrame")) }
                    .map_err(|e| e.to_string())?;
                let acker = core.clone();
                let handler = DevToolsProtocolEventReceivedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let mut raw = windows_core::PWSTR::null();
                    unsafe { args.ParameterObjectAsJson(&mut raw)? };
                    let Ok(frame) = serde_json::from_str::<serde_json::Value>(&take_pwstr(raw)) else { return Ok(()) };
                    // 不回 ack，WebView2 就不送下一張
                    if let Some(session) = frame["sessionId"].as_u64() {
                        call_devtools(&acker, "Page.screencastFrameAck", json!({ "sessionId": session }));
                    }
                    if let Some(data) = frame["data"].as_str() {
                        let _ = sender.send(Message::Frame { data: data.to_string(), at: started.elapsed() });
                    }
                    Ok(())
                }));
                let mut token = 0i64;
                unsafe { receiver.add_DevToolsProtocolEventReceived(&handler, &mut token) }.map_err(|e| e.to_string())?;
                HANDLERS.with(|handlers| handlers.borrow_mut().insert(label.clone(), (receiver, token)));
                call_devtools(
                    &core,
                    "Page.startScreencast",
                    json!({ "format": "jpeg", "quality": JPEG_QUALITY, "maxWidth": MAX_WIDTH, "maxHeight": MAX_HEIGHT, "everyNthFrame": 1 }),
                );
                Ok(())
            })();
            if let Some(reply) = reply {
                let _ = reply.send(result);
            }
        })
        .map_err(|e| e.to_string())
}

/// 停止收某個分頁的畫面；分頁已經關掉就什麼都不用做
#[cfg(windows)]
fn detach(app: &AppHandle, label: &str) {
    let Some(webview) = app.get_webview(label) else { return };
    let label = label.to_string();
    let _ = webview.with_webview(move |platform| {
        if let Ok(core) = unsafe { platform.controller().CoreWebView2() } {
            call_devtools(&core, "Page.stopScreencast", json!({}));
        }
        if let Some((receiver, token)) = HANDLERS.with(|handlers| handlers.borrow_mut().remove(&label)) {
            let _ = unsafe { receiver.remove_DevToolsProtocolEventReceived(token) };
        }
    });
}

/// 焦點在網頁裡時按鍵不會到工具列：用 WebView2 的快速鍵事件攔 F9（開始／停止錄影）與 F1（截圖標註），
/// 轉給瀏覽器視窗的工具列（dist/browser-window.html 的 __paRecordHotkey、__paAnnotateHotkey）處理
#[cfg(windows)]
pub fn listen_hotkey(webview: &Webview<Wry>) {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VIRTUAL_KEY, VK_CONTROL, VK_SHIFT};
    use webview2_com::{
        AcceleratorKeyPressedEventHandler,
        Microsoft::Web::WebView2::Win32::{COREWEBVIEW2_KEY_EVENT_KIND, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN, COREWEBVIEW2_PHYSICAL_KEY_STATUS},
    };
    let app = webview.app_handle().clone();
    // 哪個瀏覽器按的：主畫面與彈出視窗各自只處理自己在看的那一個
    let id = crate::browser::browser_id_of(webview.label()).map_or("null".to_string(), |id| id.to_string());
    let _ = webview.with_webview(move |platform| {
        let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
            let mut key = 0u32;
            unsafe {
                args.KeyEventKind(&mut kind)?;
                args.VirtualKey(&mut key)?;
            }
            // Ctrl+H：瀏覽紀錄；Ctrl+Shift+T：重開最後關掉的分頁（跟 Chrome 一樣，交給工具列處理，見 dist/browser-window.html）
            let is_down = |vk: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(vk.0)) } < 0;
            let (is_ctrl, is_shift) = (is_down(VK_CONTROL), is_down(VK_SHIFT));
            let handler_name = match key {
                VK_F9 => "__paRecordHotkey",
                VK_F1 => "__paAnnotateHotkey",
                VK_H if is_ctrl && !is_shift => "__paHistoryHotkey",
                VK_T if is_ctrl && is_shift => "__paReopenHotkey",
                _ => return Ok(()),
            };
            if kind != COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN {
                return Ok(());
            }
            let mut status = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
            unsafe {
                args.SetHandled(true)?;
                args.PhysicalKeyStatus(&mut status)?;
            }
            // 按住不放的連發不算
            if !status.WasKeyDown.as_bool() {
                notify_page(&app, format!("window.{handler_name}?.({id})"));
            }
            Ok(())
        }));
        let mut token = 0i64;
        let _ = unsafe { platform.controller().add_AcceleratorKeyPressed(&handler, &mut token) };
    });
}

#[cfg(not(windows))]
pub fn listen_hotkey(_webview: &Webview<Wry>) {}

pub fn is_recording(id: u64) -> bool {
    with_recordings(|recordings| recordings.contains_key(&id)).unwrap_or(false)
}

/// 開始錄某個瀏覽器（從它的目前分頁開始；不能在主執行緒呼叫，會等主執行緒回覆）
#[cfg(windows)]
pub fn start(app: &AppHandle, id: u64, webview: &Webview<Wry>) -> Result<String, String> {
    if is_recording(id) {
        return Ok(format!("瀏覽器 {id} 已經在錄影了。"));
    }
    let seq = NEXT_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("pixel-agents-recording-{id}-{seq}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(|e| format!("開不了暫存資料夾：{e}"))?;
    let (sender, receiver) = mpsc::channel();
    let writer = spawn_writer(dir.clone(), receiver);
    let started = Instant::now();
    let (reply, replied) = mpsc::channel();
    let attached = attach(webview, sender.clone(), started, Some(reply))
        .and_then(|()| replied.recv_timeout(START_TIMEOUT).map_err(|_| "開始錄影逾時".to_string())?);
    if let Err(error) = attached {
        let _ = sender.send(Message::Stop);
        let _ = writer.join();
        let _ = std::fs::remove_dir_all(&dir);
        return Err(format!("開始錄影失敗：{error}"));
    }
    let label = webview.label().to_string();
    let audio = crate::recording_audio::start(crate::recording_audio::StartAudio { dir: dir.clone(), started, settings: crate::recording_audio::read_settings() });
    with_recordings(|recordings| recordings.insert(id, Recording { seq, started, dir, label, sender, writer, audio }));
    notify_state(app, id, "recording", Duration::ZERO);
    // 先在背景把 ffmpeg 準備好，停止時就不用等下載
    thread::spawn(|| {
        let _ = ffmpeg();
    });
    // 忘了停：時間到自動停（同一次錄影才停，中間停過又重錄的不算）
    let app = app.clone();
    thread::spawn(move || {
        thread::sleep(MAX_DURATION);
        let is_same = with_recordings(|recordings| recordings.get(&id).is_some_and(|r| r.seq == seq)).unwrap_or(false);
        if is_same {
            let _ = stop(&app, id);
        }
    });
    let ffmpeg_note = if has_ffmpeg() { "" } else { "（第一次錄影：會在背景下載 ffmpeg 約 100MB，用來合成影片）" };
    Ok(format!(
        "開始錄影瀏覽器 {id}（錄它目前的分頁，切分頁會跟著換；只錄網頁內容）{ffmpeg_note}。做完用 browser_record_stop 停止並取得影片路徑；最長 {} 分鐘會自動停。",
        MAX_DURATION.as_secs() / 60
    ))
}

#[cfg(not(windows))]
pub fn start(_app: &AppHandle, _id: u64, _webview: &Webview<Wry>) -> Result<String, String> {
    Err("錄影目前只有 Windows 版支援".to_string())
}

/// 分頁換了（切換、關掉目前分頁）：錄影跟著換到新的目前分頁。可能在主執行緒被呼叫，所以不等結果
#[cfg(windows)]
pub fn follow(app: &AppHandle, id: u64, webview: Option<Webview<Wry>>) {
    let Some(webview) = webview else { return };
    let switched = with_recordings(|recordings| {
        let recording = recordings.get_mut(&id)?;
        if recording.label == webview.label() {
            return None;
        }
        let previous = std::mem::replace(&mut recording.label, webview.label().to_string());
        Some((previous, recording.sender.clone(), recording.started))
    })
    .flatten();
    if let Some((previous, sender, started)) = switched {
        detach(app, &previous);
        let _ = attach(&webview, sender, started, None);
    }
}

#[cfg(not(windows))]
pub fn follow(_app: &AppHandle, _id: u64, _webview: Option<Webview<Wry>>) {}

/// 停止並合成 MP4，回傳說明（含路徑）。合成要一點時間，不能在主執行緒呼叫
#[cfg(windows)]
pub fn stop(app: &AppHandle, id: u64) -> Result<String, String> {
    let recording = with_recordings(|recordings| recordings.remove(&id)).flatten().ok_or(format!("瀏覽器 {id} 沒有在錄影"))?;
    let length = recording.started.elapsed();
    detach(app, &recording.label);
    notify_state(app, id, "saving", length);
    let _ = recording.sender.send(Message::Stop);
    let frames = recording.writer.join().unwrap_or_default();
    let audio = recording.audio.map(crate::recording_audio::AudioRecorder::finish).unwrap_or_default();
    let result = save(app, Saved { dir: &recording.dir, frames: &frames, length, audio: &audio });
    notify_state(app, id, "idle", Duration::ZERO);
    let payload = match &result {
        Ok(path) => json!({ "path": path.to_string_lossy(), "success": true, "kind": "recording" }),
        Err(error) => json!({ "path": "", "success": false, "kind": "recording", "error": error }),
    };
    notify_page(app, format!("window.__paDownloadNotice?.({payload})"));
    match result {
        Ok(path) => {
            let _ = std::fs::remove_dir_all(&recording.dir);
            Ok(format!("已存錄影（{}）：{}", format_length(length), path.to_string_lossy()))
        }
        // 合成失敗時留著畫面，訊息裡給位置
        Err(error) => Err(format!("{error}（錄到的畫面還在 {}）", recording.dir.to_string_lossy())),
    }
}

#[cfg(not(windows))]
pub fn stop(_app: &AppHandle, _id: u64) -> Result<String, String> {
    Err("錄影目前只有 Windows 版支援".to_string())
}

#[cfg(windows)]
struct Saved<'a> {
    dir: &'a Path,
    frames: &'a [Duration],
    length: Duration,
    audio: &'a [PathBuf],
}

#[cfg(windows)]
fn save(app: &AppHandle, Saved { dir, frames, length, audio }: Saved) -> Result<PathBuf, String> {
    if frames.is_empty() {
        return Err("沒有錄到畫面（瀏覽器可能藏起來了）".to_string());
    }
    let first = std::fs::read(dir.join("frame_000000.jpg")).map_err(|e| e.to_string())?;
    let size = jpeg_size(&first).ok_or("讀不到畫面大小")?;
    let list = dir.join("frames.txt");
    std::fs::write(&list, concat_list(frames, length)).map_err(|e| e.to_string())?;
    let downloads = app.path().download_dir().map_err(|e| format!("找不到「下載」資料夾：{e}"))?;
    let output = crate::downloads::unique_path(&downloads.join(output_name(local_time())), Path::exists);
    let program = ffmpeg()?;
    let result = hidden(std::process::Command::new(program).args(ffmpeg_args(FfmpegJob { list: &list, output: &output, size, length, audio })))
        .output()
        .map_err(|e| format!("執行 ffmpeg 失敗：{e}"))?;
    if !result.status.success() {
        return Err(format!("合成影片失敗：{}", String::from_utf8_lossy(&result.stderr).trim()));
    }
    if let Ok(mut saved) = SAVED.lock() {
        saved.push(output.clone());
    }
    Ok(output)
}

/// 瀏覽器整個關掉：還在錄就停下來存檔（在背景做，不擋關閉）
pub fn stop_in_background(app: &AppHandle, id: u64) {
    if !is_recording(id) {
        return;
    }
    let app = app.clone();
    thread::spawn(move || {
        let _ = stop(&app, id);
    });
}

pub fn is_saved(path: &str) -> bool {
    SAVED.lock().map(|saved| saved.iter().any(|p| p.to_string_lossy() == path)).unwrap_or(false)
}

/// Claude 點擊時在網頁上畫一個圈，錄下來看得出點了哪裡（只在錄影時）
pub fn click_marker_script(reference: u64) -> String {
    format!(
        "const el = document.querySelector('[data-pa-ref=\"{reference}\"]'); if (!el) return 'none'; \
         el.scrollIntoView({{ block: 'center' }}); const r = el.getBoundingClientRect(); const ring = document.createElement('div'); \
         Object.assign(ring.style, {{ position: 'fixed', left: (r.left + r.width / 2 - 20) + 'px', top: (r.top + r.height / 2 - 20) + 'px', \
           width: '40px', height: '40px', borderRadius: '50%', border: '4px solid #ff3b30', boxShadow: '0 0 0 6px rgba(255,59,48,.35)', \
           boxSizing: 'border-box', zIndex: '2147483647', pointerEvents: 'none', transition: 'transform .7s ease-out, opacity .7s ease-out' }}); \
         document.documentElement.append(ring); \
         setTimeout(() => {{ ring.style.transform = 'scale(1.8)'; ring.style.opacity = '0'; }}, 250); setTimeout(() => ring.remove(), 1000); \
         return 'ok';"
    )
}

/// 按鈕開始錄影前的倒數：在網頁正中央畫大數字；count 是 0 就拿掉（倒數完、取消都用它）。
/// 倒數在開始錄之前就拿掉，所以影片裡不會有
pub fn countdown_script(count: u32) -> String {
    const ID: &str = "__pa_record_countdown";
    if count == 0 {
        return format!("document.getElementById('{ID}')?.remove();");
    }
    format!(
        "(() => {{ const el = document.getElementById('{ID}') ?? (() => {{ const d = document.createElement('div'); d.id = '{ID}';            Object.assign(d.style, {{ position: 'fixed', inset: '0', display: 'flex', alignItems: 'center', justifyContent: 'center',              zIndex: '2147483647', pointerEvents: 'none', background: 'rgba(0,0,0,.35)', color: '#fff',              font: '700 160px system-ui, sans-serif', textShadow: '0 4px 24px rgba(0,0,0,.6)' }});            document.documentElement.append(d); return d; }})(); el.textContent = '{count}'; }})();"
    )
}

#[tauri::command]
pub async fn browser_record_status(id: u64) -> Option<u64> {
    with_recordings(|recordings| recordings.get(&id).map(|r| r.started.elapsed().as_millis() as u64)).flatten()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_tracks_are_mixed_into_the_video() {
        let list = Path::new("frames.txt");
        let output = Path::new("out.mp4");
        let silent = ffmpeg_args(FfmpegJob { list, output, size: (801, 600), length: Duration::from_secs(3), audio: &[] });
        assert!(silent.contains(&"-vf".to_string()) && !silent.contains(&"-filter_complex".to_string()));
        let tracks = [PathBuf::from("system.wav"), PathBuf::from("mic.wav")];
        let mixed = ffmpeg_args(FfmpegJob { list, output, size: (801, 600), length: Duration::from_secs(3), audio: &tracks });
        let graph = &mixed[mixed.iter().position(|arg| arg == "-filter_complex").unwrap() + 1];
        assert!(graph.starts_with("[0:v]fps=25,scale=800:600"));
        assert!(graph.ends_with("[a1][a2]amix=inputs=2:duration=longest:normalize=0[a]"));
        assert_eq!(mixed.iter().filter(|arg| *arg == "-i").count(), 3);
        assert!(mixed.windows(2).any(|pair| pair == ["-map", "[a]"]));
    }

    #[test]
    fn frames_are_aligned_to_video_slots() {
        // 每格 0.04 秒：0 秒一張、0.01 與 0.02 秒各一張（同一格只留最新的）、0.1 秒一張，錄到 0.2 秒
        let ms = Duration::from_millis;
        let frames = [ms(0), ms(10), ms(20), ms(100)];
        assert_eq!(to_slots(&frames, ms(200)), vec![(0, 1), (2, 2), (3, 2)]);
        assert_eq!(
            concat_list(&frames, ms(200)),
            "file 'frame_000000.jpg'
duration 0.0400
file 'frame_000002.jpg'
duration 0.0800
file 'frame_000003.jpg'
duration 0.0800
file 'frame_000003.jpg'
"
        );
    }

    #[test]
    fn reads_jpeg_size_from_the_frame_header() {
        // SOI、APP0（長度 4）、SOF0（高 600、寬 1280）
        let bytes = [0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x04, 0x00, 0x00, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x02, 0x58, 0x05, 0x00, 0x03];
        assert_eq!(jpeg_size(&bytes), Some((1280, 600)));
        assert_eq!(jpeg_size(&[0xFF, 0xD8, 0x00]), None);
    }

    #[test]
    fn video_size_is_even() {
        assert_eq!((even(1281), even(600), even(1)), (1280, 600, 2));
    }

    #[test]
    fn names_and_lengths() {
        assert_eq!(output_name((2026, 12, 10, 8, 5, 3)), "瀏覽器錄影_2026-12-10_08-05-03.mp4");
        assert_eq!(format_length(Duration::from_secs(75)), "1:15");
    }
}
