//! `/ws` 上的訊息：`core/src/messages.ts`（由 asyncapi.yaml 產生）的 Rust 版。
//!
//! 前端（pixel-agents/webview-ui）不改，所以欄位名稱、`type` 字串、哪些欄位省略都要跟 Node 送的一模一樣：
//! - Node 用 `JSON.stringify`：值是 `undefined` 的欄位整個不出現。這裡對應成 `Option` 加
//!   `skip_serializing_if = "Option::is_none"`；值是 `false` 但 TS 寫成 `x || undefined` 的，呼叫端要自己傳 `None`。
//! - messages.ts 沒列、但 server 真的會送的欄位（例如 agentCreated 的 isTeammate）也在這裡，旁邊有註明出處。
//!   前端讀得到它們，少送會壞。
//! - JS 物件以整數為 key 時會依數字由小到大排（`{3:..,1:..}` 序列化成 `{"1":..,"3":..}`），
//!   所以 agent id 為 key 的對照表用 `BTreeMap<AgentId, _>`；字串 key 保留加入順序，用 `IndexMap`。
//!
//! 送給前端的 JSON 欄位順序跟 TS 不一定相同（前端不在意順序）；比對 Node 與 Rust 輸出時要以「值相等」比，不要比字串。

use std::collections::BTreeMap;

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// agent 的編號。前端的子 agent 角色用負數，但那是前端自己產生的；server 端只有正數
/// （子 agent 影子 store 從 1_000_000 起算，見 transcript 區塊）。
pub type AgentId = u32;

/// 精靈圖：每格是 `''`（透明）、`#RRGGBB` 或 `#RRGGBBAA`。
pub type SpriteData = Vec<Vec<String>>;

// ── Server → client ─────────────────────────────────────────

