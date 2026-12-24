//! pixel-agents 的後端：內建的 Rust server（crates/server），在這個程序裡跑、自己聽對外的埠。
//! 以前的 Node 版（子程序＋gateway 轉送）在 2026-12 拿掉了（docs/takeover-node-removal.md）。
//!
//! 多開與 quick-swap：埠上已經是工坊的 server 時，這個程序只當客戶端連過去（[`plan_port`]），不開自己的。
//! server 的狀態（`RunningServer`、終端機）只在開它的那個程序裡；開 server 的程序關視窗時若還有別的工坊開著，
//! 會留在背景等它們都關了才結束（main.rs 的 `RunEvent::ExitRequested`、instances.rs），所以不必交接。
//! 限制：quick-swap 換到新版的只有畫面與工坊本體，server 一直是舊版的程式，要全部關掉重開才會換。
//! 工坊要在程序內呼叫 server（`pixel_agents_server::client::*`）的功能，只有開 server 的那個程序拿得到，
//! 當客戶端的程序要改經 `/ws`。
//!
//! 關閉要 await（等終端機子程序結束、刪登記檔），在 `RunEvent::Exit` 呼叫 [`shutdown`]，最多等 [`SHUTDOWN_LIMIT`]。
//!
//! server 跑在自己專屬的 tokio runtime（[`server_runtime`]）上，不跟工坊的 Tauri 指令共用 worker 與阻塞執行緒池：
//! 工坊有些指令會在 worker 上做阻塞的事，共用時曾經讓 `/ws` 的請求超過 12 秒沒回應（以前 Node 是另一個程序，不會互相影響）。
//! crates/server 的 World 執行緒在 `http::start` 裡用 `Handle::current()` 拿計時器用的 runtime，
//! 所以 `start` 一定要在這個 runtime 上跑，不能在 Tauri 的 runtime 上 await。

use std::{
    net::{SocketAddr, TcpStream},
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};

use pixel_agents_server::{
    core::paths::AppPaths,
    http::{self, RunningServer, ServerOptions},
};
use tauri::{AppHandle, Manager};

/// Claude 的 hook 與狀態列執行的小程式（crates/server 的 [[bin]]）；server 會把它複製到 ~/.pixel-agents/hooks/
pub use pixel_agents_server::hooks::claude::constants::HOOK_BINARY_NAME;

/// 由環境變數指定 hook 的除錯紀錄位置（server 會寫進登記檔轉交給 hook 程式）
const DEBUG_LOG_ENV: &str = "PIXEL_AGENTS_DEBUG_LOG";

/// 關閉時最多等多久：server 自己等 HTTP 收尾最多 SERVE_DRAIN_TIMEOUT，再留一點時間給終端機子程序結束。
/// 超過就放手讓程式結束（Windows 上 Job 會收掉剩下的子程序；登記檔留著，下次啟動會清）
pub const SHUTDOWN_LIMIT: Duration = Duration::from_secs(http::SERVE_DRAIN_TIMEOUT.as_secs() + 3);

// ---- 埠 ----

/// 探一次 TCP 連線最多等多久
const CONNECT_TIMEOUT: Duration = Duration::from_millis(200);
/// 問 /api/health 最多等多久：太短會把忙碌中的工坊誤認成別的程式、不給多開（曾經量到 server 超過 12 秒沒回應）；
/// 只有對方接了連線卻不回話時才會真的等這麼久
const HEALTH_TIMEOUT: Duration = Duration::from_secs(15);

