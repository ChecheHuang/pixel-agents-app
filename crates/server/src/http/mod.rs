//! 區塊 (g) HTTP／WebSocket 組裝與啟動：把各區塊接起來、啟動與關閉的順序。
//!
//! 取代的 TS 檔：
//! - `server/src/cli.ts`（549 行；只搬 standalone 的啟動流程）→ 本檔的 [`start`]、參數在 [`cli`]（給
//!   `src/bin/pixel_agents_server.rs` 用）
//! - `server/src/server.ts`（340 行；登記檔的讀寫已在 `core::registry`）→ [`registration`]
//! - `server/src/httpServer.ts`（346 行）→ [`api`]（`/api/*`）、[`ws`]（`/ws`）、[`static_files`]（前端與 SPA 後備）、
//!   [`cors`]；`/terminal/<id>` 在 terminal 區塊的 `routes`。
//!
//! ## 給工坊的介面
//!
//! 工坊（`src/backend.rs`）在自己的程序裡呼叫 [`start`]，跑在 server 專屬的 tokio runtime 上（不跟 Tauri 的共用）：
//!
//! ```ignore
//! let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().build()?;
//! // start 要在之後也會跑 server 的那個 runtime 上執行：World 執行緒用 Handle::current() 拿計時器的 runtime
//! let server = runtime.spawn(pixel_agents_server::http::start(ServerOptions { .. })).await??;
//! // server.port、server.token：主視窗的網址 http://127.0.0.1:<port>/?token=<token>
//! // 關閉（在不是 async 的地方）：
//! runtime.block_on(server.shutdown());
//! ```
//!
//! server 不裝訊號處理、不呼叫 `process::exit`、不自己建 tokio runtime：在呼叫端的 runtime 上 `tokio::spawn`。
//! 只綁 127.0.0.1。
//!
//! ## 啟動順序（照 cli.ts 的 main，去掉 VS Code、`--pty-host`、`--no-terminal`、`--host`）
//!
//! 1. `load_or_create_standalone_token`（寫不進去也照樣用記憶體裡的 token，記 log）。
//! 2. 素材：assets 區塊 `build_asset_cache`（外部資料夾來自 persistence `config::read_config`）。
//! 3. `WorldThread::spawn`（provider＝hooks 區塊的 `ClaudeProvider`、adapter＝persistence 的 `FileStateAdapter`），
//!    在 World 上依序：`transcript.settings`（config 的 `hooks_enabled`、adapter 的 `watch_all_sessions`）→
//!    外部角色數（還原時分配角色外觀要用）→ transcript `restore_external_agents`。
//!    與 TS 的差別：TS 在每次 `webviewReady` 才還原（`clientMessageHandler.ts` 第 5 步），這裡在啟動時先還原一次，
//!    讓 hook 事件與掃描在第一個分頁連上前就認得這些 agent；TS 的還原是冪等的（已在 store 的跳過）。
//! 4. 監看：persistence `watch_character_profiles`、`watch_display_names`（agent 名字，工坊專用，Node 版沒有這個檔）。
//!    **不**監看 layout.json：Node standalone 沒有呼叫 `watchLayoutFile`（只有 VS Code 擴充套件用），開了會多出 Node 版
//!    沒有的 `layoutLoaded` 廣播。`persistence::layout::watch_layout_file` 留著但沒接上。
//! 5. `TerminalSessions::new`（不能用時照樣啟動：`terminalAvailability` 會帶原因）。
//!    實作上 4、5 在第 6 步綁定成功之後、開始服務之前才做：綁定失敗時不必收拾它們（外部看不出差別）。
//! 6. 綁定 `127.0.0.1:<port>`（0＝隨機），開始服務。綁定成功後才寫登記檔（[`registration::announce`]：先清掉程序已
//!    結束的登記，再寫 `server.json`＋`servers/<pid>-<port>.json`），hook 程式靠它找到我們。
//! 7. hooks 區塊 `install::sync_on_startup`（同意、遷移、狀態列）。
//! 8. transcript：`start_project_scan`、`start_external_scanning`、`start_stale_check`（以 host_directory 的專案資料夾）。
//! 9. 回傳 [`RunningServer`]。開始服務之後的步驟失敗只記 log，不讓 [`start`] 失敗（server 已經在用了）。
//!
//! ## 關閉順序（[`RunningServer::shutdown`]）
//!
//! 停止接新連線、關掉所有 `/ws`（等進行中的 HTTP 請求，最多 [`SERVE_DRAIN_TIMEOUT`]）→ `TerminalSessions::shutdown`
//! （等子程序結束，每個結束會關掉它的 agent）→ 停止監看 → World 上 transcript `dispose`、hooks `dispose` →
//! 刪自己的登記檔 → `WorldThread::stop`。
//! 順序的理由：先關終端機才不會留下孤兒程序；登記檔在 World 停之前刪，之後才來的 hook 事件找不到我們（不會送到半關的 server）。
//!
//! ## 要用真的 Claude session 驗證
//!
//! - 工坊用 Rust server 啟動：前端、終端機、hook、用量條全部正常；`/api/health` 的內容跟 Node 版相同欄位。
//! - 關掉工坊：沒有殘留的 claude／shell 程序；`~/.pixel-agents/servers/<pid>-<port>.json` 被刪掉。
//! - 兩個工坊（正式版＋開發版，不同埠）同時開：hook 事件兩邊都收到，各自只認自己的 agent。