/// server 送給前端的訊息。`type` 欄位是變體名稱的小駝峰（`AgentCreated` → `"agentCreated"`）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ServerMessage {
    ProviderCapabilities {
        reading_tools: Vec<String>,
        subagent_tool_names: Vec<String>,
    },
    AgentCreated {
        id: AgentId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        directory_name: Option<String>,
        /// 工坊專用：工作資料夾的完整路徑（只有我們開的 agent）。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        directory_path: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        is_external: Option<bool>,
        /// messages.ts 沒列；agentMessages.ts 會送。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        is_teammate: Option<bool>,
        /// messages.ts 沒列；agentMessages.ts 會送。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        teammate_name: Option<String>,
        /// messages.ts 沒列；agentMessages.ts 會送。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        parent_agent_id: Option<AgentId>,
        /// messages.ts 沒列；agentMessages.ts 會送。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        team_name: Option<String>,
        /// messages.ts 沒列；agentMessages.ts 會送。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hooks_only: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        palette: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        repeat: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seat_id: Option<String>,
    },
    AgentClosed {
        id: AgentId,
    },
    AgentSelected {
        id: AgentId,
    },
    ExistingAgents {
        agents: Vec<AgentId>,
        agent_meta: BTreeMap<AgentId, AgentSeatMeta>,
        directory_names: BTreeMap<AgentId, String>,
        /// 工坊專用：跟 `agentCreated` 的 `directoryPath` 一樣。
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        directory_paths: BTreeMap<AgentId, String>,
        external_agents: BTreeMap<AgentId, bool>,
    },
    AgentStatus {
        id: AgentId,
        status: AgentActivityStatus,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        awaiting_input: Option<bool>,
    },
    /// 這一輪做完了，但最後一個指令是失敗的（緊接在這一輪結束的 agentStatus waiting 後面送）。辦公室的角色會抱頭。
    AgentTurnFailed {
        id: AgentId,
    },
    /// 被方案的用量上限擋下來，在等重置（緊接在 agentStatus idle 後面送）。之後任何一則 agentStatus 都代表不是了。
    AgentUsageLimited {
        id: AgentId,
        /// epoch 秒；CLI 沒說就不帶。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        resets_at: Option<u64>,
    },
    AgentToolStart {
        id: AgentId,
        tool_id: String,
        status: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool_name: Option<String>,
        /// transcriptParser.ts 送的是 `agent.permissionSent`（可能是 false），其他地方是 `|| undefined`。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        permission_active: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        run_in_background: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        is_teammate_spawn: Option<bool>,
    },
    AgentToolDone {
        id: AgentId,
        tool_id: String,
    },
    /// 工坊專用：這個 agent 剛跑完的工具提到了這些圖片檔（絕對路徑；在不在、是不是新的由工坊判斷）。
    AgentImages {
        id: AgentId,
        paths: Vec<String>,
    },
    AgentToolsClear {
        id: AgentId,
    },
    AgentToolPermission {
        id: AgentId,
    },
    AgentToolPermissionClear {
        id: AgentId,
    },
    SubagentToolStart {
        id: AgentId,
        parent_tool_id: String,
        tool_id: String,
        status: String,
    },
    SubagentToolDone {
        id: AgentId,
        parent_tool_id: String,
        tool_id: String,
    },
    SubagentClear {
        id: AgentId,
        parent_tool_id: String,
    },
    SubagentToolPermission {
        id: AgentId,
        parent_tool_id: String,
    },
    AgentTeamInfo {
        id: AgentId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        team_name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent_name: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        is_team_lead: Option<bool>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lead_agent_id: Option<AgentId>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        team_uses_tmux: Option<bool>,
    },
    AgentContextUsage {
        id: AgentId,
        context_tokens: u64,
        max_context_tokens: u64,
    },
    LayoutLoaded {
        /// 沒有版面時送 `null`（不是省略）：Node 寫的是 `savedLayout ?? defaultLayout ?? null`。
        layout: Option<Value>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        was_reset: Option<bool>,
    },
    FurnitureAssetsLoaded {
        catalog: Vec<FurnitureAssetMessage>,
        sprites: IndexMap<String, SpriteData>,
    },
    CharacterProfilesLoaded {
        profiles: Vec<CharacterProfile>,
        /// messages.ts 標成選填，但 server 一定會送（characterProfilesLoadedMessage）。
        items: Vec<WardrobeItem>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent_looks: Option<Vec<AgentLook>>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        save_id: Option<String>,
    },
    RecentCharactersLoaded {
        recent: Vec<u32>,
    },
    CharacterSpritesLoaded {
        characters: Vec<CharacterSpriteSet>,
    },
    PetSpritesLoaded {
        pets: Vec<PetSpriteFrameSet>,
        pet_names: Vec<String>,
    },
    FloorTilesLoaded {
        sprites: Vec<SpriteData>,
    },
    WallTilesLoaded {
        sets: Vec<Vec<SpriteData>>,
    },
    CarpetTilesLoaded {
        sets: Vec<Vec<SpriteData>>,
    },
    OfficeAccess {
        read_only: bool,
    },
    SettingsLoaded(SettingsSnapshot),
    BypassPermissionsUpdated {
        enabled: bool,
    },
    HooksStatus {
        provider_id: String,
        installed: bool,
    },
    HooksConsentRequest {
        provider_id: String,
        headline: String,
        disclosure: String,
    },
    UsageBridgeStatus {
        provider_id: String,
        provider_name: String,
        installed: bool,
        disclosure: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    UsageLimits {
        provider_id: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        five_hour: Option<UsageWindow>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seven_day: Option<UsageWindow>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        updated_at: Option<u64>,
    },
    ExternalAssetDirectoriesUpdated {
        dirs: Vec<String>,
    },
    AreaMappingsLoaded {
        mappings: IndexMap<String, Vec<String>>,
    },
    CardOrderLoaded {
        order: Vec<AgentId>,
    },
    DirectoriesLoaded {
        directories: Vec<Directory>,
    },
    DirectorySaved {
        directory: Directory,
    },
    DirectoryRejected {
        path: String,
        reason: String,
    },
    DirectorySuggestions {
        paths: Vec<String>,
    },
    /// 工坊專用：自動偵測 git repo 的上層資料夾；`error` 是這次修改被拒絕的原因。
    ProjectRootsLoaded {
        roots: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        error: Option<String>,
    },
    ConversationsLoaded {
        directories: Vec<DirectoryConversations>,
    },
    ConversationSearchResults {
        query: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        directory_path: Option<String>,
        limit: usize,
        results: Vec<FoundConversation>,
        more: bool,
    },
    TerminalAvailability {
        available: bool,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        reason: Option<String>,
    },
    TerminalSessionOpened {
        agent_id: AgentId,
    },
    TerminalSessionClosed {
        agent_id: AgentId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exit_code: Option<i32>,
    },
    /// Node 版沒有（工坊專用）：agent 開不起來，或一啟動就結束。角色會消失，不說原因使用者只看到畫面閃一下。
    AgentLaunchFailed {
        /// 有開起來過才有。
        #[serde(default, skip_serializing_if = "Option::is_none")]
        agent_id: Option<AgentId>,
        reason: String,
        /// 終端機最後幾行（程式自己印的錯誤）。
        output: Vec<String>,
    },
    /// Node 版沒有（工坊專用）：agent 睡著或醒了，見 `terminal::nap`。
    AgentAsleep {
        agent_id: AgentId,
        asleep: bool,
    },
    AgentDiagnostics {
        agents: Vec<AgentDiagnosticsEntry>,
    },
    /// Node 版沒有（工坊專用）：同一個 agent 換了 session（`/clear` 或 `/resume`）。網頁自己以 session 為 key 記的東西
    /// （終端機背景、小怪獸）靠它知道換到哪裡；`cleared` 才是同一個 agent 重新開始，記的東西要跟著搬。
    AgentSessionChanged {
        agent_id: AgentId,
        previous_session_id: String,
        session_id: String,
        #[serde(rename = "cleared")]
        is_clear: bool,
    },
    /// Node 版沒有（工坊專用）：每個 agent 的 session 與名字、使用者自己取的 session 名字。見 `persistence::display_names`。
    AgentNames {
        agents: BTreeMap<AgentId, AgentNameEntry>,
        /// session id → 名字，只放使用者自己取的（左邊對話清單用）。
        sessions: IndexMap<String, String>,
    },
}

