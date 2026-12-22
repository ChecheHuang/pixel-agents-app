//! pixel-agents 的後端怎麼起來：Node（預設：子程序＋gateway.rs 轉送，程式在 main.rs 的 spawn_server 一帶），
//! 或內建的 Rust server（crates/server，在這個程序裡跑，自己聽對外的埠，不經 gateway）。
//!
//! ⚠️ 暫時的鷹架：`PIXEL_AGENTS_BACKEND=rust` 只是為了驗證 Rust 後端。已經決定驗證通過就直接刪掉 Node 路徑與這個開關
//! （docs/takeover-plan.md「Node 不留後路」；要刪什麼列在 docs/takeover-node-removal.md），所以不要在這上面長功能，
//! 也不要讓使用者依賴它。
//!
//! 內建 server 跟 Node 版的差別（呼叫端要知道的）：
//! - server 的狀態在這個程序裡（`RunningServer` 放在 Tauri state），別的工坊程序拿不到也接不走。
//!   所以埠已經有人在聽時不「沿用」，直接拒絕並說明原因（見 [`plan_port`]），免得以為在測 Rust、其實連到別人的 server。
//! - 關閉要 await（等終端機子程序結束、刪登記檔），在 `RunEvent::Exit` 呼叫 [`shutdown`]，最多等 [`SHUTDOWN_LIMIT`]。

use std::{
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::Duration,
};

use pixel_agents_server::{
    core::paths::AppPaths,
    http::{self, RunningServer, ServerOptions},
};
use tauri::{AppHandle, Manager};

pub const BACKEND_ENV: &str = "PIXEL_AGENTS_BACKEND";
const EMBEDDED_VALUE: &str = "rust";
/// 跟 Node 版一樣由環境變數指定 hook 的除錯紀錄位置（server 會寫進登記檔轉交給 hook 程式）
const DEBUG_LOG_ENV: &str = "PIXEL_AGENTS_DEBUG_LOG";

/// 關閉時最多等多久：server 自己等 HTTP 收尾最多 SERVE_DRAIN_TIMEOUT，再留一點時間給終端機子程序結束。
/// 超過就放手讓程式結束（Windows 上 Job 會收掉剩下的子程序；登記檔留著，下次啟動會清）
pub const SHUTDOWN_LIMIT: Duration = Duration::from_secs(http::SERVE_DRAIN_TIMEOUT.as_secs() + 3);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Node,
    Embedded,
}

/// 環境變數的值 → 用哪個後端；只有 `rust`（不分大小寫）是內建的，其他（含沒設）都是 Node（純計算）
pub fn parse(value: Option<&str>) -> Backend {
    match value {
        Some(text) if text.trim().eq_ignore_ascii_case(EMBEDDED_VALUE) => Backend::Embedded,
        _ => Backend::Node,
    }
}

/// 啟動時讀一次就固定：中途改環境變數不該讓同一個程序前後用不同的後端
pub fn selected() -> Backend {
    static SELECTED: OnceLock<Backend> = OnceLock::new();
    *SELECTED.get_or_init(|| parse(std::env::var(BACKEND_ENV).ok().as_deref()))
}

// ---- 埠 ----

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PortPlan {
    /// 自己開 server
    StartOwn,
    /// 埠上已經有 server（別的工坊或手動跑的 npx）：直接連它，不接管、關閉時也不停它
    UseExisting,
    /// 不開也不連，畫面顯示原因
    Refuse(String),
}

pub struct PortCheck {
    pub backend: Backend,
    pub port: u16,
    pub is_port_served: bool,
}

/// 埠上已經有人時怎麼辦（純計算）。
/// Node：沿用（多開與 quick-swap 靠這個：新開的工坊連到舊的那個的 server，舊的關視窗後留在背景，見 instances.rs）。
/// 內建：拒絕。在聽的可能是 Node 版或另一個工坊程序裡的 Rust server，這個程序分不出來，也拿不到它的 `RunningServer`；
/// 連過去會看起來能用，但測到的不是自己的後端
pub fn plan_port(PortCheck { backend, port, is_port_served }: PortCheck) -> PortPlan {
    match (backend, is_port_served) {
        (_, false) => PortPlan::StartOwn,
        (Backend::Node, true) => PortPlan::UseExisting,
        (Backend::Embedded, true) => PortPlan::Refuse(format!(
            "127.0.0.1:{port} 已經有 server 在聽（另一個工坊視窗，或其他程式）。{BACKEND_ENV}={EMBEDDED_VALUE} 的內建 server \
             在自己的程序裡跑，不能沿用別人的 server。請先關掉其他工坊，或用開發版加上 PIXEL_AGENTS_APP_PORT 換一個埠再開。"
        )),
    }
}