pub mod api;
pub mod cli;
pub mod cors;
pub mod registration;
pub mod reply;
pub mod static_files;
pub mod ws;

use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use axum::Router;
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio::task::JoinHandle;

use self::api::{ApiDeps, WorldApiSink};
use self::static_files::StaticSite;
use self::ws::{WorldBackend, WsBackend, WsDeps};
use crate::assets::{AssetStore, BuildAssets};
use crate::core::adapter::{AdapterSetting, SettingsRead};
use crate::core::context::ServerContext;
use crate::core::paths::AppPaths;
use crate::core::registry::ServerConfig;
use crate::core::world::{World, WorldDeps, WorldStopped, WorldThread};
use crate::hooks::install::{StartupHooks, StartupSync};
use crate::persistence::config::ProviderKey;
use crate::persistence::json_file::JsonFileWatcher;
use crate::terminal::TerminalSessions;
use crate::transcript::RuntimeSettings;

/// 前端在 `<dist_root>` 底下的位置（npm 套件的 `dist/webview`，`cli.ts` 的 `staticDir`）。
const WEBVIEW_DIR: &str = "webview";
/// 內建素材在 `<dist_root>` 底下的位置（`dist/assets`，`buildAssetCache(distRoot)` 讀的地方）。
const ASSETS_DIR: &str = "assets";
/// 關閉時等進行中的 HTTP 請求的上限；過了就直接斷掉。
pub const SERVE_DRAIN_TIMEOUT: Duration = Duration::from_secs(5);

/// 啟動參數（取代 cli.ts 的 parseArgs；工坊用得到的才留）。
#[derive(Debug, Clone)]
pub struct ServerOptions {
    /// 0＝讓系統挑。
    pub port: u16,
    pub paths: AppPaths,
    /// npm 套件的 `dist/` 版面：`<dist_root>/webview` 是前端（靜態檔），`<dist_root>/assets` 是內建素材。
    pub dist_root: PathBuf,
    /// 主機資料夾（Node 版是 server 的 cwd；工坊用家目錄）。
    pub host_directory: PathBuf,
    /// 隨工坊附帶的 `pixel-agents-hook` 執行檔（None＝不安裝 hook）。
    pub hook_binary_source: Option<PathBuf>,
    /// TS 從 `PIXEL_AGENTS_DEBUG_LOG` 讀、寫進登記檔轉交給 hook 程式的除錯紀錄位置。由呼叫端讀環境變數後傳入。
    pub debug_log: Option<String>,
}

pub fn static_dir(dist_root: &Path) -> PathBuf {
    dist_root.join(WEBVIEW_DIR)
}

