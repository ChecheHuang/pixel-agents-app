//! `webviewReady`：送給一條連線的完整初始狀態（`handleWebviewReady`）。
//!
//! 順序前端依賴，照 TS（也是 `ws-initial-burst.json` 錄到的）：
//! officeAccess → providerCapabilities → terminalAvailability → characterProfilesLoaded → recentCharactersLoaded →
//! 素材（角色、寵物、地板、牆、地毯、家具）→ settingsLoaded → 用量（只有有權限的連線）→ areaMappingsLoaded →
//! directoriesLoaded → cardOrderLoaded → existingAgents → layoutLoaded → agent 目前的活動 → terminalSessionOpened
//! （只有有權限的連線）；最後才是非同步的 hooksStatus／hooksConsentRequest（Node 也是 await 之後才送）。
//!
//! 怎麼做到跟 Node 一樣「一口氣送完」：同步那一段在**同一個 World 工作**裡讀狀態並直接寫進這條連線的 channel。
//! 廣播也是在 World 執行緒上寫進同一條 channel，所以不可能有一則 agentCreated／工具訊息插在 existingAgents 與
//! layoutLoaded 之間（插進去的話前端會在版面還沒建好時收到角色的訊息）。
//! 素材訊息很大（數 MB），用 assets 區塊預先序列化好的 `Arc<str>`，每條連線只複製指標。

use std::path::PathBuf;
use std::sync::Arc;

use crate::assets::AssetCache;
use crate::core::context::ServerContext;
use crate::core::messages::{AgentId, ServerMessage, SettingsSnapshot};
use crate::core::resend::agent_activity_messages;
use crate::core::store::{Access, ClientChannel};
use crate::core::world::{World, WorldStopped};
use crate::hooks::consent::{hooks_consent_request, ConsentGateState};
use crate::hooks::install;
use crate::persistence::config::{self, HooksConsent, ProviderKey};
use crate::persistence::{card_order, characters, layout, recent, usage_limits};
use crate::terminal::TerminalSessions;

use super::views::{self, TerminalStatus};
use super::ClientConnection;

/// 送給一條連線的一則訊息：一般訊息，或預先序列化好的素材。
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Outgoing {
    Message(ServerMessage),
    Prebuilt(Arc<str>),
}

impl Outgoing {
    pub(crate) fn send(self, channel: &ClientChannel) {
        // 連線已關閉時送不出去：沒有人要收，不是錯誤（Node 的 safeSend 也是安靜地不送）。
        let _ = match self {
            Self::Message(message) => channel.send(&message),
            Self::Prebuilt(text) => channel.send_text(text),
        };
    }
}

/// 開場訊息的每一塊（在 World 上一次讀齊的快照）。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BurstParts {
    pub access: Access,
    pub terminal: TerminalStatus,
    pub capabilities: ServerMessage,
    pub profiles: ServerMessage,
    pub recent: ServerMessage,
    pub assets: Vec<Arc<str>>,
    pub settings: SettingsSnapshot,
    /// 用量條的訊息（帳號資料，只給有權限的連線）。
    pub usage: Vec<ServerMessage>,
    pub area_mappings: ServerMessage,
    pub directories: ServerMessage,
    pub card_order: ServerMessage,
    pub existing_agents: ServerMessage,
    pub layout: ServerMessage,
    pub activity: Vec<ServerMessage>,
    /// 有終端機的 agent（重新整理的瀏覽器或第二個分頁要重建抽屜分頁）。
    pub live_terminals: Vec<AgentId>,
}