/// 埠上現在是什麼
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PortState {
    Free,
    /// 工坊的 server（另一個工坊視窗；也可能是舊版工坊的 Node server，quick-swap 從舊版換上來時就是這樣）
    Workshop,
    /// 別的程式佔著
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortPlan {
    /// 自己開 server
    StartOwn,
    /// 連到已經在跑的工坊 server，不接管、關閉時也不停它
    UseExisting,
    /// 不開也不連，畫面顯示原因
    Refuse(String),
}

/// 埠的狀態 → 怎麼做（純計算）
pub fn plan_port(port: u16, state: PortState) -> PortPlan {
    match state {
        PortState::Free => PortPlan::StartOwn,
        PortState::Workshop => PortPlan::UseExisting,
        PortState::Other => PortPlan::Refuse(format!(
            "127.0.0.1:{port} 被別的程式佔走了（不是工坊的 server），工坊開不起來。請關掉佔用這個埠的程式後再開工坊。"
        )),
    }
}

/// `/api/health` 的回應是不是工坊的 server（純計算）。
/// Rust 與以前的 Node 版都回 `{ status: "ok", uptime: <秒>, pid }`；三個欄位都對才算，隨便一個回 200 的服務不會被當成工坊
pub fn is_workshop_health(body: &str) -> bool {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(body) else { return false };
    value["status"] == "ok" && value["uptime"].is_u64() && value["pid"].is_u64()
}

fn fetch_health(port: u16) -> Option<String> {
    // 不走代理：ureq 預設會讀 HTTP_PROXY，使用者設了的話連本機也會繞出去，變成「埠被別的程式佔走」
    let agent: ureq::Agent = ureq::Agent::config_builder().proxy(None).timeout_global(Some(HEALTH_TIMEOUT)).build().into();
    let mut response = agent.get(format!("http://127.0.0.1:{port}/api/health")).call().ok()?;
    response.body_mut().read_to_string().ok()
}

/// 看埠上是誰（阻塞的 I/O：連線最多 CONNECT_TIMEOUT、問 health 最多 HEALTH_TIMEOUT，呼叫端放在 spawn_blocking）
pub fn probe_port(port: u16) -> PortState {
    if TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), CONNECT_TIMEOUT).is_err() {
        return PortState::Free;
    }
    match fetch_health(port) {
        Some(body) if is_workshop_health(&body) => PortState::Workshop,
        _ => PortState::Other,
    }
}

// ---- 前端檔案與 hook 程式的位置 ----

/// 內嵌套件解開後的版面（scripts/build-server-bundle.py 寫的）
const BUNDLE_DIST_DIR: &str = "dist";
const BUNDLE_BIN_DIR: &str = "bin";

/// 可能放著檔案的地方，依優先順序
pub struct FileLayout<'a> {
    /// 打包版：主程式內嵌的 server 套件解開的資料夾
    pub bundle_dir: Option<&'a Path>,
    /// 主程式所在的資料夾：開發版 `cargo build -p pixel-agents-server --bin pixel-agents-hook` 會把 hook 程式編到這裡
    pub exe_dir: Option<&'a Path>,
    /// 開發版：`<CARGO_MANIFEST_DIR>/frontend/dist`（在 frontend/ 跑 npm run build 建出來的）
    pub dev_dist: Option<&'a Path>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ServerFiles {
    /// 裡面有 `webview/`（前端）與 `assets/`（內建素材）
    pub dist_root: PathBuf,
    /// None：找不到 hook 程式，server 不安裝 hook（畫面照常，但 agent 狀態只能靠讀對話紀錄）
    pub hook_binary: Option<PathBuf>,
}

/// 版面用 server 自己的定義（static_dir、bundled_assets_dir），兩邊不會各記一份資料夾名稱
fn is_dist_root(path: &Path) -> bool {
    http::static_dir(path).join("index.html").is_file() && http::bundled_assets_dir(path).is_dir()
}

/// 依 [`FileLayout`] 的順序找前端；一個都找不到就回錯誤（列出找過的地方）
pub fn locate_dist(layout: &FileLayout) -> Result<PathBuf, String> {
    let candidates: Vec<PathBuf> = layout
        .bundle_dir
        .map(|dir| dir.join(BUNDLE_DIST_DIR))
        .into_iter()
        .chain(layout.dev_dist.map(Path::to_path_buf))
        .collect();
    candidates.iter().find(|path| is_dist_root(path)).cloned().ok_or_else(|| {
        let tried: Vec<String> = candidates.iter().map(|path| path.display().to_string()).collect();
        let tried = if tried.is_empty() { "（這個執行檔沒有內嵌前端，也不是開發版）".to_string() } else { tried.join("、") };
        format!("找不到 pixel-agents 的前端（要有 webview/index.html 與 assets/）。找過：{tried}")
    })
}