pub fn bundled_assets_dir(dist_root: &Path) -> PathBuf {
    dist_root.join(ASSETS_DIR)
}

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("無法綁定 127.0.0.1:{port}：{source}")]
    Bind { port: u16, source: std::io::Error },
    #[error(transparent)]
    Io(#[from] std::io::Error),
    /// World 執行緒在啟動途中結束（裡面的工作 panic 了）。
    #[error(transparent)]
    World(#[from] WorldStopped),
}

/// 執行中的 server。drop 不會關閉：要呼叫 [`RunningServer::shutdown`]（關閉需要 await 子程序結束）。
pub struct RunningServer {
    pub port: u16,
    pub token: String,
    pub context: Arc<ServerContext>,
    world: WorldThread,
    serving: JoinHandle<std::io::Result<()>>,
    shutdown: watch::Sender<bool>,
    watchers: Vec<JsonFileWatcher>,
    /// None＝登記時出錯（log 已記），關閉時沒有要刪的。
    registry: Option<ServerConfig>,
}

// ── 可以單獨使用的零件（[`start`] 用；`examples/http_only_server.rs` 在其他區塊還沒好之前也用）──

/// 只綁 loopback。
pub async fn bind_loopback(port: u16) -> Result<TcpListener, StartError> {
    TcpListener::bind((Ipv4Addr::LOCALHOST, port)).await.map_err(|source| StartError::Bind { port, source })
}

/// 組路由需要的東西。
pub struct RouterParts<B> {
    pub api: ApiDeps,
    pub ws: WsDeps<B>,
}

/// `/api/*`＋`/ws`＋`extra`（正式版是 terminal 區塊的 `/terminal/{id}`）＋靜態檔後備，外面包 CORS。
pub fn build_router<S: Clone + Send + Sync + 'static, B: WsBackend>(parts: RouterParts<B>, extra: Router<S>) -> Router<S> {
    let site = parts.api.site.clone();
    api::routes(parts.api)
        .merge(ws::routes(parts.ws))
        .merge(extra)
        .fallback(static_files::handler(site))
        .layer(axum::middleware::from_fn(cors::layer))
}

/// 在目前的 tokio runtime 上開始服務；`shutdown` 變成 true 時停止接新連線並等進行中的請求。
pub fn serve(listener: TcpListener, router: Router, shutdown: watch::Receiver<bool>) -> JoinHandle<std::io::Result<()>> {
    tokio::spawn(async move { axum::serve(listener, router).with_graceful_shutdown(ws::shutdown_requested(shutdown)).await })
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX)).unwrap_or(0)
}

// ── 啟動 ──

/// 提供者與儲存介面。
fn world_dependencies(paths: &Arc<AppPaths>) -> WorldDeps {
    WorldDeps {
        provider: Arc::new(crate::hooks::claude::ClaudeProvider::new(Arc::clone(paths))),
        paths: Arc::clone(paths),
        adapter: Some(Arc::new(crate::persistence::state_adapter::FileStateAdapter::new(Arc::clone(paths)))),
    }
}

/// 啟動第 3 步（在 World 上）。
fn prepare_world(world: &mut World, external_character_count: u32) {
    let paths = Arc::clone(&world.paths);
    let provider = Arc::clone(&world.provider);
    let hooks_enabled = crate::persistence::config::hooks_enabled(ProviderKey { paths: &paths, provider_id: provider.id() });
    let watch_all_sessions = world.store.adapter().is_some_and(|adapter| adapter.setting_bool(AdapterSetting::WatchAllSessions, AdapterSetting::WatchAllSessions.is_on_by_default()));
    world.transcript.settings = RuntimeSettings { hooks_enabled, watch_all_sessions };
    crate::persistence::palette::set_external_character_count(world, external_character_count);
    crate::transcript::restore_external_agents(world);
}

/// 啟動第 8 步（在 World 上）。回傳掃描的專案資料夾（給 log）。
fn start_scans(world: &mut World, host_directory: &Path) -> Option<PathBuf> {
    let project_dir = world.provider.session_dirs(host_directory).into_iter().next()?;
    crate::transcript::start_project_scan(world, &project_dir);
    crate::transcript::start_external_scanning(world, &project_dir);
    crate::transcript::start_stale_check(world);
    Some(project_dir)
}