// ---- 前端檔案與 hook 程式的位置 ----

/// Claude 的 hook 與狀態列執行的小程式（crates/server 的 [[bin]]）；server 會把它複製到 ~/.pixel-agents/hooks/
pub const HOOK_BINARY_NAME: &str = if cfg!(windows) { "pixel-agents-hook.exe" } else { "pixel-agents-hook" };
/// 內嵌套件解開後的版面（scripts/build-server-bundle.py 寫的）
const BUNDLE_DIST_DIR: &str = "dist";
const BUNDLE_BIN_DIR: &str = "bin";

/// 可能放著檔案的地方，依優先順序
pub struct FileLayout<'a> {
    /// 打包版：主程式內嵌的 server 套件解開的資料夾
    pub bundle_dir: Option<&'a Path>,
    /// 主程式所在的資料夾：開發版 `cargo build -p pixel-agents-server --bin pixel-agents-hook` 會把 hook 程式編到這裡
    pub exe_dir: Option<&'a Path>,
    /// 開發版：`<CARGO_MANIFEST_DIR>/pixel-agents/dist`（子模組自己建出來的）
    pub dev_dist: Option<&'a Path>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ServerFiles {
    /// 裡面有 `webview/`（前端）與 `assets/`（內建素材），跟 npm 套件的 `dist/` 同樣的版面
    pub dist_root: PathBuf,
    /// None：找不到 hook 程式，server 不安裝 hook（畫面照常，但 agent 狀態只能靠讀對話紀錄）
    pub hook_binary: Option<PathBuf>,
}

/// 版面用 server 自己的定義（static_dir、bundled_assets_dir），兩邊不會各記一份資料夾名稱
fn is_dist_root(path: &Path) -> bool {
    http::static_dir(path).join("index.html").is_file() && http::bundled_assets_dir(path).is_dir()
}

/// 依 [`FileLayout`] 的順序找前端與 hook 程式；前端一個都找不到就回錯誤（列出找過的地方）
pub fn locate_files(layout: FileLayout) -> Result<ServerFiles, String> {
    let dist_candidates: Vec<PathBuf> = layout
        .bundle_dir
        .map(|dir| dir.join(BUNDLE_DIST_DIR))
        .into_iter()
        .chain(layout.dev_dist.map(Path::to_path_buf))
        .collect();
    let dist_root = dist_candidates.iter().find(|path| is_dist_root(path)).cloned().ok_or_else(|| {
        let tried: Vec<String> = dist_candidates.iter().map(|path| path.display().to_string()).collect();
        let tried = if tried.is_empty() { "（這個執行檔沒有內嵌前端，也不是開發版）".to_string() } else { tried.join("、") };
        format!("找不到 pixel-agents 的前端（要有 webview/index.html 與 assets/）。找過：{tried}")
    })?;
    let hook_binary = layout
        .bundle_dir
        .map(|dir| dir.join(BUNDLE_BIN_DIR))
        .into_iter()
        .chain(layout.exe_dir.map(Path::to_path_buf))
        .map(|dir| dir.join(HOOK_BINARY_NAME))
        .find(|path| path.is_file());
    Ok(ServerFiles { dist_root, hook_binary })
}

// ---- 內嵌的 server 套件（打包版）----

/// scripts/build-server-bundle.py 打好的 server-bundle.zip（前端＋hook 程式）；PA_SERVER_BUNDLE_ZIP 有設才內嵌（見 build.rs）。
/// 不用 Tauri 的 resources：免安裝版是單一 exe，沒有放資源的資料夾
#[cfg(pa_server_bundle)]
const SERVER_BUNDLE_ZIP: Option<&[u8]> = Some(include_bytes!(env!("PA_SERVER_BUNDLE_ZIP_ABS")));
#[cfg(not(pa_server_bundle))]
const SERVER_BUNDLE_ZIP: Option<&[u8]> = None;
const SERVER_BUNDLE_DIR: &str = "server-bundle";

