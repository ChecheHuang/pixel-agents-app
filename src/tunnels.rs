//! 公開網址（Cloudflare 快速通道）：把本機的一個連接埠、或 Claude 做的某一個 HTML 頁面，變成別人也連得到的 https 網址。
//! - 用 cloudflared 的 `tunnel --url`（不用帳號、不用登入），網址是隨機的 `https://….trycloudflare.com`，關掉就失效。
//!   使用者登入了微軟 Dev Tunnels（devtunnels.rs）就優先用它，失敗才退回 Cloudflare（快速通道太頻繁會被 429 擋）。
//! - 分享頁面時不是把整個資料夾放出去：另外開一個只回那一頁的小伺服器，再把通道接到它；每次有人連進來都讀最新的檔案。
//! - 訪客可以留言：送給訪客的那一份頁面最後面加一個留言小工具（share-widget.js），留言 POST 回小伺服器的 /feedback，
//!   存起來並用 `page-feedback` 事件通知前端。留言是外面的人寫的，只當成純文字顯示，要不要交給 Claude 由使用者自己決定。
//! - cloudflared 不內建（60 MB 以上）：第一次用到、使用者同意後才下載到小程式資料夾；PATH 上已經有就用那一支。
//! - 公開網址等於把東西放到網路上，所以一律由使用者手動開、手動關；小程式結束時全部關掉。

use crate::page_notice::PageNotice;
use crate::verified_download::{self, DownloadTo, PinnedDownload};
use serde_json::{json, Value};
use tauri::{AppHandle, Emitter};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream, UdpSocket},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    time::{Duration, Instant},
};

#[cfg(windows)]
const BINARY_NAME: &str = "cloudflared.exe";
#[cfg(not(windows))]
const BINARY_NAME: &str = "cloudflared";
const BIN_DIR: &str = "bin";
const URL_SUFFIX: &str = ".trycloudflare.com";
/// 等 cloudflared 印出網址最多多久
const URL_TIMEOUT: Duration = Duration::from_secs(40);
const MAX_TUNNELS: usize = 8;
/// 小伺服器等連線的間隔（要能被叫停，所以不是一直卡著等）
const ACCEPT_POLL: Duration = Duration::from_millis(100);
// 留言可能帶截圖（幾 MB），經過通道傳得比較慢
/// 一個請求從開始到收齊的總時間上限（不是每次 read 重算，不然每隔幾秒送 1 byte 就能一直佔著）
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);
/// 同時處理的連線數上限
const MAX_CONNECTIONS: usize = 32;
const MAX_REQUEST_HEAD_BYTES: usize = 8 * 1024;
const MAX_PAGE_BYTES: u64 = 16 * 1024 * 1024;
/// 留言：一則最多多少位元組（含 JSON 外殼）、名字與內容最多幾個字、總共最多留幾則（超過就不收，免得被灌爆）
// 訪客在 answer-me-with-html 頁面上的選擇與評論（skill 的回覆文字）會一起送來，所以內文上限放寬一點
// 訪客用頁面上的「✂ 框選」「▢ 元素」附的截圖（PNG 的 base64）也在裡面
const MAX_FEEDBACK_BODY_BYTES: usize = 12 * 1024 * 1024;
const MAX_FEEDBACK_ATTACHMENTS: usize = 5;
const MAX_ATTACHMENT_IMAGE_CHARS: usize = 3 * 1024 * 1024;
const MAX_ATTACHMENT_TEXT_CHARS: usize = 2000;
const MAX_ATTACHMENT_NOTE_CHARS: usize = 1000;
const MAX_FEEDBACK_URL_CHARS: usize = 500;
const MAX_FEEDBACK_REPLY_CHARS: usize = 12000;
const MAX_FEEDBACK_NAME_CHARS: usize = 40;
const MAX_FEEDBACK_TEXT_CHARS: usize = 2000;
const MAX_FEEDBACK_KEPT: usize = 200;
const FEEDBACK_EVENT: &str = "page-feedback";
/// 加在送給訪客的頁面最後面的留言小工具
const SHARE_WIDGET: &str = include_str!("share-widget.js");

// 固定版本＋SHA-256（見 verified_download.rs）；升級時網址與雜湊一起改，雜湊在 GitHub release 的 assets 有列
#[cfg(all(windows, target_arch = "x86_64"))]
const DOWNLOAD: Option<PinnedDownload> = Some(PinnedDownload {
    url: "https://github.com/cloudflare/cloudflared/releases/download/2026.12.0/cloudflared-windows-amd64.exe",
    sha256: "d0e5ea55d46d0d28e5b55029f5a960b08751594634eb75e43652aeeb0082bcba",
});
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const DOWNLOAD: Option<PinnedDownload> = Some(PinnedDownload {
    url: "https://github.com/cloudflare/cloudflared/releases/download/2026.12.0/cloudflared-darwin-arm64.tgz",
    sha256: "898c3fbb9660b56c1badc03e9cb978e9c503c206dc9ce611126da681de726d60",
});
#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
const DOWNLOAD: Option<PinnedDownload> = Some(PinnedDownload {
    url: "https://github.com/cloudflare/cloudflared/releases/download/2026.12.0/cloudflared-darwin-amd64.tgz",
    sha256: "09d1bf18ac1659e14d008e4111be2e312b0227173ace39f96219c8e1fa3bf5a7",
});
#[cfg(not(any(all(windows, target_arch = "x86_64"), target_os = "macos")))]
const DOWNLOAD: Option<PinnedDownload> = None;

struct Tunnel {
    port: u16,
    url: String,
    /// "port"＝轉送連接埠；"page"＝分享頁面
    kind: &'static str,
    /// 顯示用：頁面的路徑，連接埠就是空的
    label: String,
    child: Child,
    /// Dev Tunnels 的通道 id：關掉時要刪掉，不然會一直佔著帳號的名額（Cloudflare 是 None）
    dev_tunnel_id: Option<String>,
    /// 分享頁面時的小伺服器；設成 true 它就收掉
    server_stop: Option<Arc<AtomicBool>>,
}

static TUNNELS: Mutex<Option<HashMap<u64, Tunnel>>> = Mutex::new(None);
static NEXT_ID: AtomicU64 = AtomicU64::new(1);
// 訪客的留言：{ id, path（哪一頁）, name, text, at（Unix 毫秒） }，新的在後面
static FEEDBACK: Mutex<Vec<Value>> = Mutex::new(Vec::new());
static NEXT_FEEDBACK_ID: AtomicU64 = AtomicU64::new(1);

/// 清單變了（開了、關了、程序自己結束）：通知主畫面重抓（share-panel.js 的 __paTunnelsChanged）
static TUNNELS_CHANGED: PageNotice = PageNotice::new("window.__paTunnelsChanged?.()");
/// 通道程序（cloudflared／devtunnel）自己結束時不會通知我們，只能看它還在不在：有通道開著時每隔這麼久看一次。
/// 只是查本機程序的狀態（try_wait），不開新程序、不連網路；沒有通道時這個執行緒就收掉
const LIVENESS_CHECK: Duration = Duration::from_secs(5);
static IS_WATCHING: AtomicBool = AtomicBool::new(false);