/// 依前端要的順序排好（純計算）。權限的差別都在這裡：officeAccess、終端機可用性、用量、終端機重新宣告。
pub(crate) fn initial_burst(parts: BurstParts) -> Vec<Outgoing> {
    let privileged = parts.access == Access::Privileged;
    let head = [
        // 最先：唯讀的辦公室要在畫出按鈕之前就知道自己不能操作。
        ServerMessage::OfficeAccess { read_only: !privileged },
        // 在任何 agent 訊息之前。
        parts.capabilities,
        // 管整個終端機介面（+ 按鈕與抽屜），要在前端能對 agent 動作之前到。
        views::terminal_availability(parts.access, &parts.terminal),
        parts.profiles,
        parts.recent,
    ]
    .map(Outgoing::Message);
    let assets = parts.assets.into_iter().map(Outgoing::Prebuilt);
    let settings = std::iter::once(ServerMessage::SettingsLoaded(parts.settings));
    let usage = parts.usage.into_iter().filter(|_| privileged);
    // 區域對照要在 existingAgents 前（建立角色時挑座位要用）；卡片順序也是（卡片照順序出現，不會重排）。
    // 版面在 existingAgents 之後：前端先暫存 agent，收到 layoutLoaded 才建角色。活動在版面之後，角色才存在。
    let middle = [parts.area_mappings, parts.directories, parts.card_order, parts.existing_agents, parts.layout];
    let terminals = parts
        .live_terminals
        .into_iter()
        .filter(|_| privileged)
        .map(|agent_id| ServerMessage::TerminalSessionOpened { agent_id });
    // 跟廣播一樣，唯讀連線拿到的是拿掉一部分的版本
    let for_viewer = |message: ServerMessage| if privileged { message } else { message.read_only_version().unwrap_or(message) };
    head.into_iter()
        .chain(assets)
        .chain(settings.chain(usage).chain(middle).chain(parts.activity).chain(terminals).map(for_viewer).map(Outgoing::Message))
        .collect()
}

/// 開場要讀的外部資料（World 以外的）。
pub(crate) struct BurstSources {
    pub access: Access,
    pub terminals: Arc<TerminalSessions>,
    pub assets: Arc<AssetCache>,
    pub host_directory: PathBuf,
    /// 用量橋接有沒有裝（async 讀檔，先讀好）；None＝不送用量（唯讀連線，或提供者沒有用量橋接）。
    pub bridge_installed: Option<bool>,
}

/// 在 World 上讀齊開場的狀態。也做 TS 在這裡做的兩件事：把掃描器的開關跟存檔同步、還原外部 agent。
fn gather_burst(world: &mut World, sources: &BurstSources) -> BurstParts {
    let provider = Arc::clone(&world.provider);
    let terminal = TerminalStatus {
        available: sources.terminals.is_available(),
        unavailable_reason: sources.terminals.unavailable_reason(),
    };
    let profiles = characters::character_profiles_loaded_message(characters::ProfilesLoaded {
        save_id: None,
        profiles: characters::character_profiles(world),
        items: characters::wardrobe_items(world),
        agent_looks: Vec::new(),
    });
    let recent = recent::recent_characters_message(world);
    let config = config::read_config(&world.paths);
    let settings = views::settings_snapshot(world, &config);
    let usage = match sources.bridge_installed {
        Some(bridge_installed) if sources.access == Access::Privileged => {
            usage_limits::usage_snapshot_messages(world, usage_limits::UsageSnapshot { provider: &*provider, bridge_installed })
        }
        _ => Vec::new(),
    };
    let area_mappings = ServerMessage::AreaMappingsLoaded { mappings: config.area_mappings.clone() };
    let directories = views::directories_loaded(world, &sources.host_directory);

    // 伺服器重開後第一次掃描就要用存檔的設定。
    world.transcript.settings.watch_all_sessions = settings.watch_all_sessions;
    world.transcript.settings.hooks_enabled = settings.hooks_enabled;
    crate::transcript::restore_external_agents(world);

    let card_order = card_order::card_order_message(world);
    let seats = world.store.adapter().map(|adapter| adapter.load_seats()).unwrap_or_default();
    let agents = world.store.agents();
    let saved_layout = layout::read_layout_from_file(&world.paths);
    BurstParts {
        access: sources.access,
        terminal,
        capabilities: views::provider_capabilities(&*provider),
        profiles,
        recent,
        assets: sources.assets.webview_messages.clone(),
        settings,
        usage,
        area_mappings,
        directories,
        card_order,
        existing_agents: views::existing_agents(agents, &seats),
        // 沒有存檔就用內建預設；都沒有送 null（不是省略）。
        layout: ServerMessage::LayoutLoaded { layout: saved_layout.or_else(|| sources.assets.default_layout.clone()), was_reset: None },
        activity: agent_activity_messages(agents),
        live_terminals: agents.ids().into_iter().filter(|id| sources.terminals.has(*id)).collect(),
    }
}

