//! 區塊 (g) HTTP／WebSocket 組裝與啟動：把各區塊接起來、啟動與關閉的順序。
//!
//! 取代的 TS 檔：
//! - `server/src/cli.ts`（549 行；只搬 standalone 的啟動流程，參數解析縮成 [`ServerOptions`]）→ 本檔的 [`start`]
//! - `server/src/server.ts`（340 行；登記檔的部分已在 `core::registry`）→ 本檔
//! - `server/src/httpServer.ts`（346 行）→ [`api`]（HTTP 路由與靜態檔）、[`ws`]（`/ws`）；`/terminal/<id>` 在
//!   terminal 區塊的 `routes`。
//!
//! ## 給工坊的介面
//!
//! 工坊（`src/main.rs`）之後會改成直接呼叫 [`start`]（同一個程序，不再開 node）。目前不接。
//!
//! ## 啟動順序（照 cli.ts 的 main，去掉 VS Code、`--pty-host`、`--no-terminal`、`--host`）
//!
//! 1. `AppPaths`、`load_or_create_standalone_token`（寫不進去也照樣用記憶體裡的 token，記 log）。
//! 2. 素材：assets 區塊 `build_asset_cache`（外部資料夾來自 persistence `config::read_config`）。
//! 3. `WorldThread::spawn`（provider＝hooks 區塊的 `ClaudeProvider`、adapter＝persistence 的 `FileStateAdapter`），
//!    在 World 上：`store.load_persisted_agents` → transcript `restore_external_agents`；設定外部角色數；
//!    `transcript.settings` 從 config／adapter 讀 `hooks_enabled`、`watch_all_sessions`。
//! 4. 監看：persistence `watch_character_profiles`、`watch_layout_file`（Node 版 standalone 也監看版面）。
//! 5. `TerminalSessions::new`（失敗不擋啟動：`terminalAvailability` 會帶原因）。
//! 6. 綁定 `127.0.0.1:<port>`（0＝隨機；工坊會指定）。綁定成功後才寫登記檔（`core::registry::write_registry`，
//!    `server.json`＋`servers/<pid>.json`），hook 程式靠它找到我們。
//! 7. hooks 區塊 `install::sync_on_startup`（同意、遷移、狀態列）。
//! 8. transcript：`start_project_scan`、`start_external_scanning`、`start_stale_check`（以 host_directory 的專案資料夾）。
//! 9. 回傳 [`RunningServer`]。
//!
//! ## 關閉順序（[`RunningServer::shutdown`]）
//!
//! 停止接新連線 → `TerminalSessions::shutdown`（等子程序結束，每個結束會關掉它的 agent）→ World 上 transcript `dispose`、
//! hooks `dispose`（取消計時器與監看）→ `core::registry::delete_own_registry` → `WorldThread::stop`。
//! 順序的理由：先關終端機才不會留下孤兒程序；登記檔最後刪，關閉途中 hook 程式送來的事件不會出錯（只是被忽略）。
//!
//! ## 要用真的 Claude session 驗證
//!
//! - 工坊用 Rust server 啟動：前端、終端機、hook、用量條全部正常；`/api/health` 的內容跟 Node 版相同欄位。
//! - 關掉工坊：沒有殘留的 claude／shell 程序；`~/.pixel-agents/servers/<pid>.json` 被刪掉。
//! - 兩個工坊（正式版＋開發版，不同埠）同時開：hook 事件兩邊都收到，各自只認自己的 agent。

pub mod api;
pub mod ws;

use std::path::PathBuf;
use std::sync::Arc;

use crate::core::context::ServerContext;
use crate::core::paths::AppPaths;

/// 啟動參數（取代 cli.ts 的 parseArgs；工坊用得到的才留）。
#[derive(Debug, Clone)]
pub struct ServerOptions {
    /// 0＝讓系統挑。
    pub port: u16,
    pub paths: AppPaths,
    /// 前端的 `webview-ui/dist`（靜態檔與內建素材都在這裡）。
    pub dist_root: PathBuf,
    /// 主機資料夾（Node 版是 server 的 cwd；工坊用家目錄）。
    pub host_directory: PathBuf,
    /// 隨工坊附帶的 `pixel-agents-hook` 執行檔（None＝不安裝 hook）。
    pub hook_binary_source: Option<PathBuf>,
}

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("無法綁定 127.0.0.1:{port}：{source}")]
    Bind { port: u16, source: std::io::Error },
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// 執行中的 server。drop 不會關閉：要呼叫 [`RunningServer::shutdown`]（關閉需要 await 子程序結束）。
pub struct RunningServer {
    pub port: u16,
    pub token: String,
    pub context: Arc<ServerContext>,
    _private: (),
}

impl RunningServer {
    pub async fn shutdown(self) {
        todo!("http 區塊")
    }
}

/// 依上面的啟動順序啟動。需要在 tokio runtime 裡呼叫。
pub async fn start(options: ServerOptions) -> Result<RunningServer, StartError> {
    let _ = options;
    todo!("http 區塊")
}