fn with_tunnels<T>(f: impl FnOnce(&mut HashMap<u64, Tunnel>) -> T) -> Result<T, String> {
    let mut tunnels = TUNNELS.lock().map_err(|e| e.to_string())?;
    Ok(f(tunnels.get_or_insert_with(HashMap::new)))
}

// ---- 防呆：別太快建新通道（Cloudflare 太頻繁會回 429 被擋一陣子；Dev Tunnels 也會回 Rate limit exceeded）----
// 記在檔案裡（{ lastCreatedAt, devLastCreatedAt, lockedUntil }，Unix 毫秒），重開小程式也還在。
// 兩家各算各的間隔；lockedUntil 只有 Cloudflare 回 429 才會設
const GUARD_FILE: &str = "tunnel-guard.json";
const MIN_CREATE_GAP_MS: u64 = 60 * 1000;
const RATE_LIMIT_LOCK_MS: u64 = 10 * 60 * 1000;
// 檢查與記錄要一起做，兩個請求同時來時只放行一個
static GUARD_LOCK: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, Default, PartialEq, Debug)]
struct Guard {
    last_created_at: u64,
    dev_last_created_at: u64,
    locked_until: u64,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Provider {
    Cloudflare,
    Dev,
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn seconds_left(ms: u64) -> u64 {
    ms.div_ceil(1000)
}

/// 現在能不能建新通道；不能就回給使用者看的原因（純計算）
fn guard_refusal(guard: Guard, now: u64, provider: Provider) -> Option<String> {
    if provider == Provider::Cloudflare && now < guard.locked_until {
        let minutes = (guard.locked_until - now).div_ceil(60 * 1000);
        return Some(format!(
            "Cloudflare 先前回了 429（要求太頻繁），小程式自己暫停用 Cloudflare 建立 {} 分鐘，免得被擋更久：約 {minutes} 分鐘後再試，或改用 Dev Tunnels",
            RATE_LIMIT_LOCK_MS / 60 / 1000
        ));
    }
    let (last, name) = match provider {
        Provider::Cloudflare => (guard.last_created_at, "Cloudflare"),
        Provider::Dev => (guard.dev_last_created_at, "Dev Tunnels"),
    };
    let next_allowed = last + MIN_CREATE_GAP_MS;
    if now < next_allowed {
        return Some(format!("公開網址剛建過，為了不被 {name} 擋，請再等 {} 秒", seconds_left(next_allowed - now)));
    }
    None
}

fn guard_path() -> Option<PathBuf> {
    Some(crate::platform::app_dir()?.join(GUARD_FILE))
}

fn read_guard() -> Guard {
    let saved = guard_path().and_then(|path| std::fs::read_to_string(path).ok()).and_then(|text| serde_json::from_str::<Value>(&text).ok());
    let field = |name: &str| saved.as_ref().and_then(|value| value.get(name)).and_then(Value::as_u64).unwrap_or(0);
    Guard { last_created_at: field("lastCreatedAt"), dev_last_created_at: field("devLastCreatedAt"), locked_until: field("lockedUntil") }
}

fn write_guard(guard: Guard) {
    let Some(path) = guard_path() else {
        return;
    };
    let text = json!({ "lastCreatedAt": guard.last_created_at, "devLastCreatedAt": guard.dev_last_created_at, "lockedUntil": guard.locked_until }).to_string();
    // 寫不進去只是少了防呆，不影響建通道
    if let Err(e) = std::fs::write(&path, text) {
        eprintln!("[tunnels] 防呆紀錄寫入失敗：{e}");
    }
}

/// 要建新通道前呼叫：可以建就記下這次的時間，不行就回原因
fn claim_creation(provider: Provider) -> Result<(), String> {
    let _lock = GUARD_LOCK.lock().map_err(|e| e.to_string())?;
    let guard = read_guard();
    let now = now_ms();
    if let Some(reason) = guard_refusal(guard, now, provider) {
        return Err(reason);
    }
    write_guard(match provider {
        Provider::Cloudflare => Guard { last_created_at: now, ..guard },
        Provider::Dev => Guard { dev_last_created_at: now, ..guard },
    });
    Ok(())
}

/// Cloudflare 回 429：鎖住一段時間不再試
fn lock_after_rate_limit() {
    let Ok(_lock) = GUARD_LOCK.lock() else {
        return;
    };
    write_guard(Guard { locked_until: now_ms() + RATE_LIMIT_LOCK_MS, ..read_guard() });
}

fn local_binary() -> Option<PathBuf> {
    Some(crate::platform::app_dir()?.join(BIN_DIR).join(BINARY_NAME))
}

/// 用哪一支 cloudflared：小程式自己下載的優先，沒有就找 PATH 上的
fn scan_binary() -> Option<PathBuf> {
    let local = local_binary().filter(|path| path.is_file());
    local.or_else(|| {
        let path = std::env::var_os("PATH")?;
        std::env::split_paths(&path).map(|dir| dir.join(BINARY_NAME)).find(|candidate| candidate.is_file())
    })
}

/// 沒找到時多久才重掃一次 PATH（公開網址面板每 5 秒問一次狀態，不用每次都掃）
const MISSING_BINARY_RESCAN: std::time::Duration = std::time::Duration::from_secs(30);
static BINARY_CACHE: Mutex<Option<(std::time::Instant, Option<PathBuf>)>> = Mutex::new(None);

/// scan_binary 加快取：找到了就記住（之後只確認檔案還在）；沒找到隔一段時間再掃，剛下載好的也會先被找到（見 install）
fn find_binary() -> Option<PathBuf> {
    let Ok(mut cache) = BINARY_CACHE.lock() else {
        return scan_binary();
    };
    let cached = match cache.as_ref() {
        Some((_, Some(path))) if path.is_file() => return Some(path.clone()),
        Some((scanned_at, None)) if scanned_at.elapsed() < MISSING_BINARY_RESCAN => return None,
        _ => scan_binary(),
    };
    *cache = Some((std::time::Instant::now(), cached.clone()));
    cached
}

/// 下載完 cloudflared 後清掉快取，馬上找得到
fn forget_binary() {
    if let Ok(mut cache) = BINARY_CACHE.lock() {
        cache.take();
    }
}

fn quiet(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(command, 0x0800_0000);
    command
}

/// 從 cloudflared 的一行輸出裡找出通道網址
fn url_in(line: &str) -> Option<String> {
    line.split_whitespace()
        .map(|word| word.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '/' && c != ':' && c != '.' && c != '-'))
        .find(|word| word.starts_with("https://") && word.ends_with(URL_SUFFIX))
        .map(str::to_string)
}

/// 開一條通道接到本機的 port，等它印出網址
/// 本機這個連接埠實際在哪個位址上聽：Vite 這類 dev server 常常只聽 IPv6 的 ::1，接到 127.0.0.1 會連不上。都沒在聽就回錯誤
fn local_address(port: u16) -> Result<SocketAddr, String> {
    const PROBE_TIMEOUT: Duration = Duration::from_millis(500);
    [SocketAddr::from(([127, 0, 0, 1], port)), SocketAddr::from((std::net::Ipv6Addr::LOCALHOST, port))]
        .into_iter()
        .find(|address| TcpStream::connect_timeout(address, PROBE_TIMEOUT).is_ok())
        .ok_or_else(|| format!("本機的連接埠 {port} 沒有服務在跑，先把它開起來再轉送"))
}

fn local_target(port: u16) -> Result<String, String> {
    local_address(port).map(|address| format!("http://{address}"))
}

fn start_cloudflared(port: u16) -> Result<(Child, String), String> {
    let target = local_target(port)?;
    let binary = find_binary().ok_or("還沒有 cloudflared，請先下載")?;
    claim_creation(Provider::Cloudflare)?;
    let mut command = Command::new(binary);
    command
        .args(["tunnel", "--no-autoupdate", "--url", &target])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    let mut child = quiet(&mut command).spawn().map_err(|e| format!("無法啟動 cloudflared：{e}"))?;
    let stderr = child.stderr.take().ok_or("讀不到 cloudflared 的輸出")?;
    // 讀輸出的執行緒回報：拿到網址（Ok），或 cloudflared 沒給網址就結束了（Err 帶它最後說的那一行）
    let (sender, receiver) = mpsc::channel::<Result<String, String>>();
    // 網址出現之後還是要一直把輸出讀掉，不然 cloudflared 寫滿緩衝區會卡住
    std::thread::spawn(move || {
        let mut last_line = String::new();
        let mut has_url = false;
        for line in BufReader::new(stderr).lines().map_while(Result::ok) {
            if let Some(url) = url_in(&line) {
                has_url = true;
                let _ = sender.send(Ok(url));
            } else if !line.trim().is_empty() {
                last_line = line;
            }
        }
        if !has_url {
            let _ = sender.send(Err(last_line));
        }
    });
    let failure = match receiver.recv_timeout(URL_TIMEOUT) {
        Ok(Ok(url)) => {
            wait_until_resolvable(&url);
            return Ok((child, url));
        }
        Ok(Err(last_line)) => {
            if is_rate_limited(&last_line) {
                lock_after_rate_limit();
            }
            explain_failure(&last_line)
        }
        Err(_) => "等不到通道網址（可能連不上 Cloudflare）".to_string(),
    };
    let _ = child.kill();
    let _ = child.wait();
    Err(failure)
}

// ---- 等網址的 DNS 生效 ----
// 剛建好的網址，Cloudflare 的 DNS 要幾秒到幾十秒才查得到；太早打開，電腦會把「查不到」快取起來，之後一陣子都連不上。
// 所以先直接問公開 DNS（不經過電腦自己的快取，也就不會把失敗記下來），查得到才把網址交出去。
// 等不到也照樣交出（只是可能要再等一下才打得開）。只是查詢，不會多建通道
const PUBLIC_DNS: &str = "1.1.1.1:53";
const DNS_WAIT: Duration = Duration::from_secs(30);
const DNS_RETRY: Duration = Duration::from_secs(2);
const DNS_QUERY_TIMEOUT: Duration = Duration::from_secs(2);
const DNS_QUERY_ID: [u8; 2] = [0x50, 0x41];

/// 查 host 的 A 紀錄的 DNS 封包（RFC 1035）：標頭（要求遞迴、一個問題）＋網域名稱＋類型 A、類別 IN
fn dns_query(host: &str) -> Vec<u8> {
    let header = [DNS_QUERY_ID[0], DNS_QUERY_ID[1], 0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0];
    let name = host
        .split('.')
        .filter(|label| !label.is_empty())
        .flat_map(|label| std::iter::once(label.len() as u8).chain(label.bytes()));
    header.into_iter().chain(name).chain([0, 0, 1, 0, 1]).collect()
}

/// 回覆是不是「查到了」：同一個查詢、沒有錯誤、至少一筆答案
fn has_answer(response: &[u8]) -> bool {
    response.len() >= 12 && response[..2] == DNS_QUERY_ID && response[3] & 0x0f == 0 && u16::from_be_bytes([response[6], response[7]]) > 0
}

fn is_resolvable(host: &str) -> bool {
    let ask = || -> std::io::Result<bool> {
        let socket = UdpSocket::bind("0.0.0.0:0")?;
        socket.set_read_timeout(Some(DNS_QUERY_TIMEOUT))?;
        socket.send_to(&dns_query(host), PUBLIC_DNS)?;
        let mut buffer = [0u8; 512];
        let size = socket.recv(&mut buffer)?;
        Ok(has_answer(&buffer[..size]))
    };
    ask().unwrap_or(false)
}

fn wait_until_resolvable(url: &str) {
    let host = url.trim_start_matches("https://");
    let deadline = Instant::now() + DNS_WAIT;
    while !is_resolvable(host) && Instant::now() < deadline {
        std::thread::sleep(DNS_RETRY);
    }
}

/// 建通道。provider 是分享視窗選的方式：
/// - "cloudflare"：只用 Cloudflare 快速通道
/// - "dev"：只用 Dev Tunnels，失敗就回報，不偷偷改用 Cloudflare（不然一次點擊會把兩家的限流都打到）
/// - 沒給：登入了 Dev Tunnels 就先用它，失敗才改 Cloudflare
const PROVIDER_CLOUDFLARE: &str = "cloudflare";
const PROVIDER_DEV: &str = "dev";

/// （程序, 網址, Dev Tunnels 的通道 id）
type Started = (Child, String, Option<String>);

fn start_cloudflare_tunnel(port: u16) -> Result<Started, String> {
    start_cloudflared(port).map(|(child, url)| (child, url, None))
}

fn start_dev_tunnel(port: u16) -> Result<Started, String> {
    crate::devtunnels::start(port, || claim_creation(Provider::Dev))
}

fn start_tunnel(port: u16, provider: Option<&str>) -> Result<Started, String> {
    match provider {
        Some(PROVIDER_CLOUDFLARE) => start_cloudflare_tunnel(port),
        Some(PROVIDER_DEV) if !crate::devtunnels::is_ready() => Err("還沒登入 Dev Tunnels，先到「🔌 公開網址」分頁登入，或改用 Cloudflare".to_string()),
        Some(PROVIDER_DEV) => start_dev_tunnel(port),
        _ if !crate::devtunnels::is_ready() => start_cloudflare_tunnel(port),
        _ => start_dev_tunnel(port).or_else(|dev_error| start_cloudflare_tunnel(port).map_err(|cloudflare_error| format!("{dev_error}；改用 Cloudflare 也失敗：{cloudflare_error}"))),
    }
}

/// cloudflared 沒給網址就結束時，把它最後說的話變成看得懂的原因
fn is_rate_limited(last_line: &str) -> bool {
    last_line.contains("429")
}

fn explain_failure(last_line: &str) -> String {
    if is_rate_limited(last_line) {
        return "Cloudflare 暫時不給新的快速通道（要求太頻繁，狀態 429）。小程式會停 10 分鐘不再試；也可以到「🔌 公開網址」分頁登入微軟 Dev Tunnels 改用它".to_string();
    }
    if last_line.is_empty() {
        return "cloudflared 沒有給通道網址就結束了".to_string();
    }
    format!("cloudflared 沒有給通道網址：{last_line}")
}

fn describe(id: u64, tunnel: &Tunnel) -> Value {
    json!({ "id": id, "port": tunnel.port, "url": tunnel.url, "kind": tunnel.kind, "label": tunnel.label })
}

fn register(tunnel: Tunnel) -> Result<Value, String> {
    let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
    let described = describe(id, &tunnel);
    with_tunnels(|tunnels| tunnels.insert(id, tunnel))?;
    Ok(described)
}

fn ensure_room() -> Result<(), String> {
    if with_tunnels(|tunnels| tunnels.len())? >= MAX_TUNNELS {
        return Err(format!("最多同時開 {MAX_TUNNELS} 個公開網址，先關掉用不到的"));
    }
    Ok(())
}

/// 收掉一條通道；Dev Tunnels 的還要到微軟那邊刪掉，這要連網路，所以放到背景執行緒，回傳讓結束程式時可以等它刪完
fn stop(mut tunnel: Tunnel) -> Option<std::thread::JoinHandle<()>> {
    let _ = tunnel.child.kill();
    let _ = tunnel.child.wait();
    if let Some(flag) = tunnel.server_stop {
        flag.store(true, Ordering::SeqCst);
    }
    tunnel.dev_tunnel_id.map(|id| std::thread::spawn(move || crate::devtunnels::delete(&id)))
}

/// try_wait 的結果 → 程序是不是已經不在了（純計算）。查不到狀態也當作不在：留著一個連不上的網址比拿掉更糟
fn has_ended<T>(waited: &std::io::Result<Option<T>>) -> bool {
    !matches!(waited, Ok(None))
}

/// cloudflared／devtunnel 自己結束了（被關掉、斷線）的通道已經失效：從清單拿掉並收乾淨，回傳拿掉了幾條
fn remove_ended() -> Result<usize, String> {
    let ended = with_tunnels(|tunnels| {
        let gone: Vec<u64> = tunnels.iter_mut().filter_map(|(id, tunnel)| has_ended(&tunnel.child.try_wait()).then_some(*id)).collect();
        gone.iter().filter_map(|id| tunnels.remove(id)).collect::<Vec<_>>()
    })?;
    let count = ended.len();
    ended.into_iter().for_each(|tunnel| drop(stop(tunnel)));
    Ok(count)
}

/// 清單變了：通知頁面，並確定有人在看通道程序還在不在
fn announce(app: &AppHandle) {
    TUNNELS_CHANGED.send(app);
    watch_processes(app);
}

/// 有通道開著時才跑的執行緒：程序結束就拿掉並通知頁面；清單空了就收掉自己。
/// 「清單空了」與「放開 IS_WATCHING」在同一把鎖裡做：register 先放進清單再呼叫這裡，兩邊不會錯過彼此
fn watch_processes(app: &AppHandle) {
    if IS_WATCHING.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || loop {
        std::thread::sleep(LIVENESS_CHECK);
        if remove_ended().unwrap_or(0) > 0 {
            TUNNELS_CHANGED.send(&app);
        }
        let is_done = with_tunnels(|tunnels| {
            let is_empty = tunnels.is_empty();
            if is_empty {
                IS_WATCHING.store(false, Ordering::SeqCst);
            }
            is_empty
        });
        if is_done.unwrap_or_else(|_| {
            IS_WATCHING.store(false, Ordering::SeqCst);
            true
        }) {
            break;
        }
    });
}