/// 處理 `webviewReady`。回來時同步的開場與 hook 狀態都已經寫進 channel（後面的訊息的回覆一定排在它們後面）。
pub(crate) async fn send_initial_state(ctx: &Arc<ServerContext>, connection: &ClientConnection) -> Result<(), WorldStopped> {
    let privileged = connection.access == Access::Privileged;
    let bridge_installed = if privileged && ctx.provider.usage_report_parser().is_some() {
        Some(install::is_usage_bridge_installed(&ctx.paths).await)
    } else {
        None
    };
    let sources = BurstSources {
        access: connection.access,
        terminals: Arc::clone(&ctx.terminals),
        assets: ctx.assets.current(),
        host_directory: ctx.host_directory.clone(),
        bridge_installed,
    };
    let channel = connection.channel.clone();
    let asleep = ctx.terminals.asleep_ids();
    ctx.runtime
        .call(move |world| {
            initial_burst(gather_burst(world, &sources)).into_iter().for_each(|out| out.send(&channel));
            // 排在開場之後：前端要先認得這些 agent
            if privileged {
                asleep.into_iter().for_each(|agent_id| Outgoing::Message(ServerMessage::AgentAsleep { agent_id, asleep: true }).send(&channel));
            }
        })
        .await?;
    send_hooks_status(ctx, connection).await
}