/// 解開內嵌的套件；沒內嵌（開發版）回 Ok(None)
fn extract_server_bundle(app_dir: Option<&Path>) -> Result<Option<PathBuf>, String> {
    let Some(bytes) = SERVER_BUNDLE_ZIP else {
        return Ok(None);
    };
    let app_dir = app_dir.ok_or("找不到小程式資料夾，沒地方解開內嵌的 server 檔案")?;
    let root = app_dir.join(SERVER_BUNDLE_DIR);
    crate::bundled_archive::ensure_extracted(crate::bundled_archive::Extract { bytes, root: &root }).map(Some)
}

fn dev_dist() -> Option<PathBuf> {
    cfg!(debug_assertions).then(|| PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("pixel-agents").join("dist"))
}

/// 會碰檔案（解壓縮、找檔案），呼叫端放在 spawn_blocking
fn resolve_files(app_dir: Option<&Path>) -> Result<ServerFiles, String> {
    let bundle_dir = extract_server_bundle(app_dir)?;
    let exe_dir = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
    let dev_dist = dev_dist();
    locate_files(FileLayout { bundle_dir: bundle_dir.as_deref(), exe_dir: exe_dir.as_deref(), dev_dist: dev_dist.as_deref() })
}

// ---- 啟動與關閉 ----

struct Running {
    server: RunningServer,
    /// 跟 Node 路徑一樣把自己放進 kill-on-close 的 Job（Windows）：關閉逾時或當掉時，終端機裡的 claude 也會跟著結束。
    /// None：建不起來（已記 log），少了這層保險但 server 照常用
    process_tree: Option<crate::platform::ProcessTreeGuard>,
}

/// Tauri state：自己開的內建 server。之後工坊要在程序內直接呼叫 server（`pixel_agents_server::client::*`）就從這裡拿 context
#[derive(Default)]
pub struct EmbeddedServer(Mutex<Option<Running>>);

pub struct EmbeddedStart {
    pub port: u16,
    pub app_dir: Option<PathBuf>,
    pub home: PathBuf,
}

/// 在 Tauri 的 async runtime 上啟動內建 server，放進 state，回傳主畫面網址要帶的 token。
/// 埠要先由呼叫端確認沒人在聽（[`plan_port`]）；回來時已經綁好埠
pub async fn start(app: &AppHandle, request: EmbeddedStart) -> Result<String, String> {
    let EmbeddedStart { port, app_dir, home } = request;
    let files = tauri::async_runtime::spawn_blocking(move || resolve_files(app_dir.as_deref()))
        .await
        .map_err(|e| format!("找 server 檔案的工作異常結束：{e}"))??;
    if files.hook_binary.is_none() {
        eprintln!("[backend] 找不到 {HOOK_BINARY_NAME}，這次不安裝 Claude hook（開發版要先 cargo build -p pixel-agents-server --bin pixel-agents-hook）");
    }
    let options = ServerOptions {
        port,
        paths: AppPaths::new(home.clone()),
        dist_root: files.dist_root,
        // Node 版的主機資料夾是 server 的 cwd，工坊一直設成家目錄
        host_directory: home,
        hook_binary_source: files.hook_binary,
        debug_log: std::env::var(DEBUG_LOG_ENV).ok(),
    };
    // 另外 spawn 一層：server 某個區塊 panic 時（crate 還沒完成的 todo!()）變成錯誤訊息顯示在畫面上，不會卡在載入中
    let server = tauri::async_runtime::spawn(http::start(options))
        .await
        .map_err(|e| format!("內建 server 啟動時當掉了：{e}"))?
        .map_err(|e| format!("內建 server 啟動失敗：{e}"))?;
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
    *slot = Some(Running { server, process_tree });
    Ok(token)
}

/// 這個程序有沒有開著內建 server（多開時決定關視窗後要不要留在背景）
pub fn is_running(app: &AppHandle) -> bool {
    app.try_state::<EmbeddedServer>()
        .is_some_and(|state| state.0.lock().map(|slot| slot.is_some()).unwrap_or(false))
}