/// 設定面板與連接埠面板要的狀態：有沒有 cloudflared、目前開著哪些公開網址。
/// 頁面載入時問一次，之後清單變了才問（TUNNELS_CHANGED）。async：不要佔主執行緒（同步的 command 會在主執行緒跑）
#[tauri::command]
pub async fn tunnel_status() -> Result<Value, String> {
    remove_ended()?;
    let mut list = with_tunnels(|tunnels| tunnels.iter().map(|(id, tunnel)| describe(*id, tunnel)).collect::<Vec<_>>())?;
    list.sort_by_key(|item| item["id"].as_u64());
    Ok(json!({ "installed": find_binary().is_some(), "canInstall": DOWNLOAD.is_some(), "tunnels": list }))
}

/// 下載 cloudflared 到小程式資料夾（使用者按了同意才呼叫）
#[tauri::command]
pub async fn tunnel_install() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(install).await.map_err(|e| e.to_string())?
}

fn install() -> Result<(), String> {
    let Some(pinned) = &DOWNLOAD else {
        return Err("這個平台要自己安裝 cloudflared（放在 PATH 上就可以用）".to_string());
    };
    let target = local_binary().ok_or("找不到小程式資料夾")?;
    let folder = target.parent().ok_or("找不到小程式資料夾")?;
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let download = folder.join("cloudflared.download");
    verified_download::download(DownloadTo { pinned, destination: &download })?;
    let placed = place_download(PlaceDownload { download: &download, target: &target, is_archive: pinned.url.ends_with(".tgz") });
    let _ = std::fs::remove_file(&download);
    forget_binary();
    placed
}