fn log_startup_hooks(outcome: &StartupHooks) {
    match outcome {
        StartupHooks::Installed => println!("[Pixel Agents] Hooks installed"),
        StartupHooks::AwaitingConsent => println!(
            "[Pixel Agents] Hooks not installed: modifying ~/.claude/settings.json needs one-time approval — open the office to review and approve it."
        ),
        StartupHooks::Disabled => println!(
            "[Pixel Agents] Hooks disabled — enable \"Instant Detection (Hooks)\" in the UI settings to install them."
        ),
        StartupHooks::Failed(reason) => eprintln!("[Pixel Agents] {reason}"),
    }
}

/// 依上面的啟動順序啟動。需要在 tokio runtime 裡呼叫。
pub async fn start(options: ServerOptions) -> Result<RunningServer, StartError> {
    let started = Instant::now();
    let started_at = now_ms();
    let paths = Arc::new(options.paths.clone());
    let token = registration::load_token(Arc::clone(&paths)).await?;

    let config_paths = Arc::clone(&paths);
    let config = tokio::task::spawn_blocking(move || crate::persistence::config::read_config(&config_paths))
        .await
        .map_err(std::io::Error::other)?;
    let external_dirs: Vec<PathBuf> = config.external_asset_directories.iter().map(PathBuf::from).collect();
    let cache = crate::assets::build_asset_cache(BuildAssets { dist_root: &options.dist_root, external_dirs: &external_dirs }).await;
    let external_character_count = cache.external_character_count;

    let dependencies = world_dependencies(&paths);
    let provider = Arc::clone(&dependencies.provider);
    let world = WorldThread::spawn(dependencies)?;
    let runtime = world.handle();
    let (listener, port) = match prepare_and_bind(PrepareAndBind { runtime: &runtime, port: options.port, external_character_count }).await {
        Ok(bound) => bound,
        Err(error) => {
            stop_world(world).await;
            return Err(error);
        }
    };

    // 監看與終端機在綁定之後才開：綁定失敗時不必再收拾它們。
    let profile_watchers = crate::persistence::characters::watch_character_profiles(&paths, runtime.clone()).unwrap_or_else(|error| {
        eprintln!("[Pixel Agents] 監看不了角色設定檔（別的程序改了不會即時更新）：{error}");
        Vec::new()
    });
    let name_watcher = crate::persistence::display_names::watch_display_names(&paths, runtime.clone())
        .map_err(|error| eprintln!("[Pixel Agents] 監看不了 agent 名字檔（別的程序改了不會即時更新）：{error}"))
        .ok();
    let watchers: Vec<JsonFileWatcher> = profile_watchers.into_iter().chain(name_watcher).collect();
    let terminals = Arc::new(TerminalSessions::new());
    if let Some(reason) = terminals.unavailable_reason() {
        eprintln!("[Pixel Agents] Terminal disabled: {reason}");
    }

    let context = Arc::new(ServerContext {
        runtime: runtime.clone(),
        terminals,
        assets: Arc::new(AssetStore::new(cache)),
        provider: Arc::clone(&provider),
        paths: Arc::clone(&paths),
        token: token.clone(),
        port,
        host_directory: options.host_directory.clone(),
        bundled_assets_dir: bundled_assets_dir(&options.dist_root),
        hook_binary_source: options.hook_binary_source.clone(),
    });

    let (shutdown, shutdown_signal) = watch::channel(false);
    let token_text: Arc<str> = Arc::from(token.as_str());
    let site = StaticSite::new(static_dir(&options.dist_root));
    let router = build_router(
        RouterParts {
            api: ApiDeps { token: Arc::clone(&token_text), sink: Arc::new(WorldApiSink { runtime: runtime.clone(), provider }), site: site.clone(), started },
            ws: WsDeps { token: token_text, backend: Arc::new(WorldBackend { context: Arc::clone(&context) }), shutdown: shutdown_signal.clone(), site },
        },
        crate::terminal::routes::routes(),
    )
    .with_state(Arc::clone(&context));
    let serving = serve(listener, router, shutdown_signal);
    println!("[Pixel Agents] Server: listening on 127.0.0.1:{port}");

    // ── 開始服務之後：失敗只記 log ──
    let announce = registration::Announce { paths: Arc::clone(&paths), port, token: token.clone(), debug_log: options.debug_log.clone(), started_at };
    let registry = registration::announce(announce)
        .await
        .inspect_err(|error| eprintln!("[Pixel Agents] 寫伺服器登記檔時出錯：{error}"))
        .ok();
    let hooks = crate::hooks::install::sync_on_startup(StartupSync { paths: &paths, binary_source: options.hook_binary_source.as_deref() }).await;
    log_startup_hooks(&hooks);
    let host_directory = options.host_directory.clone();
    match runtime.call(move |w| start_scans(w, &host_directory)).await {
        Ok(Some(project_dir)) => println!("[Pixel Agents] Scanning project dir: {}", project_dir.display()),
        Ok(None) => {}
        Err(error) => eprintln!("[Pixel Agents] 開始掃描對話紀錄失敗：{error}"),
    }

    Ok(RunningServer { port, token, context, world, serving, shutdown, watchers, registry })
}