/// 依 [`FileLayout`] 的順序找 hook 程式；找不到回 None
pub fn locate_hook(layout: &FileLayout) -> Option<PathBuf> {
    layout
        .bundle_dir
        .map(|dir| dir.join(BUNDLE_BIN_DIR))
        .into_iter()
        .chain(layout.exe_dir.map(Path::to_path_buf))
        .map(|dir| dir.join(HOOK_BINARY_NAME))
        .find(|path| path.is_file())
}

pub fn locate_files(layout: &FileLayout) -> Result<ServerFiles, String> {
    Ok(ServerFiles { dist_root: locate_dist(layout)?, hook_binary: locate_hook(layout) })
}

// ---- 內嵌的 server 套件（打包版）----

/// scripts/build-server-bundle.py 打好的 server-bundle.zip（前端＋hook 程式）；PA_SERVER_BUNDLE_ZIP 有設才內嵌（見 build.rs）。
/// 不用 Tauri 的 resources：免安裝版是單一 exe，沒有放資源的資料夾
#[cfg(pa_server_bundle)]
const SERVER_BUNDLE_ZIP: Option<&[u8]> = Some(include_bytes!(env!("PA_SERVER_BUNDLE_ZIP_ABS")));
#[cfg(not(pa_server_bundle))]
const SERVER_BUNDLE_ZIP: Option<&[u8]> = None;
const SERVER_BUNDLE_DIR: &str = "server-bundle";

/// 解開內嵌的套件；沒內嵌（開發版）回 Ok(None)。不清舊版本：舊版工坊可能還開著 server、正從它的資料夾送網頁
fn extract_server_bundle(app_dir: Option<&Path>) -> Result<Option<PathBuf>, String> {
    let Some(bytes) = SERVER_BUNDLE_ZIP else {
        return Ok(None);
    };
    let app_dir = app_dir.ok_or("找不到小程式資料夾，沒地方解開內嵌的 server 檔案")?;
    let root = app_dir.join(SERVER_BUNDLE_DIR);
    crate::bundled_archive::ensure_extracted(crate::bundled_archive::Extract { bytes, root: &root }).map(Some)
}

fn dev_dist() -> Option<PathBuf> {
    cfg!(debug_assertions).then(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("frontend").join("dist"))
}

/// 解開內嵌套件（第一次）後的檔案位置。會碰檔案，呼叫端放在 spawn_blocking
pub struct Located {
    bundle_dir: Option<PathBuf>,
    exe_dir: Option<PathBuf>,
    dev_dist: Option<PathBuf>,
}

impl Located {
    pub fn layout(&self) -> FileLayout<'_> {
        FileLayout { bundle_dir: self.bundle_dir.as_deref(), exe_dir: self.exe_dir.as_deref(), dev_dist: self.dev_dist.as_deref() }
    }
}

pub fn locate(app_dir: Option<&Path>) -> Result<Located, String> {
    Ok(Located {
        bundle_dir: extract_server_bundle(app_dir)?,
        exe_dir: std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf)),
        dev_dist: dev_dist(),
    })
}

/// 自己開了 server、而且沒有別的工坊開著時才清（呼叫端確認）：只看埠不夠，用 PIXEL_AGENTS_APP_PORT 換了埠的開發版
/// 會跟正式版共用這個資料夾，清掉的可能是正式版的 server 正在用的檔案。
/// 清的東西：舊版本解開的 server 套件、以前 Node 版留下的 `server`、`server-installing`（npm 裝的 pixel-agents）與 `runtime`（內附的 Node）。
/// 刪不掉的（還有程式在用）留著，下次再清
pub fn remove_leftovers(app_dir: &Path, located: &Located) {
    if let Some(keep) = located.bundle_dir.as_deref() {
        crate::bundled_archive::remove_other_versions_of(keep);
    }
    ["server", "server-installing", "runtime"].iter().map(|name| app_dir.join(name)).filter(|dir| dir.is_dir()).for_each(|dir| {
        if let Err(e) = std::fs::remove_dir_all(&dir) {
            eprintln!("[backend] 清不掉以前 Node 版留下的 {}：{e}", dir.display());
        }
    });
}