/// 下載回來的檔案放到定位：Windows 是 exe 直接改名；Mac 是 .tgz，要解出裡面的 cloudflared
struct PlaceDownload<'a> {
    download: &'a Path,
    target: &'a Path,
    is_archive: bool,
}

fn place_download(PlaceDownload { download, target, is_archive }: PlaceDownload) -> Result<(), String> {
    if !is_archive {
        return std::fs::rename(download, target).map_err(|e| format!("放不進小程式資料夾：{e}"));
    }
    let file = std::fs::File::open(download).map_err(|e| e.to_string())?;
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(file));
    for entry in archive.entries().map_err(|e| format!("下載的檔案解不開：{e}"))? {
        let mut entry = entry.map_err(|e| e.to_string())?;
        let is_binary = entry.path().ok().and_then(|path| path.file_name().map(|name| name == "cloudflared")).unwrap_or(false);
        if is_binary {
            entry.unpack(target).map_err(|e| format!("放不進小程式資料夾：{e}"))?;
            return Ok(());
        }
    }
    Err("下載的檔案裡找不到 cloudflared".to_string())
}

/// 把本機的一個連接埠轉成公開網址
/// head：給了（訪客版標註工具，同 page_share）就經過代理（port_proxy.rs），訪客看得到留言小工具、可以截圖標註；沒給就直接轉送
#[tauri::command]
pub async fn tunnel_open(app: AppHandle, port: u16, provider: Option<String>, head: Option<String>) -> Result<Value, String> {
    if port == 0 {
        return Err("連接埠要是 1 到 65535".to_string());
    }
    ensure_room()?;
    let notifier = app.clone();
    let opened = tauri::async_runtime::spawn_blocking(move || {
        let Some(head) = head else {
            let (child, url, dev_tunnel_id) = start_tunnel(port, provider.as_deref())?;
            return register(Tunnel { port, url, kind: "port", label: String::new(), child, dev_tunnel_id, server_stop: None });
        };
        let target = local_address(port)?;
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("開不了本機代理：{e}"))?;
        let proxy_port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let stop = Arc::new(AtomicBool::new(false));
        let label = PathBuf::from(format!("連接埠 {port}"));
        let hooks = crate::port_proxy::Hooks {
            script_hashes: widget_hashes(&head),
            inject: Box::new(move |html: &str| with_widget(html, &head)),
            feedback: Box::new(move |body: &[u8]| accept_feedback(body, &label, Some(&app))),
            max_feedback_bytes: MAX_FEEDBACK_BODY_BYTES,
        };
        let flag = stop.clone();
        std::thread::spawn(move || crate::port_proxy::serve(listener, target, port, Arc::new(hooks), flag));
        match start_tunnel(proxy_port, provider.as_deref()) {
            Ok((child, url, dev_tunnel_id)) => register(Tunnel { port, url, kind: "port", label: String::new(), child, dev_tunnel_id, server_stop: Some(stop) }),
            Err(error) => {
                stop.store(true, Ordering::SeqCst);
                Err(error)
            }
        }
    })
    .await
    .map_err(|e| e.to_string())??;
    announce(&notifier);
    Ok(opened)
}

