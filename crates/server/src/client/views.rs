//! 從目前狀態組出要送的訊息：開場（webviewReady）、唯讀拒絕時的「真正的狀態」、設定變更後的廣播都用同一份，
//! 才不會三個地方各算一套。標成「讀檔」的要在 World 執行緒上呼叫（小檔，跟 Node 的同步讀一樣）。

use std::path::Path;

use indexmap::IndexMap;

use crate::core::adapter::{AdapterSetting, SettingsRead};
use crate::core::constants::TERMINAL_REQUIRES_TOKEN_REASON;
use crate::core::messages::{AgentSeatMeta, ServerMessage, SettingsSnapshot};
use crate::core::provider::HookProvider;
use crate::core::schemas::PersistedSeat;
use crate::core::store::{Access, Agents};
use crate::core::world::World;
use crate::persistence::config::{self, PixelAgentsConfig, ProviderKey};
use crate::persistence::directories::{self, HostDirectoryEntry, ListDirectories};

/// `settingsLoaded` 的 `extensionVersion`。Node 版是建置時蓋進去的套件版本（`process.env.PIXEL_AGENTS_VERSION`，
/// 沒有就是空字串）；這裡同樣在編譯時讀，工坊建置時要設定（見回報）。
/// 沒設定時用這個 crate 自己的版本，免得前端的版本徽章是空的。
const EXTENSION_VERSION: &str = match option_env!("PIXEL_AGENTS_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

/// `settingsLoaded`（`settingsSnapshot`）。讀檔：config.json（hook 偏好、外部素材資料夾）與 adapter。
pub(crate) fn settings_snapshot(world: &World, config: &PixelAgentsConfig) -> SettingsSnapshot {
    let adapter = world.store.adapter();
    let flag = |key: AdapterSetting| adapter.map_or(key.is_on_by_default(), |a| a.setting_bool(key, key.is_on_by_default()));
    SettingsSnapshot {
        sound_enabled: flag(AdapterSetting::SoundEnabled),
        last_seen_version: adapter.map_or_else(String::new, |a| a.setting_string(AdapterSetting::LastSeenVersion, "")),
        extension_version: EXTENSION_VERSION.to_owned(),
        watch_all_sessions: flag(AdapterSetting::WatchAllSessions),
        always_show_labels: flag(AdapterSetting::AlwaysShowLabels),
        ghost_headless_agents: flag(AdapterSetting::GhostHeadlessAgents),
        // 前端只有一個布林（Claude 的偏好），等設定頁有每個提供者的清單再改。
        hooks_enabled: config::hooks_enabled(ProviderKey { paths: &world.paths, provider_id: world.provider.id() }),
        hooks_info_shown: flag(AdapterSetting::HooksInfoShown),
        external_asset_directories: config.external_asset_directories.clone(),
        show_areas: flag(AdapterSetting::ShowAreas),
        bypass_permissions: flag(AdapterSetting::BypassPermissions),
        show_host_directories: flag(AdapterSetting::ShowHostDirectories),
    }
}

/// 讀檔：重新讀 config.json 再組 `settingsLoaded`。
pub(crate) fn settings_loaded(world: &World) -> ServerMessage {
    let config = config::read_config(&world.paths);
    ServerMessage::SettingsLoaded(settings_snapshot(world, &config))
}

/// 抽屜列出的主機資料夾：設定「顯示主機資料夾」開著才列（預設關）。只有「清單」受它控制——
/// 在主機資料夾開的 agent 照樣用它取名（launcher 自己找 directory_at）。
pub(crate) fn shown_host_directories(world: &World, host_directory: &Path) -> Vec<HostDirectoryEntry> {
    let shown = world.store.adapter().is_some_and(|a| a.setting_bool(AdapterSetting::ShowHostDirectories, AdapterSetting::ShowHostDirectories.is_on_by_default()));
    if shown {
        vec![directories::host_directory(host_directory)]
    } else {
        Vec::new()
    }
}

/// 讀檔：這條連線看到的 `directoriesLoaded`（顯示中的主機資料夾＋使用者的）。
pub(crate) fn directories_loaded(world: &World, host_directory: &Path) -> ServerMessage {
    let shown = shown_host_directories(world, host_directory);
    ServerMessage::DirectoriesLoaded {
        directories: directories::list_directories(ListDirectories { paths: &world.paths, host_directories: &shown }),
    }
}

pub(crate) fn provider_capabilities(provider: &dyn HookProvider) -> ServerMessage {
    ServerMessage::ProviderCapabilities {
        reading_tools: provider.reading_tools_in_order(),
        subagent_tool_names: provider.subagent_tool_names_in_order(),
    }
}

/// 終端機本身能不能用（terminal 區塊回報的）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TerminalStatus {
    pub available: bool,
    pub unavailable_reason: Option<String>,
}