// ---- 啟動與關閉 ----

/// server 專屬 runtime 的 worker 數：server 的工作多半是 I/O 等待，重的讀檔走阻塞池，不必佔滿 CPU
const SERVER_WORKER_THREADS: usize = 4;
/// 阻塞池上限（tokio 預設 512）：讀對話紀錄、設定檔、終端機的阻塞工作都在這裡，限制住免得資料量大時開出幾百條執行緒
const SERVER_MAX_BLOCKING_THREADS: usize = 64;
/// 關閉 runtime 時最多再等阻塞池裡還沒結束的工作多久（server.shutdown 已經等過該等的）
const RUNTIME_SHUTDOWN_GRACE: Duration = Duration::from_secs(1);

fn server_runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(SERVER_WORKER_THREADS)
        .max_blocking_threads(SERVER_MAX_BLOCKING_THREADS)
        .thread_name("pa-server")
        .enable_all()
        .build()
}

struct Running {
    server: RunningServer,
    /// server 專屬的 runtime。只能在不是 async 的地方收（[`shutdown`] 在主執行緒），在 async 裡 drop 會 panic
    runtime: tokio::runtime::Runtime,
    /// 把自己放進 kill-on-close 的 Job（Windows）：關閉逾時或當掉時，終端機裡的 claude 也會跟著結束。
    /// None：建不起來（已記 log），少了這層保險但 server 照常用
    process_tree: Option<crate::platform::ProcessTreeGuard>,
}

/// Tauri state：自己開的內建 server 與它的 runtime。之後工坊要在程序內直接呼叫 server（`pixel_agents_server::client::*`）就從這裡拿 context，
/// 而且要在 `runtime` 上跑，不要丟到 Tauri 的 runtime
#[derive(Default)]
pub struct EmbeddedServer(Mutex<Option<Running>>);

pub struct EmbeddedStart {
    pub port: u16,
    pub home: PathBuf,
    pub files: ServerFiles,
}

/// 在 Tauri 的 async runtime 上啟動內建 server，放進 state，回傳主畫面網址要帶的 token。
/// 埠要先由呼叫端確認沒人在聽（[`plan_port`]）；回來時已經綁好埠
pub async fn start(app: &AppHandle, request: EmbeddedStart) -> Result<String, String> {
    let EmbeddedStart { port, home, files } = request;
    if files.hook_binary.is_none() {
        eprintln!("[backend] 找不到 {HOOK_BINARY_NAME}，這次不安裝 Claude hook（開發版要先 cargo build -p pixel-agents-server --bin pixel-agents-hook）");
    }
    let options = ServerOptions {
        port,
        paths: AppPaths::new(home.clone()),
        dist_root: files.dist_root,
        // 主機資料夾（server 的 cwd 概念）一直是家目錄
        host_directory: home,
        hook_binary_source: files.hook_binary,
        debug_log: std::env::var(DEBUG_LOG_ENV).ok(),
    };
    let runtime = server_runtime().map_err(|e| format!("建不了 server 的執行環境：{e}"))?;
    // 在 server 自己的 runtime 上啟動（JoinHandle 在別的 runtime 上 await 沒問題）；
    // 另外 spawn 一層也讓 server 某個區塊 panic 時變成錯誤訊息顯示在畫面上，不會卡在載入中
    let started = runtime.spawn(http::start(options)).await;
    let server = match started {
        Ok(Ok(server)) => server,
        failed => {
            // 這裡是 async 環境，不能 drop runtime（會 panic）；shutdown_background 不等、可以在這裡用
            runtime.shutdown_background();
            return Err(match failed {
                Err(e) => format!("內建 server 啟動時當掉了：{e}"),
                Ok(Err(e)) => format!("內建 server 啟動失敗：{e}"),
                Ok(Ok(_)) => unreachable!(),
            });
        }
    };
    let token = server.token.clone();
    // server 開成功之後才建 Job：Job 的 handle 一放掉，Job 裡的程序（含工坊自己）都會被結束，
    // 先建的話啟動失敗時 return 會把工坊自己收掉，錯誤訊息都來不及顯示。
    // 晚建不會漏：終端機是頁面連上之後才開的，之後開的子程序都會在 Job 裡
    let process_tree = crate::platform::prepare()
        .inspect_err(|e| eprintln!("[backend] 建不了 Job，工坊異常結束時終端機子程序可能殘留：{e}"))
        .ok();
    let state = app.state::<EmbeddedServer>();
    // 鎖壞了（別的執行緒拿著鎖時 panic）也照樣放進去：server 已經在跑，丟掉它就沒人能在結束時關它
    let mut slot = state.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    *slot = Some(Running { server, runtime, process_tree });
    Ok(token)
}