/// 分享 Claude 做的一個頁面：開一個只回那一頁的小伺服器，再把通道接上去
#[tauri::command]
/// head：插在頁面 <head> 後面的訪客版標註工具（page-bridge.js 的 visitorScripts：html-to-image＋橋接腳本），沒給就只有留言小工具
/// provider："cloudflare" 指定用 Cloudflare，沒給就自動（見 start_tunnel）
pub async fn page_share(app: AppHandle, path: String, head: Option<String>, provider: Option<String>) -> Result<Value, String> {
    let page = crate::pages::resolve(&path)?;
    ensure_room()?;
    let notifier = app.clone();
    let shared = tauri::async_runtime::spawn_blocking(move || {
        let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| format!("開不了本機伺服器：{e}"))?;
        let port = listener.local_addr().map_err(|e| e.to_string())?.port();
        let server_stop = Arc::new(AtomicBool::new(false));
        let flag = server_stop.clone();
        let served = page.clone();
        let head = head.unwrap_or_default();
        std::thread::spawn(move || serve_page(listener, &served, &head, &flag, Some(&app)));
        match start_tunnel(port, provider.as_deref()) {
            Ok((child, url, dev_tunnel_id)) => {
                register(Tunnel { port, url, kind: "page", label: page.to_string_lossy().into_owned(), child, dev_tunnel_id, server_stop: Some(server_stop) })
            }
            Err(error) => {
                server_stop.store(true, Ordering::SeqCst);
                Err(error)
            }
        }
    })
    .await
    .map_err(|e| e.to_string())??;
    announce(&notifier);
    Ok(shared)
}

/// 關掉一個公開網址（已經不在的當作成功）
#[tauri::command]
pub async fn tunnel_close(app: AppHandle, id: u64) -> Result<(), String> {
    if let Some(tunnel) = with_tunnels(|tunnels| tunnels.remove(&id))? {
        drop(stop(tunnel));
        TUNNELS_CHANGED.send(&app);
    }
    Ok(())
}

/// 目前收到的訪客留言（新的在後面）
#[tauri::command]
pub fn page_feedback_list() -> Vec<Value> {
    FEEDBACK.lock().map(|list| list.clone()).unwrap_or_default()
}

/// 刪掉一則留言（使用者看過、處理過了）
#[tauri::command]
pub fn page_feedback_remove(id: u64) {
    if let Ok(mut list) = FEEDBACK.lock() {
        list.retain(|item| item["id"].as_u64() != Some(id));
    }
}

/// 小程式結束時全部關掉，不留公開網址在外面；等 Dev Tunnels 的通道刪完才回來（不然程式一結束就刪不到了）
pub fn close_all() {
    let all = with_tunnels(|tunnels| tunnels.drain().map(|(_, tunnel)| tunnel).collect::<Vec<_>>()).unwrap_or_default();
    let deleting: Vec<_> = all.into_iter().filter_map(stop).collect();
    deleting.into_iter().for_each(|handle| drop(handle.join()));
}

// ---- 只回一頁的小伺服器 ----

/// 訪客要什麼：看頁面、送留言，其他一律不給
#[derive(Debug, PartialEq)]
enum Wanted {
    Page,
    Feedback,
    Nothing,
}

/// 請求的第一行：「GET /」（或 /index.html，可以帶查詢字串）是看頁面；「POST /feedback」是留言；其他路徑、其他方法都不給
fn wanted(head: &str) -> Wanted {
    let mut parts = head.lines().next().unwrap_or_default().split_whitespace();
    let (Some(method), Some(target)) = (parts.next(), parts.next()) else {
        return Wanted::Nothing;
    };
    let path = target.split(['?', '#']).next().unwrap_or_default();
    match (method, path) {
        ("GET", "/" | "/index.html") => Wanted::Page,
        // 舊版留言小工具送 /feedback；新版跟連接埠代理一樣送 FEEDBACK_PATH
        ("POST", "/feedback" | crate::port_proxy::FEEDBACK_PATH) => Wanted::Feedback,
        _ => Wanted::Nothing,
    }
}

fn respond(stream: &mut TcpStream, status: &str, content_type: &str, body: &[u8]) {
    // no-store：頁面可能還在改，每次都拿最新的；noindex：不要被搜尋引擎收錄
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nX-Robots-Tag: noindex, nofollow\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(body)).and_then(|()| stream.flush());
}

/// 一段 script 內容的 CSP hash（'sha256-…'）
fn script_hash(body: &str) -> String {
    use base64::Engine;
    use sha2::{Digest, Sha256};
    format!("'sha256-{}'", base64::engine::general_purpose::STANDARD.encode(Sha256::digest(body.as_bytes())))
}

/// 一段 HTML 裡每個 <script>…</script> 的內容
fn script_bodies(fragment: &str) -> Vec<&str> {
    fragment
        .split("<script")
        .skip(1)
        .filter_map(|rest| {
            let body = &rest[rest.find('>')? + 1..];
            Some(&body[..body.find("</script>")?])
        })
        .collect()
}