struct PrepareAndBind<'a> {
    runtime: &'a crate::core::world::RuntimeHandle,
    port: u16,
    external_character_count: u32,
}

/// 啟動第 3 步的 World 部分＋第 6 步的綁定（失敗時呼叫端收掉 World）。
async fn prepare_and_bind(request: PrepareAndBind<'_>) -> Result<(TcpListener, u16), StartError> {
    let count = request.external_character_count;
    request.runtime.call(move |w| prepare_world(w, count)).await?;
    let listener = bind_loopback(request.port).await?;
    let port = listener.local_addr()?.port();
    Ok((listener, port))
}

/// 啟動失敗時收掉 World 執行緒（join 是阻塞的，放 spawn_blocking）。
async fn stop_world(world: WorldThread) {
    match tokio::task::spawn_blocking(move || world.stop(|_| {})).await {
        Ok(Ok(())) => {}
        // World 早就停了（裡面的工作 panic）：沒有東西要收。
        Ok(Err(WorldStopped)) => {}
        Err(error) => eprintln!("[Pixel Agents] 停止 World 執行緒時出錯：{error}"),
    }
}

impl RunningServer {
    pub async fn shutdown(self) {
        let RunningServer { context, world, mut serving, shutdown, watchers, registry, .. } = self;
        // 1. 停止接新連線、關掉 /ws。send_replace 不會因為沒有接收端而失敗。
        shutdown.send_replace(true);
        match tokio::time::timeout(SERVE_DRAIN_TIMEOUT, &mut serving).await {
            Ok(Ok(Ok(()))) => {}
            Ok(Ok(Err(error))) => eprintln!("[Pixel Agents] HTTP 服務結束時出錯：{error}"),
            Ok(Err(error)) => eprintln!("[Pixel Agents] HTTP 服務的工作異常結束：{error}"),
            Err(_) => serving.abort(),
        }
        // 2. 終端機：等子程序結束（各自關掉自己的 agent）。
        context.terminals.shutdown().await;
        // 3. 監看（drop 就停）。
        drop(watchers);
        // 4. 掃描、監看、計時器、暫存的 hook 事件。
        let disposed = context.runtime.call(|w| {
            crate::transcript::dispose(w);
            crate::hooks::dispose(w);
        });
        if let Err(error) = disposed.await {
            eprintln!("[Pixel Agents] 關閉時 World 已經停了：{error}");
        }
        // 5. 登記檔。
        if let Some(registry) = registry {
            if let Err(error) = registration::withdraw(Arc::clone(&context.paths), registry).await {
                eprintln!("[Pixel Agents] 刪不掉伺服器登記檔：{error}");
            }
        }
        // 6. World 執行緒。
        stop_world(world).await;
    }
}

#[cfg(test)]
mod tests;