/// 這個程序有沒有開著內建 server（多開時決定關視窗後要不要留在背景）
pub fn is_running(app: &AppHandle) -> bool {
    app.try_state::<EmbeddedServer>()
        .is_some_and(|state| state.0.lock().map(|slot| slot.is_some()).unwrap_or(false))
}

/// 接下來要開新的工坊接手、自己結束：讓新的不會跟著自己一起被收掉。沒開 server（只是客戶端）就沒有 Job，不用做事
pub fn let_children_outlive(app: &AppHandle) -> Result<(), String> {
    let Some(state) = app.try_state::<EmbeddedServer>() else { return Ok(()) };
    let slot = state.0.lock().map_err(|e| e.to_string())?;
    slot.as_ref().and_then(|running| running.process_tree.as_ref()).map_or(Ok(()), |tree| tree.let_children_outlive())
}

/// 關掉內建 server，最多等 SHUTDOWN_LIMIT。沒開過、已經關過都直接回來。
/// 在 RunEvent::Exit（主執行緒、不在 tokio 裡）呼叫，所以可以 block_on
pub fn shutdown(app: &AppHandle) {
    let Some(state) = app.try_state::<EmbeddedServer>() else { return };
    let Some(Running { server, runtime, process_tree }) = state.0.lock().ok().and_then(|mut slot| slot.take()) else { return };
    // 在 server 自己的 runtime 上關。timeout 要在 runtime 裡面建立（它一建立就要找計時器），所以包進 async 區塊
    let finished = runtime.block_on(async { tokio::time::timeout(SHUTDOWN_LIMIT, server.shutdown()).await });
    if finished.is_err() {
        eprintln!("[backend] 內建 server {} 秒內沒關完，直接結束", SHUTDOWN_LIMIT.as_secs());
    }
    // 收掉 runtime：阻塞池裡還卡著的工作最多再等一下就放手
    runtime.shutdown_timeout(RUNTIME_SHUTDOWN_GRACE);
    // 最後才放掉 Job：Windows 上它一關，Job 裡剩下的程序（含自己）都會結束
    drop(process_tree);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_workshop_server_is_joined_and_anything_else_is_refused() {
        assert_eq!(plan_port(3199, PortState::Free), PortPlan::StartOwn);
        assert_eq!(plan_port(3199, PortState::Workshop), PortPlan::UseExisting);
        let PortPlan::Refuse(reason) = plan_port(3199, PortState::Other) else { panic!("別的程式佔的埠不能連過去") };
        assert!(reason.contains("3199"), "{reason}");
    }

    #[test]
    fn only_the_workshop_health_reply_counts_as_a_workshop_server() {
        assert!(is_workshop_health(r#"{"status":"ok","uptime":12,"pid":4321}"#));
        // 以前的 Node 版欄位一樣（quick-swap 從舊版換上來時連的是它）
        assert!(is_workshop_health(r#"{ "status": "ok", "uptime": 0, "pid": 1 }"#));
        assert!(!is_workshop_health(r#"{"status":"ok"}"#));
        assert!(!is_workshop_health(r#"{"status":"healthy","uptime":1,"pid":1}"#));
        assert!(!is_workshop_health(r#"{"status":"ok","uptime":"1","pid":1}"#));
        assert!(!is_workshop_health("<!doctype html><title>Vite</title>"));
        assert!(!is_workshop_health(""));
    }

    /// 開一個只回一次固定內容的假 HTTP 服務（探埠會先連一次、再連一次問 health）
    fn fake_http(body: &'static str) -> u16 {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().take(2).flatten() {
                let mut request = [0u8; 1024];
                if stream.read(&mut request).unwrap_or(0) > 0 {
                    let _ = write!(stream, "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
                }
            }
        });
        port
    }

    #[test]
    fn probing_tells_a_workshop_from_another_program_and_a_free_port() {
        assert_eq!(probe_port(fake_http(r#"{"status":"ok","uptime":3,"pid":42}"#)), PortState::Workshop);
        assert_eq!(probe_port(fake_http("<h1>dev server</h1>")), PortState::Other);
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        assert_eq!(probe_port(free), PortState::Free);
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("pa-backend-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn make_dist(dir: &Path) {
        fs::create_dir_all(dir.join("webview")).unwrap();
        fs::write(dir.join("webview").join("index.html"), b"<!doctype html>").unwrap();
        fs::create_dir_all(dir.join("assets")).unwrap();
    }

    #[test]
    fn packaged_bundle_wins_over_the_dev_checkout() {
        let root = temp_dir("bundle");
        let bundle = root.join("server-bundle").join("id");
        make_dist(&bundle.join("dist"));
        fs::create_dir_all(bundle.join("bin")).unwrap();
        fs::write(bundle.join("bin").join(HOOK_BINARY_NAME), b"hook").unwrap();
        let exe_dir = root.join("exe");
        fs::create_dir_all(&exe_dir).unwrap();
        fs::write(exe_dir.join(HOOK_BINARY_NAME), b"other hook").unwrap();
        let dev = root.join("dev-dist");
        make_dist(&dev);

        let files = locate_files(&FileLayout { bundle_dir: Some(&bundle), exe_dir: Some(&exe_dir), dev_dist: Some(&dev) }).unwrap();
        assert_eq!(files, ServerFiles { dist_root: bundle.join("dist"), hook_binary: Some(bundle.join("bin").join(HOOK_BINARY_NAME)) });
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn dev_build_uses_the_checkout_and_the_hook_next_to_the_exe() {
        let root = temp_dir("dev");
        let exe_dir = root.join("target-debug");
        fs::create_dir_all(&exe_dir).unwrap();
        fs::write(exe_dir.join(HOOK_BINARY_NAME), b"hook").unwrap();
        let dev = root.join("frontend").join("dist");
        make_dist(&dev);

        let files = locate_files(&FileLayout { bundle_dir: None, exe_dir: Some(&exe_dir), dev_dist: Some(&dev) }).unwrap();
        assert_eq!(files, ServerFiles { dist_root: dev, hook_binary: Some(exe_dir.join(HOOK_BINARY_NAME)) });
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_hook_is_allowed_but_missing_frontend_is_an_error() {
        let root = temp_dir("missing");
        let dev = root.join("dist");
        make_dist(&dev);
        let files = locate_files(&FileLayout { bundle_dir: None, exe_dir: Some(&root), dev_dist: Some(&dev) }).unwrap();
        assert_eq!(files.hook_binary, None);

        // 只有 webview、沒有 assets（例如只建了前端）不算
        let half = root.join("half");
        fs::create_dir_all(half.join("webview")).unwrap();
        fs::write(half.join("webview").join("index.html"), b"x").unwrap();
        let error = locate_files(&FileLayout { bundle_dir: None, exe_dir: None, dev_dist: Some(&half) }).unwrap_err();
        assert!(error.contains(&half.display().to_string()), "{error}");
        assert!(locate_files(&FileLayout { bundle_dir: None, exe_dir: None, dev_dist: None }).is_err());
        // 當客戶端時只要 hook：前端找不到也拿得到 hook
        let exe_dir = root.join("exe");
        fs::create_dir_all(&exe_dir).unwrap();
        fs::write(exe_dir.join(HOOK_BINARY_NAME), b"hook").unwrap();
        let layout = FileLayout { bundle_dir: None, exe_dir: Some(&exe_dir), dev_dist: None };
        assert_eq!(locate_hook(&layout), Some(exe_dir.join(HOOK_BINARY_NAME)));
        let _ = fs::remove_dir_all(&root);
    }
}