/// 頁面自己的 CSP（answer-me-with-html 的頁面用 `<meta http-equiv="Content-Security-Policy">`，script-src 只放行列出 hash 的 script）
/// 會把加進去的 script 擋掉：把它們的 hash 加進那個 script-src。沒有 CSP 或沒有 script-src 就不動
fn allow_scripts(html: &str, hashes: &[String]) -> String {
    // 只轉大小寫，位元組位置跟原文一樣
    let lower = html.to_ascii_lowercase();
    let Some(policy) = lower.find("content-security-policy") else {
        return html.to_string();
    };
    let tag_end = lower[policy..].find('>').map_or(lower.len(), |at| policy + at);
    let Some(directive) = lower[policy..tag_end].find("script-src").map(|at| policy + at + "script-src".len()) else {
        return html.to_string();
    };
    // 已經放行所有 inline script（'unsafe-inline' 又沒有 hash／nonce）就不動：加了 hash 反而會讓 'unsafe-inline' 失效
    let value_end = lower[directive..tag_end].find([';', '"', '\'']).map_or(tag_end, |at| directive + at);
    let value = &lower[directive..value_end];
    if value.contains("unsafe-inline") && !value.contains("sha") && !value.contains("nonce-") {
        return html.to_string();
    }
    format!("{} {}{}", &html[..directive], hashes.join(" "), &html[directive..])
}

/// 送給訪客的那一份：head（訪客版標註工具）插在 <head> 後面、留言小工具放在 </body> 前面，並讓頁面的 CSP 放行它們。
/// 只改送出去的這一份，檔案不動
/// 插進去的 script（訪客版標註工具與留言小工具）的 CSP hash
fn widget_hashes(head: &str) -> Vec<String> {
    script_bodies(head).into_iter().chain([SHARE_WIDGET]).map(script_hash).collect()
}

fn with_widget(html: &str, head: &str) -> String {
    let widget = format!("<script>{SHARE_WIDGET}</script>");
    let html = allow_scripts(html, &widget_hashes(head));
    let lower = html.to_ascii_lowercase();
    let after_head = lower.find("<head").and_then(|at| lower[at..].find('>').map(|end| at + end + 1)).unwrap_or(0);
    let html = format!("{}{head}{}", &html[..after_head], &html[after_head..]);
    match html.to_ascii_lowercase().rfind("</body>") {
        Some(at) => format!("{}{widget}{}", &html[..at], &html[at..]),
        None => format!("{html}{widget}"),
    }
}

/// 把請求讀到「標頭結束＋內文收齊」為止，回傳（標頭, 內文）。內文超過上限就當作沒有
fn read_request(stream: &mut TcpStream) -> (String, Vec<u8>) {
    let mut data = Vec::new();
    let mut buffer = [0u8; 4096];
    let limit = MAX_REQUEST_HEAD_BYTES + MAX_FEEDBACK_BODY_BYTES;
    let deadline = std::time::Instant::now() + REQUEST_TIMEOUT;
    // 只從上次讀到的位置往前 3 byte 開始找標頭結尾，不必每次重掃整份
    let mut searched = 0usize;
    loop {
        let scan_from = searched.saturating_sub(3);
        let head_end = data[scan_from..].windows(4).position(|window| window == b"\r\n\r\n").map(|at| at + scan_from);
        searched = data.len();
        if let Some(end) = head_end {
            let head = String::from_utf8_lossy(&data[..end]).into_owned();
            let length = head
                .lines()
                .filter_map(|line| line.split_once(':'))
                .find(|(key, _)| key.trim().eq_ignore_ascii_case("content-length"))
                .and_then(|(_, value)| value.trim().parse::<usize>().ok())
                .unwrap_or(0);
            let body_start = end + 4;
            if length > MAX_FEEDBACK_BODY_BYTES {
                return (head, Vec::new());
            }
            if data.len() >= body_start + length {
                return (head, data[body_start..body_start + length].to_vec());
            }
        }
        if data.len() > limit {
            return (String::from_utf8_lossy(&data).into_owned(), Vec::new());
        }
        let Some(remaining) = deadline.checked_duration_since(std::time::Instant::now()) else {
            return (String::from_utf8_lossy(&data).into_owned(), Vec::new());
        };
        let _ = stream.set_read_timeout(Some(remaining));
        match stream.read(&mut buffer) {
            Ok(count) if count > 0 => data.extend_from_slice(&buffer[..count]),
            _ => return (String::from_utf8_lossy(&data).into_owned(), Vec::new()),
        }
    }
}

/// 把訪客送來的 JSON 整理成一則留言：只留名字與內容兩段純文字，去掉控制字元、限制長度；內容是空的就不收
fn feedback_from(body: &[u8], page: &Path) -> Option<Value> {
    let parsed: Value = serde_json::from_slice(body).ok()?;
    let clean = |key: &str, max: usize| -> String {
        parsed
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .chars()
            .filter(|c| !c.is_control() || *c == '\n')
            .take(max)
            .collect::<String>()
            .trim()
            .to_string()
    };
    let text = clean("text", MAX_FEEDBACK_TEXT_CHARS);
    let reply = clean("reply", MAX_FEEDBACK_REPLY_CHARS);
    let attachments = attachments_from(&parsed);
    if text.is_empty() && reply.is_empty() && attachments.is_empty() {
        return None;
    }
    let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    Some(json!({
        "id": NEXT_FEEDBACK_ID.fetch_add(1, Ordering::SeqCst),
        "path": page.to_string_lossy(),
        "name": clean("name", MAX_FEEDBACK_NAME_CHARS),
        // 訪客當時在哪個網址（連接埠分享時才有意義，例如 /settings）
        "url": clean("url", MAX_FEEDBACK_URL_CHARS),
        "text": text,
        "reply": reply,
        "attachments": attachments,
        "at": at,
    }))
}

