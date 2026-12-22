//! 用量條的資料：`usageLimits.ts`。最後一次的用量存在 `~/.pixel-agents/usage-limits.json`（重開後還看得到）。
//! `PRIVILEGED_BROADCAST_TYPES`（只給有權限的連線的訊息）已經在 `core::store` 處理，不在這裡。

use crate::core::messages::ServerMessage;
use crate::core::paths::AppPaths;
use crate::core::provider::HookProvider;
use crate::core::world::World;

#[derive(Clone, Copy)]
pub struct UsageReport<'a> {
    pub paths: &'a AppPaths,
    pub provider: &'a dyn HookProvider,
    /// `POST /api/usage/:providerId` 的 body。
    pub raw: &'a serde_json::Value,
    /// 現在時間（毫秒），由呼叫端傳入。
    pub now: u64,
}

/// 記錄一次回報；回傳要廣播的 `usageLimits`（數字沒變且距上次不到 `USAGE_UNCHANGED_REFRESH_MS` 就是 None）。
/// 寫檔失敗只記 log（畫面照樣更新，只有重開才會遺失）。在 World 執行緒上呼叫（快取在 PersistenceState）。
pub fn record_usage_report(world: &mut World, report: UsageReport<'_>) -> Option<ServerMessage> {
    let _ = (world, report);
    todo!("persistence 區塊")
}

pub fn usage_limits_message(world: &mut World, provider_id: &str) -> ServerMessage {
    let _ = (world, provider_id);
    todo!("persistence 區塊")
}

#[derive(Clone, Copy)]
pub struct BridgeStatus<'a> {
    pub provider: &'a dyn HookProvider,
    pub installed: bool,
    pub error: Option<&'a str>,
}

pub fn usage_bridge_status_message(status: BridgeStatus<'_>) -> ServerMessage {
    let _ = status;
    todo!("persistence 區塊")
}

/// 有權限的連線連上時要送的：每個有用量橋接的提供者，先送安裝狀態再送最後一次用量。
/// `installed` 由呼叫端先用 hooks 區塊的 `install::is_usage_bridge_installed` 讀好（那是 async 檔案讀取）。
#[derive(Clone, Copy)]
pub struct UsageSnapshot<'a> {
    pub provider: &'a dyn HookProvider,
    pub bridge_installed: bool,
}

pub fn usage_snapshot_messages(world: &mut World, snapshot: UsageSnapshot<'_>) -> Vec<ServerMessage> {
    let _ = (world, snapshot);
    todo!("persistence 區塊")
}