impl ServerMessage {
    /// 訊息的 `type` 字串。用來做 PRIVILEGED_BROADCAST_TYPES 這類過濾與記錄，不必整個序列化。
    pub fn type_name(&self) -> &'static str {
        match self {
            Self::ProviderCapabilities { .. } => "providerCapabilities",
            Self::AgentCreated { .. } => "agentCreated",
            Self::AgentClosed { .. } => "agentClosed",
            Self::AgentSelected { .. } => "agentSelected",
            Self::ExistingAgents { .. } => "existingAgents",
            Self::AgentStatus { .. } => "agentStatus",
            Self::AgentTurnFailed { .. } => "agentTurnFailed",
            Self::AgentUsageLimited { .. } => "agentUsageLimited",
            Self::AgentToolStart { .. } => "agentToolStart",
            Self::AgentToolDone { .. } => "agentToolDone",
            Self::AgentImages { .. } => "agentImages",
            Self::AgentToolsClear { .. } => "agentToolsClear",
            Self::AgentToolPermission { .. } => "agentToolPermission",
            Self::AgentToolPermissionClear { .. } => "agentToolPermissionClear",
            Self::SubagentToolStart { .. } => "subagentToolStart",
            Self::SubagentToolDone { .. } => "subagentToolDone",
            Self::SubagentClear { .. } => "subagentClear",
            Self::SubagentToolPermission { .. } => "subagentToolPermission",
            Self::AgentTeamInfo { .. } => "agentTeamInfo",
            Self::AgentContextUsage { .. } => "agentContextUsage",
            Self::LayoutLoaded { .. } => "layoutLoaded",
            Self::FurnitureAssetsLoaded { .. } => "furnitureAssetsLoaded",
            Self::CharacterProfilesLoaded { .. } => "characterProfilesLoaded",
            Self::RecentCharactersLoaded { .. } => "recentCharactersLoaded",
            Self::CharacterSpritesLoaded { .. } => "characterSpritesLoaded",
            Self::PetSpritesLoaded { .. } => "petSpritesLoaded",
            Self::FloorTilesLoaded { .. } => "floorTilesLoaded",
            Self::WallTilesLoaded { .. } => "wallTilesLoaded",
            Self::CarpetTilesLoaded { .. } => "carpetTilesLoaded",
            Self::OfficeAccess { .. } => "officeAccess",
            Self::SettingsLoaded(_) => "settingsLoaded",
            Self::BypassPermissionsUpdated { .. } => "bypassPermissionsUpdated",
            Self::HooksStatus { .. } => "hooksStatus",
            Self::HooksConsentRequest { .. } => "hooksConsentRequest",
            Self::UsageBridgeStatus { .. } => "usageBridgeStatus",
            Self::UsageLimits { .. } => "usageLimits",
            Self::ExternalAssetDirectoriesUpdated { .. } => "externalAssetDirectoriesUpdated",
            Self::AreaMappingsLoaded { .. } => "areaMappingsLoaded",
            Self::CardOrderLoaded { .. } => "cardOrderLoaded",
            Self::DirectoriesLoaded { .. } => "directoriesLoaded",
            Self::DirectorySaved { .. } => "directorySaved",
            Self::DirectoryRejected { .. } => "directoryRejected",
            Self::DirectorySuggestions { .. } => "directorySuggestions",
            Self::ProjectRootsLoaded { .. } => "projectRootsLoaded",
            Self::ConversationsLoaded { .. } => "conversationsLoaded",
            Self::ConversationSearchResults { .. } => "conversationSearchResults",
            Self::TerminalAvailability { .. } => "terminalAvailability",
            Self::TerminalSessionOpened { .. } => "terminalSessionOpened",
            Self::TerminalSessionClosed { .. } => "terminalSessionClosed",
            Self::AgentLaunchFailed { .. } => "agentLaunchFailed",
            Self::AgentAsleep { .. } => "agentAsleep",
            Self::AgentDiagnostics { .. } => "agentDiagnostics",
            Self::AgentSessionChanged { .. } => "agentSessionChanged",
            Self::AgentNames { .. } => "agentNames",
        }
    }

    /// 只給有權限（帶對 token）的連線的廣播：操作者帳號的用量不給唯讀的旁觀者看（usageLimits.ts 的 PRIVILEGED_BROADCAST_TYPES），
    /// 啟動失敗的說明帶著終端機內容與這台電腦的路徑，也不給；圖片檔的路徑同理。
    pub fn is_privileged_only(&self) -> bool {
        matches!(
            self,
            Self::UsageLimits { .. } | Self::UsageBridgeStatus { .. } | Self::ProjectRootsLoaded { .. } | Self::AgentLaunchFailed { .. } | Self::AgentImages { .. }
        )
    }

    /// 唯讀連線（沒帶 token，例如分享出去的連結）看到的版本；跟原本一樣就回 None。
    /// 自動偵測會列出上層資料夾底下所有 repo，旁觀者不需要知道這台電腦有哪些專案、最近在做哪個。
    pub fn read_only_version(&self) -> Option<Self> {
        match self {
            Self::DirectoriesLoaded { directories } => Some(Self::DirectoriesLoaded {
                directories: directories
                    .iter()
                    .filter(|directory| directory.source != DirectorySource::Detected)
                    .map(|directory| Directory { last_used: None, ..directory.clone() })
                    .collect(),
            }),
            Self::AgentCreated { directory_path: Some(_), .. } => {
                let mut message = self.clone();
                if let Self::AgentCreated { directory_path, .. } = &mut message {
                    *directory_path = None;
                }
                Some(message)
            }
            Self::ExistingAgents { directory_paths, .. } if !directory_paths.is_empty() => {
                let mut message = self.clone();
                if let Self::ExistingAgents { directory_paths, .. } = &mut message {
                    directory_paths.clear();
                }
                Some(message)
            }
            _ => None,
        }
    }

    /// 序列化成要送上 WebSocket 的文字。
    pub fn to_json(&self) -> String {
        // 這些型別只有字串、數字、布林、陣列與字串 key 的對照表，serde_json 對它們不會失敗；
        // 真的失敗代表型別定義寫錯，要在測試裡就爆出來，所以用 expect。
        serde_json::to_string(self).expect("ServerMessage 一定能序列化")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AgentActivityStatus {
    Active,
    Waiting,
    /// 使用者中斷了這一輪：沒在忙，但也不是做完（不出完成提示）。
    Idle,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSeatMeta {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seat_id: Option<String>,
}

/// settingsLoaded 的內容（clientMessageHandler.ts 的 settingsSnapshot）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SettingsSnapshot {
    pub sound_enabled: bool,
    pub last_seen_version: String,
    pub extension_version: String,
    pub watch_all_sessions: bool,
    pub always_show_labels: bool,
    pub ghost_headless_agents: bool,
    pub hooks_enabled: bool,
    pub hooks_info_shown: bool,
    pub external_asset_directories: Vec<String>,
    pub show_areas: bool,
    pub bypass_permissions: bool,
    pub show_host_directories: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FurnitureAssetMessage {
    pub id: String,
    pub name: String,
    pub label: String,
    pub category: String,
    pub file: String,
    pub width: u32,
    pub height: u32,
    pub footprint_w: u32,
    pub footprint_h: u32,
    pub is_desk: bool,
    pub can_place_on_walls: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub can_place_on_surfaces: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_tiles: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orientation: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mirror_side: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation_scheme: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub animation_group: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame: Option<u32>,
}

/// 角色設定（每個部位一個 wardrobe 零件 id，加上顏色與像素修改）。驗證規則在 persistence 區塊（characterProfiles.ts）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterProfile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    pub body: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eye_shape: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub eye_rows: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub utop: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub under: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hair: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub beard: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub top: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jacket: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pants: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shoes: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hat: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub necklace: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lanyard: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub earrings: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shades: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hairshades: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colors: Option<IndexMap<String, CharacterColor>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub edits: Option<IndexMap<String, CharacterPixelEdits>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub v: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CharacterColor {
    pub h: f64,
    pub s: f64,
    pub b: f64,
    pub c: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub colorize: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette: Option<String>,
}

/// `cells[frame][pixel]`：`"#rrggbb"` 是畫上去，`null` 是擦掉（所以內層是 `Option<String>`，`None` 要序列化成 null）。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CharacterPixelEdits {
    pub cells: IndexMap<String, IndexMap<String, Option<String>>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AgentLook {
    pub id: AgentId,
    pub palette: u32,
    pub repeat: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WardrobeItem {
    pub id: String,
    pub piece: String,
    pub label: String,
    pub base: String,
    pub png: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CharacterSpriteSet {
    pub down: Vec<SpriteData>,
    pub up: Vec<SpriteData>,
    pub right: Vec<SpriteData>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PetSpriteFrameSet {
    pub walk_down: Vec<SpriteData>,
    pub idle_down: Vec<SpriteData>,
    pub walk_up: Vec<SpriteData>,
    pub idle_up: Vec<SpriteData>,
    pub walk_right: Vec<SpriteData>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UsageWindow {
    pub used_percentage: f64,
    pub resets_at: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Directory {
    pub name: String,
    pub path: String,
    pub source: DirectorySource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub characters: Option<Vec<u32>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub character_order: Option<DirectoryCharacterOrder>,
    /// 工坊的資料夾面板：分組用的標籤。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    /// 最後一次在這裡開 agent 的時間（毫秒）；沒開過就沒有。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_used: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DirectorySource {
    User,
    Host,
    /// 在使用者設定的上層資料夾底下自動找到的 git repo（工坊專用）。
    Detected,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum DirectoryCharacterOrder {
    #[default]
    Priority,
    Random,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DirectoryConversations {
    pub name: String,
    pub path: String,
    pub conversations: Vec<Conversation>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub more: Option<bool>,
    /// 資料夾已經不在硬碟上（被刪掉或改名）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Conversation {
    pub session_id: String,
    pub title: String,
    pub updated_at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<AgentId>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundConversation {
    pub directory_path: String,
    pub directory_name: String,
    pub conversation: Conversation,
}

/// `agentNames` 裡的一個 agent。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentNameEntry {
    pub session_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// 使用者自己取的（不是程式自動取的）。
    #[serde(rename = "chosen")]
    pub is_chosen: bool,
}

/// 除錯面板的連線診斷（agentDiagnostics.ts 的 AgentDiagnosticsEntry）。`lastDataAt` 是 0 代表「從來沒有」，照樣送。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentDiagnosticsEntry {
    pub id: AgentId,
    pub project_dir: String,
    pub project_dir_exists: bool,
    pub jsonl_file: String,
    pub jsonl_exists: bool,
    pub file_size: u64,
    pub file_offset: u64,
    pub last_data_at: u64,
    pub lines_processed: u64,
}

// ── Client → server ─────────────────────────────────────────

/// 前端送來的訊息。
///
/// TS 的處理器拿到的是 `Record<string, unknown>`，各欄位自己驗證；這裡對 TS 會自己檢查型別的欄位
/// （palette、order、mappings、seats、limits、choice、providerId，以及 `typeof msg.enabled === 'boolean'` 那幾個）
/// 保留成 `Value`，由 client 區塊照 TS 的規則驗證。其餘欄位 TS 是直接轉型使用，這裡宣告成正確型別：
/// 型別不對的訊息解析失敗、整則忽略（Node 會照樣處理）。官方前端不會送出這種訊息，差異只影響手寫的惡意輸入。
///
/// 先用 [`client_message_type`] 取出 `type`（唯讀連線被拒時要依 type 回答，即使欄位壞掉），再用
/// `serde_json::from_value::<ClientMessage>` 解析。
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum ClientMessage {
    WebviewReady,
    LaunchAgent {
        #[serde(default)]
        directory_path: Option<String>,
        #[serde(default)]
        palette: Value,
    },
    /// 標準模式下由前端自己處理（聚焦抽屜分頁），server 不做事。
    FocusAgent {
        #[serde(default)]
        id: Value,
    },
    CloseAgent {
        id: AgentId,
    },
    SaveAgentSeats {
        #[serde(default)]
        seats: Value,
    },
    SaveLayout {
        #[serde(default)]
        layout: Value,
    },
    SaveCharacterProfiles {
        #[serde(default)]
        profiles: Value,
        #[serde(default)]
        save_id: Value,
        #[serde(default)]
        items: Value,
    },
    SetSoundEnabled {
        #[serde(default)]
        enabled: Value,
    },
    SetLastSeenVersion {
        #[serde(default)]
        version: Value,
    },
    SetAlwaysShowLabels {
        #[serde(default)]
        enabled: Value,
    },
    SetGhostHeadlessAgents {
        #[serde(default)]
        enabled: Value,
    },
    SetHooksEnabled {
        #[serde(default)]
        provider_id: Value,
        #[serde(default)]
        enabled: Value,
    },
    HooksConsentResponse {
        #[serde(default)]
        provider_id: Value,
        #[serde(default)]
        choice: Value,
    },
    SetUsageBridgeEnabled {
        #[serde(default)]
        provider_id: Value,
        #[serde(default)]
        enabled: Value,
    },
    SetHooksInfoShown,
    SetWatchAllSessions {
        #[serde(default)]
        enabled: Value,
    },
    /// 以下四個只有 VS Code 版會處理；標準模式收到不做事（clientMessageHandler.ts 的 default 分支）。
    ExportLayout,
    ImportLayout,
    ExportFile {
        #[serde(default)]
        filename: Value,
        #[serde(default)]
        data_base64: Value,
    },
    OpenSessionsFolder,
    AddExternalAssetDirectory {
        #[serde(default)]
        path: Option<String>,
    },
    RemoveExternalAssetDirectory {
        #[serde(default)]
        path: Option<String>,
    },
    SaveAreaMappings {
        #[serde(default)]
        mappings: Value,
    },
    SaveCardOrder {
        #[serde(default)]
        order: Value,
    },
    SetShowAreas {
        #[serde(default)]
        enabled: Value,
    },
    SetBypassPermissions {
        #[serde(default)]
        enabled: Value,
    },
    SetShowHostDirectories {
        #[serde(default)]
        enabled: Value,
    },
    /// 資料夾三種訊息原樣交給 directories 區塊驗證（directories.ts 的 handleDirectoryClientMessage 讀整個物件）。
    SaveDirectory(serde_json::Map<String, Value>),
    RemoveDirectory(serde_json::Map<String, Value>),
    RequestDirectorySuggestions,
    RequestConversations {
        #[serde(default)]
        limits: Value,
    },
    /// conversationQueryFrom 讀整個物件。
    SearchConversations(serde_json::Map<String, Value>),
    /// resumeRequest 讀整個物件。
    ResumeConversation(serde_json::Map<String, Value>),
    RequestDiagnostics,
    /// 以下三個 Node 版沒有（工坊專用，見 `persistence::display_names`）。回 `agentNames` 給發訊者。
    RequestAgentNames,
    /// 改 agent 的名字（存在它目前的 session 底下）；`chosen` 沒給＝沿用原本的。
    RenameAgent {
        id: AgentId,
        name: String,
        #[serde(default)]
        chosen: Option<bool>,
    },
    /// 搬舊資料：`{ <sessionId>: { name, chosen } }`，只補還沒有名字的 session。
    ImportAgentNames {
        #[serde(default)]
        sessions: Value,
    },
    /// 工坊專用：把閒置超過 `idleMs` 的 agent 收掉程序（見 `terminal::nap`）；`viewing` 是這個頁面正在看的。
    SleepIdleAgents {
        viewing: Vec<AgentId>,
        idle_ms: u64,
    },
    /// 工坊專用：自動偵測 git repo 的上層資料夾（見 `persistence::projects`）。
    AddProjectRoot {
        path: String,
    },
    RemoveProjectRoot {
        path: String,
    },
    RescanProjects,
    /// 工坊專用：叫醒睡著的 agent（使用者點進它的終端機）。
    WakeAgent {
        id: AgentId,
    },
    /// 不認得的 type：照 Node 的 default 分支忽略。
    #[serde(other)]
    Unknown,
}

/// 訊息的 `type`（不是物件或沒有字串 type 就是 None）。
pub fn client_message_type(raw: &Value) -> Option<&str> {
    raw.as_object()?.get("type")?.as_str()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn to_value(message: &ServerMessage) -> Value {
        serde_json::from_str(&message.to_json()).expect("合法 JSON")
    }

    #[test]
    fn read_only_viewers_do_not_learn_which_projects_this_computer_has() {
        let directory = |name: &str, source| Directory {
            name: name.into(),
            path: format!("/{name}"),
            source,
            characters: None,
            character_order: None,
            tags: vec![],
            last_used: Some(5),
        };
        let listed = ServerMessage::DirectoriesLoaded {
            directories: vec![directory("mine", DirectorySource::User), directory("found", DirectorySource::Detected)],
        };
        let mine = Directory { last_used: None, ..directory("mine", DirectorySource::User) };
        assert_eq!(listed.read_only_version(), Some(ServerMessage::DirectoriesLoaded { directories: vec![mine] }));
        assert_eq!(ServerMessage::AgentClosed { id: 1 }.read_only_version(), None);
    }

    #[test]
    fn agent_created_omits_absent_fields_and_carries_the_extra_ones() {
        let message = ServerMessage::AgentCreated {
            id: 3,
            directory_name: Some("repo".into()),
            directory_path: None,
            is_external: None,
            is_teammate: Some(true),
            teammate_name: Some("alice".into()),
            parent_agent_id: Some(1),
            team_name: None,
            hooks_only: None,
            palette: Some(2),
            repeat: Some(0),
            seat_id: None,
        };
        assert_eq!(
            to_value(&message),
            json!({
                "type": "agentCreated", "id": 3, "directoryName": "repo", "isTeammate": true,
                "teammateName": "alice", "parentAgentId": 1, "palette": 2, "repeat": 0
            })
        );
    }

    #[test]
    fn layout_loaded_sends_null_rather_than_omitting_the_layout() {
        let message = ServerMessage::LayoutLoaded { layout: None, was_reset: None };
        assert_eq!(to_value(&message), json!({ "type": "layoutLoaded", "layout": null }));
    }

    #[test]
    fn agent_keyed_maps_serialize_with_numeric_order_like_js_objects() {
        let message = ServerMessage::ExistingAgents {
            directory_paths: BTreeMap::new(),
            agents: vec![10, 2],
            agent_meta: BTreeMap::from([(10, AgentSeatMeta::default()), (2, AgentSeatMeta::default())]),
            directory_names: BTreeMap::new(),
            external_agents: BTreeMap::from([(2, true)]),
        };
        assert_eq!(
            message.to_json(),
            r#"{"type":"existingAgents","agents":[10,2],"agentMeta":{"2":{},"10":{}},"directoryNames":{},"externalAgents":{"2":true}}"#
        );
    }

    #[test]
    fn settings_loaded_flattens_the_snapshot_beside_type() {
        let snapshot = SettingsSnapshot {
            sound_enabled: true,
            last_seen_version: String::new(),
            extension_version: "1.6.0".into(),
            watch_all_sessions: false,
            always_show_labels: false,
            ghost_headless_agents: false,
            hooks_enabled: true,
            hooks_info_shown: false,
            external_asset_directories: vec![],
            show_areas: false,
            bypass_permissions: false,
            show_host_directories: false,
        };
        let value = to_value(&ServerMessage::SettingsLoaded(snapshot));
        assert_eq!(value["type"], "settingsLoaded");
        assert_eq!(value["extensionVersion"], "1.6.0");
        assert_eq!(value["hooksEnabled"], true);
    }

    #[test]
    fn type_name_matches_the_serialized_type_for_every_variant_tested() {
        let samples = [
            ServerMessage::AgentClosed { id: 1 },
            ServerMessage::AgentToolsClear { id: 1 },
            ServerMessage::TerminalSessionOpened { agent_id: 1 },
            ServerMessage::UsageLimits { provider_id: "claude".into(), five_hour: None, seven_day: None, updated_at: None },
            ServerMessage::AgentStatus { id: 1, status: AgentActivityStatus::Waiting, awaiting_input: Some(false) },
            ServerMessage::AgentUsageLimited { id: 1, resets_at: Some(5) },
            ServerMessage::AgentTurnFailed { id: 1 },
        ];
        for message in samples {
            assert_eq!(to_value(&message)["type"], message.type_name());
        }
    }

    #[test]
    fn only_usage_messages_are_privileged() {
        assert!(ServerMessage::UsageLimits { provider_id: "c".into(), five_hour: None, seven_day: None, updated_at: None }
            .is_privileged_only());
        assert!(!ServerMessage::AgentClosed { id: 1 }.is_privileged_only());
    }

    #[test]
    fn client_messages_parse_by_type_and_unknown_types_are_tolerated() {
        let launch: ClientMessage =
            serde_json::from_value(json!({ "type": "launchAgent", "directoryPath": "/x", "palette": 3 })).expect("可解析");
        assert_eq!(launch, ClientMessage::LaunchAgent { directory_path: Some("/x".into()), palette: json!(3) });
        let unknown: ClientMessage = serde_json::from_value(json!({ "type": "somethingNew", "x": 1 })).expect("可解析");
        assert_eq!(unknown, ClientMessage::Unknown);
        let ready: ClientMessage = serde_json::from_value(json!({ "type": "webviewReady" })).expect("可解析");
        assert_eq!(ready, ClientMessage::WebviewReady);
    }

    #[test]
    fn workshop_name_messages_parse_with_optional_chosen() {
        let rename: ClientMessage = serde_json::from_value(json!({ "type": "renameAgent", "id": 3, "name": "小明" })).expect("可解析");
        assert_eq!(rename, ClientMessage::RenameAgent { id: 3, name: "小明".into(), chosen: None });
        let chosen: ClientMessage =
            serde_json::from_value(json!({ "type": "renameAgent", "id": 3, "name": "", "chosen": true })).expect("可解析");
        assert_eq!(chosen, ClientMessage::RenameAgent { id: 3, name: String::new(), chosen: Some(true) });
        assert!(serde_json::from_value::<ClientMessage>(json!({ "type": "renameAgent", "id": "3", "name": "x" })).is_err());
        let request: ClientMessage = serde_json::from_value(json!({ "type": "requestAgentNames" })).expect("可解析");
        assert_eq!(request, ClientMessage::RequestAgentNames);
        let import: ClientMessage = serde_json::from_value(json!({ "type": "importAgentNames" })).expect("可解析");
        assert_eq!(import, ClientMessage::ImportAgentNames { sessions: Value::Null });
    }

    #[test]
    fn client_message_type_reads_only_string_types() {
        assert_eq!(client_message_type(&json!({ "type": "closeAgent" })), Some("closeAgent"));
        assert_eq!(client_message_type(&json!({ "type": 3 })), None);
        assert_eq!(client_message_type(&json!([1])), None);
    }
}
