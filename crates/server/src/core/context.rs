//! 每個 HTTP／WebSocket 處理都拿得到的共用依賴（TS 是靠 createHttpServer 的 options 與 cli.ts 的閉包一路傳下去）。
//!
//! 由 http 區塊在 server 綁好埠之後建立一次，以 `Arc<ServerContext>` 交給 axum 的 state。
//! 會變的狀態不放這裡：agent 狀態在 World（經 `runtime` 存取），素材在 `assets`（自己有鎖）。

use std::path::PathBuf;
use std::sync::Arc;

use super::paths::AppPaths;
use super::provider::HookProvider;
use super::world::RuntimeHandle;

pub struct ServerContext {
    pub runtime: RuntimeHandle,
    /// 這個 server 開的所有終端機（terminal 區塊）。
    pub terminals: Arc<crate::terminal::TerminalSessions>,
    /// 啟動時載入、加外部素材資料夾後會重載的素材（assets 區塊）。
    pub assets: Arc<crate::assets::AssetStore>,
    /// 目前唯一的提供者（Claude）。TS 的 `hookProviderById` 由 hooks 區塊的 `provider_by_id` 取代。
    pub provider: Arc<dyn HookProvider>,
    pub paths: Arc<AppPaths>,
    /// `?token=` 與 Bearer 要比對的伺服器 token。
    pub token: String,
    pub port: u16,
    /// TS 的 `process.cwd()`：新 agent 預設的工作資料夾、側欄的「主機資料夾」、啟動時掃描的專案。
    /// 工坊是在家目錄啟動 Node 的（`src/main.rs` 的 `current_dir(home_dir())`），所以預設就是家目錄。
    pub host_directory: PathBuf,
    /// 內建素材（`dist/assets`）所在的資料夾。
    pub bundled_assets_dir: PathBuf,
    /// 隨工坊附帶的 `pixel-agents-hook` 執行檔；hooks 區塊安裝時複製到 `~/.pixel-agents/hooks/`。
    /// None＝這個環境裝不了 hook（例如單元測試）。
    pub hook_binary_source: Option<PathBuf>,
}