/// 安裝狀態（不同於偏好：同意還沒回答時偏好預設是開的），以及第一次的同意詢問。
/// 安裝狀態是 async 讀檔，所以跟 Node 一樣排在同步的開場之後。同意紀錄在這一刻重新讀：另一個分頁可能剛回答過。
async fn send_hooks_status(ctx: &Arc<ServerContext>, connection: &ClientConnection) -> Result<(), WorldStopped> {
    let installed = install::are_hooks_installed(&ctx.paths).await;
    let channel = connection.channel.clone();
    let privileged = connection.access == Access::Privileged;
    ctx.runtime
        .call(move |world| {
            let provider = Arc::clone(&world.provider);
            let key = ProviderKey { paths: &world.paths, provider_id: provider.id() };
            let state = ConsentGateState {
                installed,
                hooks_enabled: config::hooks_enabled(key),
                consent_answered: config::hooks_consent(key) != HooksConsent::Unanswered,
                privileged,
            };
            let status = ServerMessage::HooksStatus { provider_id: provider.id().to_owned(), installed };
            std::iter::once(status)
                .chain(hooks_consent_request(state, &*provider))
                .for_each(|message| Outgoing::Message(message).send(&channel));
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::messages::AgentActivityStatus;
    use indexmap::IndexMap;
    use serde_json::{json, Value};

    const BURST_GOLDEN: &str = include_str!("../../../../scripts/server-conformance/golden/ws-initial-burst.json");

    /// golden 裡的訊息 type 順序，去掉開場之後才接著送的：hook 狀態（send_hooks_status）與上層資料夾（projects::greet）。
    fn golden_types(key: &str) -> Vec<String> {
        let result = serde_json::from_str::<Value>(BURST_GOLDEN).expect("golden 是合法 JSON")["result"].clone();
        result[key]
            .as_array()
            .expect("是陣列")
            .iter()
            .map(|m| m["type"].as_str().expect("有 type").to_owned())
            .filter(|t| t != "hooksStatus" && t != "hooksConsentRequest" && t != "projectRootsLoaded")
            .collect()
    }

    fn asset(type_name: &str) -> Arc<str> {
        Arc::from(json!({ "type": type_name }).to_string())
    }

    /// 跟 golden 錄的情境一樣：全新家目錄、沒有 agent、有素材。
    fn parts(access: Access) -> BurstParts {
        BurstParts {
            access,
            terminal: TerminalStatus { available: true, unavailable_reason: None },
            capabilities: ServerMessage::ProviderCapabilities { reading_tools: vec![], subagent_tool_names: vec![] },
            profiles: ServerMessage::CharacterProfilesLoaded { profiles: vec![], items: vec![], agent_looks: None, save_id: None },
            recent: ServerMessage::RecentCharactersLoaded { recent: vec![] },
            assets: ["characterSpritesLoaded", "petSpritesLoaded", "floorTilesLoaded", "wallTilesLoaded", "carpetTilesLoaded", "furnitureAssetsLoaded"]
                .map(asset)
                .to_vec(),
            settings: SettingsSnapshot {
                sound_enabled: true,
                last_seen_version: String::new(),
                extension_version: String::new(),
                watch_all_sessions: false,
                always_show_labels: false,
                ghost_headless_agents: false,
                hooks_enabled: true,
                hooks_info_shown: false,
                external_asset_directories: vec![],
                show_areas: false,
                bypass_permissions: false,
                show_host_directories: false,
            },
            usage: vec![
                ServerMessage::UsageBridgeStatus {
                    provider_id: "claude".into(),
                    provider_name: "Claude Code".into(),
                    installed: false,
                    disclosure: String::new(),
                    error: None,
                },
                ServerMessage::UsageLimits { provider_id: "claude".into(), five_hour: None, seven_day: None, updated_at: None },
            ],
            area_mappings: ServerMessage::AreaMappingsLoaded { mappings: IndexMap::new() },
            directories: ServerMessage::DirectoriesLoaded { directories: vec![] },
            card_order: ServerMessage::CardOrderLoaded { order: vec![] },
            existing_agents: ServerMessage::ExistingAgents {
                directory_paths: Default::default(),
                agents: vec![],
                agent_meta: Default::default(),
                directory_names: Default::default(),
                external_agents: Default::default(),
            },
            layout: ServerMessage::LayoutLoaded { layout: Some(json!({})), was_reset: None },
            activity: vec![],
            live_terminals: vec![],
        }
    }

    fn types(burst: &[Outgoing]) -> Vec<String> {
        burst
            .iter()
            .map(|out| match out {
                Outgoing::Message(message) => message.type_name().to_owned(),
                Outgoing::Prebuilt(text) => {
                    serde_json::from_str::<Value>(text).expect("合法 JSON")["type"].as_str().expect("有 type").to_owned()
                }
            })
            .collect()
    }

    #[test]
    fn privileged_burst_matches_the_node_golden_order() {
        assert_eq!(types(&initial_burst(parts(Access::Privileged))), golden_types("privilegedBurst"));
    }

    #[test]
    fn read_only_burst_matches_the_node_golden_order() {
        // 唯讀：沒有用量（帳號資料）。
        assert_eq!(types(&initial_burst(parts(Access::ReadOnly))), golden_types("readOnlyBurst"));
    }

    #[test]
    fn office_access_is_first_and_says_whether_the_office_is_read_only() {
        for (access, read_only) in [(Access::Privileged, false), (Access::ReadOnly, true)] {
            let burst = initial_burst(parts(access));
            assert_eq!(burst[0], Outgoing::Message(ServerMessage::OfficeAccess { read_only }));
        }
    }

    #[test]
    fn prebuilt_assets_are_sent_as_the_same_shared_text() {
        let base = parts(Access::Privileged);
        let first_asset = Arc::clone(&base.assets[0]);
        let burst = initial_burst(base);
        let sent = burst.iter().find_map(|out| match out {
            Outgoing::Prebuilt(text) => Some(Arc::clone(text)),
            Outgoing::Message(_) => None,
        });
        // 同一個配置（只複製指標，沒有重新序列化）。
        assert!(sent.is_some_and(|text| Arc::ptr_eq(&text, &first_asset)));
    }

    #[test]
    fn activity_follows_the_layout_and_live_terminals_come_last_for_privileged_connections_only() {
        let with_agent = |access| BurstParts {
            activity: vec![ServerMessage::AgentStatus { id: 3, status: AgentActivityStatus::Waiting, awaiting_input: None }],
            live_terminals: vec![3],
            ..parts(access)
        };
        let privileged = types(&initial_burst(with_agent(Access::Privileged)));
        assert_eq!(privileged[privileged.len() - 3..], ["layoutLoaded", "agentStatus", "terminalSessionOpened"]);
        let read_only = types(&initial_burst(with_agent(Access::ReadOnly)));
        assert_eq!(read_only[read_only.len() - 2..], ["layoutLoaded", "agentStatus"]);
    }

    #[test]
    fn a_second_tab_gets_the_identical_burst() {
        // golden：第二個分頁收到的一模一樣（開場是狀態的純函式）。
        let result = serde_json::from_str::<Value>(BURST_GOLDEN).expect("golden 是合法 JSON")["result"].clone();
        assert_eq!(result["secondTabBurstIdentical"], json!(true));
        assert_eq!(initial_burst(parts(Access::Privileged)), initial_burst(parts(Access::Privileged)));
    }
}