/// 關掉內建 server，最多等 SHUTDOWN_LIMIT。沒開過、已經關過都直接回來。
/// 在 RunEvent::Exit（主執行緒、不在 tokio 裡）呼叫，所以可以 block_on
pub fn shutdown(app: &AppHandle) {
    let Some(state) = app.try_state::<EmbeddedServer>() else { return };
    let Some(Running { server, process_tree }) = state.0.lock().ok().and_then(|mut slot| slot.take()) else { return };
    // timeout 要在 runtime 裡面建立（它一建立就要找計時器），所以包進 async 區塊，不能先建好再交給 block_on
    let finished = tauri::async_runtime::block_on(async { tokio::time::timeout(SHUTDOWN_LIMIT, server.shutdown()).await });
    if finished.is_err() {
        eprintln!("[backend] 內建 server {} 秒內沒關完，直接結束", SHUTDOWN_LIMIT.as_secs());
    }
    // 最後才放掉 Job：Windows 上它一關，Job 裡剩下的程序（含自己）都會結束，跟 Node 路徑的 stop_owned_server 一樣
    drop(process_tree);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn only_rust_selects_the_embedded_backend() {
        assert_eq!(parse(Some("rust")), Backend::Embedded);
        assert_eq!(parse(Some(" RUST ")), Backend::Embedded);
        assert_eq!(parse(None), Backend::Node);
        assert_eq!(parse(Some("")), Backend::Node);
        assert_eq!(parse(Some("node")), Backend::Node);
        assert_eq!(parse(Some("rust2")), Backend::Node);
    }

    #[test]
    fn a_served_port_is_reused_by_node_but_refused_by_the_embedded_server() {
        let check = |backend, is_port_served| plan_port(PortCheck { backend, port: 3199, is_port_served });
        assert_eq!(check(Backend::Node, false), PortPlan::StartOwn);
        assert_eq!(check(Backend::Embedded, false), PortPlan::StartOwn);
        assert_eq!(check(Backend::Node, true), PortPlan::UseExisting);
        let PortPlan::Refuse(reason) = check(Backend::Embedded, true) else { panic!("內建 server 不該沿用別人的埠") };
        assert!(reason.contains("3199"), "{reason}");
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

        let files = locate_files(FileLayout { bundle_dir: Some(&bundle), exe_dir: Some(&exe_dir), dev_dist: Some(&dev) }).unwrap();
        assert_eq!(files, ServerFiles { dist_root: bundle.join("dist"), hook_binary: Some(bundle.join("bin").join(HOOK_BINARY_NAME)) });
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn dev_build_uses_the_checkout_and_the_hook_next_to_the_exe() {
        let root = temp_dir("dev");
        let exe_dir = root.join("target-debug");
        fs::create_dir_all(&exe_dir).unwrap();
        fs::write(exe_dir.join(HOOK_BINARY_NAME), b"hook").unwrap();
        let dev = root.join("pixel-agents").join("dist");
        make_dist(&dev);

        let files = locate_files(FileLayout { bundle_dir: None, exe_dir: Some(&exe_dir), dev_dist: Some(&dev) }).unwrap();
        assert_eq!(files, ServerFiles { dist_root: dev, hook_binary: Some(exe_dir.join(HOOK_BINARY_NAME)) });
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn missing_hook_is_allowed_but_missing_frontend_is_an_error() {
        let root = temp_dir("missing");
        let dev = root.join("dist");
        make_dist(&dev);
        let files = locate_files(FileLayout { bundle_dir: None, exe_dir: Some(&root), dev_dist: Some(&dev) }).unwrap();
        assert_eq!(files.hook_binary, None);

        // 只有 webview、沒有 assets（例如只建了前端）不算
        let half = root.join("half");
        fs::create_dir_all(half.join("webview")).unwrap();
        fs::write(half.join("webview").join("index.html"), b"x").unwrap();
        let error = locate_files(FileLayout { bundle_dir: None, exe_dir: None, dev_dist: Some(&half) }).unwrap_err();
        assert!(error.contains(&half.display().to_string()), "{error}");
        assert!(locate_files(FileLayout { bundle_dir: None, exe_dir: None, dev_dist: None }).is_err());
        let _ = fs::remove_dir_all(&root);
    }
}