/// 訪客附的選取（框選／元素／文字）：只留認得的欄位、限制數量與大小；圖片要是 base64 的字元才收
fn attachments_from(parsed: &Value) -> Vec<Value> {
    let text_of = |value: Option<&Value>, max: usize| -> String {
        value.and_then(Value::as_str).unwrap_or_default().chars().filter(|c| !c.is_control() || *c == '\n').take(max).collect::<String>().trim().to_string()
    };
    let is_base64 = |image: &str| image.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/' | b'='));
    parsed
        .get("attachments")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .take(MAX_FEEDBACK_ATTACHMENTS)
                .filter_map(|item| {
                    let kind = item.get("kind").and_then(Value::as_str).filter(|kind| matches!(*kind, "region" | "element" | "text" | "remark" | "image"))?;
                    let image = item.get("image").and_then(Value::as_str).filter(|image| image.len() <= MAX_ATTACHMENT_IMAGE_CHARS && is_base64(image)).unwrap_or_default();
                    let text = text_of(item.get("text"), MAX_ATTACHMENT_TEXT_CHARS);
                    // 訪客在「📌 標註」面板替這一則寫的說明
                    let note = text_of(item.get("note"), MAX_ATTACHMENT_NOTE_CHARS);
                    if image.is_empty() && text.is_empty() {
                        return None;
                    }
                    let panel = item.get("panel").filter(|panel| panel.is_object()).map(|panel| {
                        json!({ "letter": text_of(panel.get("letter"), 8), "title": text_of(panel.get("title"), 200) })
                    });
                    Some(json!({ "kind": kind, "image": image, "text": text, "note": note, "panel": panel, "nodeKey": text_of(item.get("nodeKey"), 200) }))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// 收下一則留言：存起來並通知前端。內容不合格或已經存滿就不收
fn accept_feedback(body: &[u8], page: &Path, app: Option<&AppHandle>) -> bool {
    let Some(item) = feedback_from(body, page).filter(|_| FEEDBACK.lock().is_ok_and(|list| list.len() < MAX_FEEDBACK_KEPT)) else {
        return false;
    };
    if let Ok(mut list) = FEEDBACK.lock() {
        list.push(item.clone());
    }
    if let Some(app) = app {
        let _ = app.emit(FEEDBACK_EVENT, item);
    }
    true
}

fn handle(mut stream: TcpStream, page: &Path, head_scripts: &str, app: Option<&AppHandle>) {
    let _ = stream.set_nonblocking(false);
    let (head, body) = read_request(&mut stream);
    match wanted(&head) {
        Wanted::Nothing => respond(&mut stream, "404 Not Found", "text/plain; charset=utf-8", "找不到".as_bytes()),
        Wanted::Page => {
            let is_small_enough = std::fs::metadata(page).is_ok_and(|meta| meta.len() <= MAX_PAGE_BYTES);
            match std::fs::read_to_string(page) {
                Ok(html) if is_small_enough => respond(&mut stream, "200 OK", "text/html; charset=utf-8", with_widget(&html, head_scripts).as_bytes()),
                _ => respond(&mut stream, "404 Not Found", "text/plain; charset=utf-8", "這個頁面已經不在了".as_bytes()),
            }
        }
        Wanted::Feedback => match accept_feedback(&body, page, app) {
            true => respond(&mut stream, "200 OK", "application/json", b"{\"ok\":true}"),
            false => respond(&mut stream, "400 Bad Request", "text/plain; charset=utf-8", "留言沒有收下".as_bytes()),
        },
    }
}

fn serve_page(listener: TcpListener, page: &Path, head_scripts: &str, stop: &AtomicBool, app: Option<&AppHandle>) {
    if listener.set_nonblocking(true).is_err() {
        return;
    }
    // 一條連線一條執行緒：慢速連線只佔自己那條，不會擋住其他訪客與關閉的檢查
    let active = std::sync::atomic::AtomicUsize::new(0);
    std::thread::scope(|scope| {
        while !stop.load(Ordering::SeqCst) {
            match listener.accept() {
                Ok((stream, _)) if active.load(Ordering::SeqCst) >= MAX_CONNECTIONS => drop(stream),
                Ok((stream, _)) => {
                    active.fetch_add(1, Ordering::SeqCst);
                    let active = &active;
                    scope.spawn(move || {
                        handle(stream, page, head_scripts, app);
                        active.fetch_sub(1, Ordering::SeqCst);
                    });
                }
                Err(_) => std::thread::sleep(ACCEPT_POLL),
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn widget_script_is_allowed_by_the_page_csp() {
        let page = r#"<html><head><meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'sha256-AAA='; connect-src 'self'"></head><body>hi</body></html>"#;
        let head = "<script data-pa-bridge-lib>lib()</script><script data-pa-bridge>bridge()</script>";
        let served = with_widget(page, head);
        let hashes = [script_hash("lib()"), script_hash("bridge()"), script_hash(SHARE_WIDGET)].join(" ");
        assert!(served.contains(&format!("script-src {hashes} 'sha256-AAA='")));
        assert!(served.contains(&format!("<head>{head}")));
        assert!(served.contains("hi<script>"));
        assert_eq!(allow_scripts("<html><body>no policy</body></html>", &[]), "<html><body>no policy</body></html>");
    }

    #[test]
    fn feedback_keeps_only_valid_attachments() {
        let page = Path::new("page.html");
        let body = r#"{"text":"","attachments":[{"kind":"region","image":"iVBORw0KGgo=","text":"","panel":{"letter":"A","title":"callout"},"nodeKey":"n1","note":"字太小"},{"kind":"evil","image":"AAAA"},{"kind":"element","image":"<script>","text":""}]}"#;
        let item = feedback_from(body.as_bytes(), page).unwrap();
        let attachments = item["attachments"].as_array().unwrap();
        assert_eq!(attachments.len(), 1);
        assert_eq!(attachments[0]["image"], "iVBORw0KGgo=");
        assert_eq!(attachments[0]["panel"]["title"], "callout");
        assert_eq!(attachments[0]["note"], "字太小");
    }

    #[test]
    fn page_remarks_are_kept_as_attachments() {
        let body = r#"{"attachments":[{"kind":"remark","image":"","text":"換電腦：Collection 是空的","panel":{"letter":"A","title":"流程"},"note":"疑問：??"}]}"#;
        let item = feedback_from(body.as_bytes(), Path::new("page.html")).unwrap();
        assert_eq!(item["attachments"][0]["kind"], "remark");
        assert_eq!(item["attachments"][0]["note"], "疑問：??");
    }

    #[test]
    fn pasted_screenshots_are_kept() {
        let body = r#"{"text":"看這張","attachments":[{"kind":"image","image":"iVBORw0KGgo=","text":"","panel":null,"nodeKey":"","note":""}]}"#;
        let item = feedback_from(body.as_bytes(), Path::new("連接埠 5173")).unwrap();
        assert_eq!(item["attachments"][0]["kind"], "image");
        assert_eq!(item["attachments"][0]["image"], "iVBORw0KGgo=");
    }

    #[test]
    fn a_tunnel_counts_as_ended_unless_its_process_is_known_to_run() {
        assert!(!has_ended::<i32>(&Ok(None)), "還在跑");
        assert!(has_ended(&Ok(Some(0))), "已經結束");
        assert!(has_ended::<i32>(&Err(std::io::Error::other("查不到"))), "查不到也當作不在");
    }

    #[test]
    fn guard_waits_a_minute_between_tunnels() {
        let guard = Guard { last_created_at: 100_000, ..Guard::default() };
        assert_eq!(guard_refusal(guard, 100_000 + 59_500, Provider::Cloudflare).as_deref(), Some("公開網址剛建過，為了不被 Cloudflare 擋，請再等 1 秒"));
        assert_eq!(guard_refusal(guard, 100_000 + MIN_CREATE_GAP_MS, Provider::Cloudflare), None);
        assert_eq!(guard_refusal(Guard::default(), 1_700_000_000_000, Provider::Cloudflare), None);
        // 兩家各算各的
        assert_eq!(guard_refusal(guard, 100_000 + 1_000, Provider::Dev), None);
        let dev = Guard { dev_last_created_at: 100_000, ..Guard::default() };
        assert_eq!(guard_refusal(dev, 100_000 + 59_500, Provider::Dev).as_deref(), Some("公開網址剛建過，為了不被 Dev Tunnels 擋，請再等 1 秒"));
    }

    #[test]
    fn guard_locks_after_rate_limit() {
        let guard = Guard { locked_until: 10 * 60 * 1000, ..Guard::default() };
        assert!(guard_refusal(guard, 1, Provider::Cloudflare).is_some_and(|reason| reason.contains("429") && reason.contains("約 10 分鐘後再試")));
        assert_eq!(guard_refusal(guard, 10 * 60 * 1000, Provider::Cloudflare), None);
        // Cloudflare 的 429 不擋 Dev Tunnels
        assert_eq!(guard_refusal(guard, 5 * 60 * 1000, Provider::Dev), None);
    }

    #[test]
    fn dns_query_asks_for_the_a_record() {
        let query = dns_query("calm-river.trycloudflare.com");
        assert_eq!(&query[..12], &[0x50, 0x41, 0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0]);
        assert_eq!(&query[12..23], b"\x0acalm-river");
        assert_eq!(&query[query.len() - 5..], &[0, 0, 1, 0, 1]);
    }

    #[test]
    fn dns_answer_needs_same_id_no_error_and_records() {
        let header = |id: [u8; 2], rcode: u8, answers: u8| vec![id[0], id[1], 0x81, 0x80 | rcode, 0, 1, 0, answers, 0, 0, 0, 0];
        assert!(has_answer(&header(DNS_QUERY_ID, 0, 2)));
        assert!(!has_answer(&header(DNS_QUERY_ID, 3, 0)));
        assert!(!has_answer(&header(DNS_QUERY_ID, 0, 0)));
        assert!(!has_answer(&header([0, 0], 0, 1)));
        assert!(!has_answer(&[0x50]));
    }

    #[test]
    fn finds_the_tunnel_url_in_cloudflared_output() {
        let line = "2026-01-01T00:00:00Z INF |  https://calm-river-1234.trycloudflare.com                                |";
        assert_eq!(url_in(line).as_deref(), Some("https://calm-river-1234.trycloudflare.com"));
        assert_eq!(url_in("INF Requesting new quick Tunnel on trycloudflare.com..."), None);
        assert_eq!(url_in("visit https://developers.cloudflare.com/ for docs"), None);
    }

    #[test]
    fn finds_where_the_local_port_listens() {
        let ipv6 = TcpListener::bind("[::1]:0");
        if let Ok(listener) = ipv6 {
            let port = listener.local_addr().unwrap().port();
            assert_eq!(local_target(port).unwrap(), format!("http://[::1]:{port}"));
        }
        let ipv4 = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = ipv4.local_addr().unwrap().port();
        assert_eq!(local_target(port).unwrap(), format!("http://127.0.0.1:{port}"));
        drop(ipv4);
        assert!(local_target(port).is_err());
    }

    #[test]
    fn failure_reason_is_readable() {
        assert!(explain_failure("quick tunnel provisioning failed with status 429: [10000] Tunnelstore request failed").contains("停 10 分鐘"));
        assert!(explain_failure("failed to dial edge").contains("failed to dial edge"));
        assert!(!explain_failure("").is_empty());
    }

    #[test]
    fn only_the_page_and_feedback_are_served() {
        assert_eq!(wanted("GET / HTTP/1.1\r\nHost: x\r\n"), Wanted::Page);
        assert_eq!(wanted("GET /index.html?x=1 HTTP/1.1\r\n"), Wanted::Page);
        assert_eq!(wanted("POST /feedback HTTP/1.1\r\n"), Wanted::Feedback);
        assert_eq!(wanted("GET /other.html HTTP/1.1\r\n"), Wanted::Nothing);
        assert_eq!(wanted("GET /../secret HTTP/1.1\r\n"), Wanted::Nothing);
        assert_eq!(wanted("POST / HTTP/1.1\r\n"), Wanted::Nothing);
        assert_eq!(wanted("GET /feedback HTTP/1.1\r\n"), Wanted::Nothing);
        assert_eq!(wanted(""), Wanted::Nothing);
    }

    #[test]
    fn widget_goes_before_the_closing_body_tag() {
        let page = with_widget("<html><body><p>hi</p></BODY></html>", "");
        assert!(page.starts_with("<html><body><p>hi</p><script>") && page.ends_with("</script></BODY></html>"));
        assert!(with_widget("<p>no body</p>", "").starts_with("<p>no body</p><script>"));
    }

    #[test]
    fn feedback_is_plain_text_with_limits() {
        let page = Path::new("page.html");
        let item = feedback_from(r#"{"name":"  小明\u0007  ","text":"第一行\n第二行\u0000","extra":"ignored"}"#.as_bytes(), page).unwrap();
        assert_eq!(item["name"], "小明");
        assert_eq!(item["text"], "第一行\n第二行");
        assert!(item.get("extra").is_none());
        assert!(feedback_from(br#"{"text":"   "}"#, page).is_none());
        // 只有頁面上的選擇與評論、沒打字也收
        let answers = feedback_from("{\"text\":\"\",\"reply\":\"# Re: 標題\\n- 選了 A\"}".as_bytes(), page).unwrap();
        assert_eq!(answers["reply"], "# Re: 標題\n- 選了 A");
        assert!(feedback_from(b"not json", page).is_none());
        let long = format!(r#"{{"text":"{}"}}"#, "字".repeat(MAX_FEEDBACK_TEXT_CHARS + 50));
        assert_eq!(feedback_from(long.as_bytes(), page).unwrap()["text"].as_str().unwrap().chars().count(), MAX_FEEDBACK_TEXT_CHARS);
    }

    #[test]
    fn page_server_returns_the_file_and_nothing_else() {
        let dir = std::env::temp_dir().join(format!("pa-tunnel-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let page = dir.join("page.html");
        std::fs::write(&page, "<h1>hello</h1>").unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let served = page.clone();
        let server = std::thread::spawn(move || serve_page(listener, &served, "", &flag, None));
        let fetch = |request: &str| {
            let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
            stream.write_all(request.as_bytes()).unwrap();
            let mut answer = String::new();
            stream.read_to_string(&mut answer).unwrap();
            answer
        };
        let ok = fetch("GET / HTTP/1.1\r\nHost: x\r\n\r\n");
        assert!(ok.starts_with("HTTP/1.1 200") && ok.contains("<h1>hello</h1><script>") && ok.contains("no-store"));
        assert!(fetch("GET /page.html HTTP/1.1\r\n\r\n").starts_with("HTTP/1.1 404"));
        // 頁面改了：下一次連進來拿到新的內容
        std::fs::write(&page, "<h1>changed</h1>").unwrap();
        assert!(fetch("GET / HTTP/1.1\r\n\r\n").contains("<h1>changed</h1>"));
        // 留言：收下來、回 200；空的留言不收
        let body = r#"{"name":"訪客","text":"看起來不錯"}"#;
        let posted = fetch(&format!("POST /feedback HTTP/1.1\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", body.len()));
        assert!(posted.starts_with("HTTP/1.1 200"));
        assert!(page_feedback_list().iter().any(|item| item["text"] == "看起來不錯" && item["name"] == "訪客"));
        assert!(fetch("POST /feedback HTTP/1.1\r\nContent-Length: 11\r\n\r\n{\"text\":\"\"}").starts_with("HTTP/1.1 400"));
        stop.store(true, Ordering::SeqCst);
        server.join().unwrap();
        std::fs::remove_dir_all(&dir).ok();
    }
}