/// 可用性是「每條連線」的：沒帶 token 的連線被告知不能用（附原因），因為 launchAgent 與 `/terminal` 都會拒絕它——
/// 按了沒反應的按鈕不如一個說明原因的停用按鈕。終端機本身不能用的原因優先。
pub(crate) fn terminal_availability(access: Access, status: &TerminalStatus) -> ServerMessage {
    let privileged = access == Access::Privileged;
    ServerMessage::TerminalAvailability {
        available: privileged && status.available,
        reason: status
            .unavailable_reason
            .clone()
            .or_else(|| (!privileged).then(|| TERMINAL_REQUIRES_TOKEN_REASON.to_owned())),
    }
}

/// `existingAgents`：agent 依加入順序，外觀取 server 的，座位取存檔的。
pub(crate) fn existing_agents(agents: &Agents, seats: &IndexMap<String, PersistedSeat>) -> ServerMessage {
    ServerMessage::ExistingAgents {
        agents: agents.ids(),
        agent_meta: agents
            .iter()
            .map(|(id, agent)| {
                let seat_id = seats.get(&id.to_string()).and_then(|seat| seat.seat_id.clone());
                (id, AgentSeatMeta { palette: agent.palette, repeat: agent.repeat, seat_id })
            })
            .collect(),
        directory_names: agents
            .iter()
            .filter_map(|(id, agent)| agent.directory_name.clone().filter(|name| !name.is_empty()).map(|name| (id, name)))
            .collect(),
        directory_paths: agents.iter().filter_map(|(id, agent)| agent.launch_path.clone().map(|path| (id, path))).collect(),
        external_agents: agents.iter().filter(|(_, agent)| agent.is_external).map(|(id, _)| (id, true)).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::agent::test_support::agent;
    use crate::core::agent::AgentState;
    use crate::core::provider::test_support::FakeProvider;
    use crate::core::store::AgentStateStore;
    use serde_json::json;

    #[test]
    fn terminal_availability_is_per_connection() {
        let ok = TerminalStatus { available: true, unavailable_reason: None };
        assert_eq!(
            serde_json::to_value(terminal_availability(Access::Privileged, &ok)).expect("可序列化"),
            json!({ "type": "terminalAvailability", "available": true })
        );
        assert_eq!(
            serde_json::to_value(terminal_availability(Access::ReadOnly, &ok)).expect("可序列化"),
            json!({ "type": "terminalAvailability", "available": false, "reason": TERMINAL_REQUIRES_TOKEN_REASON })
        );
        let broken = TerminalStatus { available: false, unavailable_reason: Some("no conpty".into()) };
        for access in [Access::Privileged, Access::ReadOnly] {
            assert_eq!(
                serde_json::to_value(terminal_availability(access, &broken)).expect("可序列化"),
                json!({ "type": "terminalAvailability", "available": false, "reason": "no conpty" })
            );
        }
    }

    #[test]
    fn existing_agents_carries_looks_seats_names_and_external_flags() {
        let mut store = AgentStateStore::new();
        store.insert(AgentState { palette: Some(2), repeat: Some(1), directory_name: Some("proj".into()), ..agent(5) });
        store.insert(AgentState { is_external: true, ..agent(2) });
        let seats = IndexMap::from([("5".to_owned(), PersistedSeat { seat_id: Some("chair-1".into()), ..Default::default() })]);
        assert_eq!(
            serde_json::to_value(existing_agents(store.agents(), &seats)).expect("可序列化"),
            json!({
                "type": "existingAgents",
                "agents": [5, 2],
                "agentMeta": { "2": {}, "5": { "palette": 2, "repeat": 1, "seatId": "chair-1" } },
                "directoryNames": { "5": "proj" },
                "externalAgents": { "2": true }
            })
        );
    }

    #[test]
    fn capabilities_list_the_provider_tool_sets() {
        let value = serde_json::to_value(provider_capabilities(&FakeProvider::default())).expect("可序列化");
        assert_eq!(value, json!({ "type": "providerCapabilities", "readingTools": ["Read"], "subagentToolNames": ["Task"] }));
    }
}
