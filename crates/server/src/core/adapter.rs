//! agent 狀態與使用者設定的儲存介面：`core/src/adapter.ts`。實作是 persistence 區塊的 `FileStateAdapter`
//! （`~/.pixel-agents/standalone-state.json` 與 `config.json` 的 `standalone` 段）。
//!
//! 每個方法都會讀寫檔案（同步）。World 執行緒上可以直接呼叫；async 工作裡要包 `spawn_blocking`。
//! TS 的 `getSetting<T>(key, default)` 是泛型，Rust 的 trait 物件不能有泛型方法，所以改成回傳 `Value`，
//! 再由 [`SettingsRead`] 的輔助函式轉成 bool／字串。

use indexmap::IndexMap;
use serde_json::Value;

use super::messages::AgentId;
use super::schemas::{PersistedAgent, PersistedSeat};

/// 每個介面（標準模式）各自一份的設定。key 名稱就是 config.json 裡的欄位名（TS 送的是 `pixel-agents.soundEnabled`，
/// FileStateAdapter 會去掉前綴；這裡直接用列舉，不必再處理前綴）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AdapterSetting {
    SoundEnabled,
    LastSeenVersion,
    AlwaysShowLabels,
    GhostHeadlessAgents,
    WatchAllSessions,
    HooksInfoShown,
    ShowAreas,
    AreaMappings,
    BypassPermissions,
    ShowHostDirectories,
}

impl AdapterSetting {
    /// config.json 裡的欄位名。
    pub fn key(self) -> &'static str {
        match self {
            Self::SoundEnabled => "soundEnabled",
            Self::LastSeenVersion => "lastSeenVersion",
            Self::AlwaysShowLabels => "alwaysShowLabels",
            Self::GhostHeadlessAgents => "ghostHeadlessAgents",
            Self::WatchAllSessions => "watchAllSessions",
            Self::HooksInfoShown => "hooksInfoShown",
            Self::ShowAreas => "showAreas",
            Self::AreaMappings => "areaMappings",
            Self::BypassPermissions => "bypassPermissions",
            Self::ShowHostDirectories => "showHostDirectories",
        }
    }
}

pub trait StateAdapter: Send + Sync {
    fn load_agents(&self) -> Vec<PersistedAgent>;
    fn save_agents(&self, agents: &[PersistedAgent]);
    fn load_seats(&self) -> IndexMap<String, PersistedSeat>;
    fn save_seats(&self, seats: &IndexMap<String, PersistedSeat>);
    /// agent 卡片順序（第一張在前）；空的代表照建立順序。
    fn load_card_order(&self) -> Vec<AgentId>;
    fn save_card_order(&self, order: &[AgentId]);
    /// 沒設定過回 None（呼叫端套用預設值）。
    fn get_setting(&self, key: AdapterSetting) -> Option<Value>;
    fn set_setting(&self, key: AdapterSetting, value: Value);
}

/// `getSetting(key, default)` 常見的兩種用法。
pub trait SettingsRead {
    fn setting_bool(&self, key: AdapterSetting, default: bool) -> bool;
    fn setting_string(&self, key: AdapterSetting, default: &str) -> String;
}

impl<T: StateAdapter + ?Sized> SettingsRead for T {
    fn setting_bool(&self, key: AdapterSetting, default: bool) -> bool {
        self.get_setting(key).and_then(|v| v.as_bool()).unwrap_or(default)
    }

    fn setting_string(&self, key: AdapterSetting, default: &str) -> String {
        self.get_setting(key)
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_else(|| default.to_owned())
    }
}
