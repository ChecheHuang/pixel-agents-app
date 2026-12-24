//! 收到的訊息 → 要做的事（[`Command`]）。純計算：不碰 World、不碰檔案，只看訊息本身與連線的權限。
//!
//! 照 `clientMessageHandler.ts` 的 `handleClientMessage` 開頭與各 `case` 的欄位檢查：
//! - 唯讀連線除了 `webviewReady` 以外一律在這裡擋下（`refuseReadOnly`），依 `type` 決定要不要回「真正的狀態」
//!   （[`Refusal`]）。即使欄位壞掉也照 type 回答，所以先用 [`client_message_type`] 取 type，不先整則解析。
//!   新加的訊息類型預設就是要權限的（走到這裡的 `_` 分支）。
//! - TS 自己檢查型別的欄位（`typeof msg.enabled === 'boolean'`、`Number.isInteger(palette)`……）照搬；
//!   TS 直接轉型使用的欄位由 `ClientMessage` 的型別擋掉（見 `core::messages` 的說明）。

use indexmap::IndexMap;
use serde_json::{Map, Value};

use crate::core::adapter::AdapterSetting;
use crate::core::constants::{CONVERSATIONS_LIMIT_MAX, CONVERSATION_QUERY_MAX_CHARS, MAX_CHARACTER_REPEAT};
use crate::core::messages::{client_message_type, AgentId, ClientMessage};
use crate::core::schemas::PersistedSeat;
use crate::core::store::{Access, Agents};
use crate::persistence::projects::RootEdit;

/// JS 的 `Number.isInteger` 能精確表示的最大整數（2^53 - 1）。超過的浮點數已經失去精度，不當成整數。
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// 一則訊息要做的事。
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Command {
    /// 送完整的初始狀態。
    WebviewReady,
    /// 唯讀連線送了會改東西的訊息。
    Refuse { message_type: String, reply: Refusal },
    /// 不認得、壞掉、或標準模式不處理的訊息（focusAgent、exportLayout、importLayout、exportFile、openSessionsFolder）。
    Ignore,
    /// 只需要 World 與這條連線就能做完的事（見 [`WorldStep`]）。
    OnWorld(WorldStep),
    Launch { directory_path: Option<String>, palette: Value },
    Resume(Map<String, Value>),
    Close(AgentId),
    SleepIdle { viewing: Vec<AgentId>, idle_ms: u64 },
    Wake(AgentId),
    SetHooksEnabled { provider_id: String, enabled: bool },
    HooksConsent { provider_id: String, choice: Value },
    SetUsageBridge { provider_id: String, enabled: bool },
    AddAssetDirectory(String),
    RemoveAssetDirectory(String),
    DirectorySuggestions,
    Conversations { limits: Value },
    Search { message: Map<String, Value>, echo: SearchEcho },
    ChangeProjectRoots(RootEdit),
    RescanProjects,
}

/// 在 World 執行緒上一次做完、需要的外部資料只有主機資料夾的工作。
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum WorldStep {
    /// 同步回覆：工坊的 MCP 把它的回覆當成「前面的訊息都處理完了」的標記。
    Diagnostics,
    Setting(SettingChange),
    SaveLayout(Value),
    SaveProfiles { profiles: Value, items: Value, save_id: Value },
    SaveSeats(IndexMap<String, PersistedSeat>),
    SaveCardOrder(Value),
    SaveAreaMappings(Value),
    SaveDirectory(Map<String, Value>),
    RemoveDirectory(Map<String, Value>),
    /// 工坊專用（Node 版沒有）：agent 名字，見 `persistence::display_names`。
    AgentNames,
    RenameAgent { id: AgentId, name: String, is_chosen: Option<bool> },
    ImportAgentNames(Value),
}

/// 改一個 adapter 設定，以及改完之後還要做的事。
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SettingChange {
    pub key: AdapterSetting,
    pub value: Value,
    pub follow_up: SettingFollowUp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SettingFollowUp {
    None,
    /// 掃描器讀的開關跟著改（TS 的 `runtime.watchAllSessions.current`）；沒有 adapter 也要改。
    WatchAllSessions(bool),
    /// 每個辦公室都要知道（每次開 agent 都讀它）：讀回存好的值再廣播。
    BroadcastBypass,
    /// 資料夾清單變了：每個辦公室重送 `directoriesLoaded`。
    BroadcastDirectories,
}

/// 唯讀連線被拒時回什麼（`refuseReadOnly`）。前端會先樂觀地改畫面的，要回真正的狀態讓它彈回去。
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Refusal {
    Silent,
    SettingsSnapshot,
    /// 回真正的安裝狀態（不認得的 provider 不回）。
    HooksStatus { provider_id: Value },
    AssetDirectories,
    CardOrder,
    AreaMappings,
    /// 跟任何被拒絕的儲存一樣回答，編輯器才會丟掉這次修改。
    ProfilesAnswer { save_id: Value },
}

/// `searchConversations` 回覆要原樣帶回的欄位（`conversationQueryFrom` 的檢查與修剪）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SearchEcho {
    pub query: String,
    pub directory_path: Option<String>,
    pub limit: usize,
}

pub(crate) fn route(raw: Value, access: Access) -> Command {
    let Some(message_type) = client_message_type(&raw).map(str::to_owned) else { return Command::Ignore };
    if access == Access::ReadOnly && message_type != "webviewReady" {
        let reply = refusal_for(&message_type, &raw);
        return Command::Refuse { message_type, reply };
    }
    match serde_json::from_value::<ClientMessage>(raw) {
        Ok(message) => command_for(message),
        Err(error) => {
            // TS 會照樣處理型別不對的欄位；官方前端不會送這種訊息，忽略並留一行紀錄。
            eprintln!("[Pixel Agents] 忽略格式不對的 {message_type} 訊息：{error}");
            Command::Ignore
        }
    }
}

fn refusal_for(message_type: &str, raw: &Value) -> Refusal {
    let field = |name: &str| raw.get(name).cloned().unwrap_or(Value::Null);
    match message_type {
        "setHooksEnabled" => Refusal::HooksStatus { provider_id: field("providerId") },
        "setSoundEnabled" | "setAlwaysShowLabels" | "setGhostHeadlessAgents" | "setWatchAllSessions" | "setShowAreas"
        | "setBypassPermissions" | "setShowHostDirectories" => Refusal::SettingsSnapshot,
        "addExternalAssetDirectory" | "removeExternalAssetDirectory" => Refusal::AssetDirectories,
        "saveCardOrder" => Refusal::CardOrder,
        "saveAreaMappings" => Refusal::AreaMappings,
        "saveCharacterProfiles" => Refusal::ProfilesAnswer { save_id: field("saveId") },
        _ => Refusal::Silent,
    }
}

fn command_for(message: ClientMessage) -> Command {
    use ClientMessage as M;
    match message {
        M::WebviewReady => Command::WebviewReady,
        M::LaunchAgent { directory_path, palette } => Command::Launch { directory_path, palette },
        M::ResumeConversation(message) => Command::Resume(message),
        M::CloseAgent { id } => Command::Close(id),
        M::WakeAgent { id } => Command::Wake(id),
        M::AddProjectRoot { path } => Command::ChangeProjectRoots(RootEdit::Add(path)),
        M::RemoveProjectRoot { path } => Command::ChangeProjectRoots(RootEdit::Remove(path)),
        M::RescanProjects => Command::RescanProjects,
        M::SleepIdleAgents { viewing, idle_ms } => Command::SleepIdle { viewing, idle_ms },
        M::RequestDiagnostics => Command::OnWorld(WorldStep::Diagnostics),
        // TS：`if (msg.layout)`。
        M::SaveLayout { layout } if is_truthy(&layout) => Command::OnWorld(WorldStep::SaveLayout(layout)),
        M::SaveLayout { .. } => Command::Ignore,
        M::SaveCharacterProfiles { profiles, save_id, items } => {
            Command::OnWorld(WorldStep::SaveProfiles { profiles, items, save_id })
        }
        M::SaveAgentSeats { seats } => match seats.as_object() {
            Some(seats) => Command::OnWorld(WorldStep::SaveSeats(parse_seats(seats))),
            None => Command::Ignore,
        },
        M::SetSoundEnabled { enabled } => setting(AdapterSetting::SoundEnabled, enabled, SettingFollowUp::None),
        M::SetLastSeenVersion { version } => setting(AdapterSetting::LastSeenVersion, version, SettingFollowUp::None),
        M::SetAlwaysShowLabels { enabled } => setting(AdapterSetting::AlwaysShowLabels, enabled, SettingFollowUp::None),
        M::SetGhostHeadlessAgents { enabled } => {
            setting(AdapterSetting::GhostHeadlessAgents, enabled, SettingFollowUp::None)
        }
        M::SetWatchAllSessions { enabled } => {
            let on = enabled.as_bool().unwrap_or(false);
            setting(AdapterSetting::WatchAllSessions, enabled, SettingFollowUp::WatchAllSessions(on))
        }
        M::SetHooksInfoShown => setting(AdapterSetting::HooksInfoShown, Value::Bool(true), SettingFollowUp::None),
        M::SetShowAreas { enabled } => setting(AdapterSetting::ShowAreas, enabled, SettingFollowUp::None),
        M::SetBypassPermissions { enabled } if enabled.is_boolean() => {
            setting(AdapterSetting::BypassPermissions, enabled, SettingFollowUp::BroadcastBypass)
        }
        M::SetShowHostDirectories { enabled } if enabled.is_boolean() => {
            setting(AdapterSetting::ShowHostDirectories, enabled, SettingFollowUp::BroadcastDirectories)
        }
        M::SetBypassPermissions { .. } | M::SetShowHostDirectories { .. } => Command::Ignore,
        // 提供者 id 是前端照抄回來的，不認得的在執行時（provider_by_id）丟掉；這裡只擋不是字串的。
        M::SetHooksEnabled { provider_id, enabled } => match (provider_id.as_str(), enabled.as_bool()) {
            (Some(id), Some(enabled)) => Command::SetHooksEnabled { provider_id: id.to_owned(), enabled },
            _ => Command::Ignore,
        },
        M::HooksConsentResponse { provider_id, choice } => match provider_id.as_str() {
            Some(id) => Command::HooksConsent { provider_id: id.to_owned(), choice },
            None => Command::Ignore,
        },
        M::SetUsageBridgeEnabled { provider_id, enabled } => match (provider_id.as_str(), enabled.as_bool()) {
            (Some(id), Some(enabled)) => Command::SetUsageBridge { provider_id: id.to_owned(), enabled },
            _ => Command::Ignore,
        },
        M::AddExternalAssetDirectory { path: Some(path) } if !path.is_empty() => Command::AddAssetDirectory(path),
        M::RemoveExternalAssetDirectory { path: Some(path) } if !path.is_empty() => Command::RemoveAssetDirectory(path),
        M::AddExternalAssetDirectory { .. } | M::RemoveExternalAssetDirectory { .. } => Command::Ignore,
        M::SaveCardOrder { order } => Command::OnWorld(WorldStep::SaveCardOrder(order)),
        // TS：`!rawMappings || typeof rawMappings !== 'object'` 就不做（陣列在 JS 也是 object）。
        M::SaveAreaMappings { mappings } if mappings.is_object() || mappings.is_array() => {
            Command::OnWorld(WorldStep::SaveAreaMappings(mappings))
        }
        M::SaveAreaMappings { .. } => Command::Ignore,
        M::SaveDirectory(message) => Command::OnWorld(WorldStep::SaveDirectory(message)),
        M::RemoveDirectory(message) => Command::OnWorld(WorldStep::RemoveDirectory(message)),
        M::RequestAgentNames => Command::OnWorld(WorldStep::AgentNames),
        M::RenameAgent { id, name, chosen } => Command::OnWorld(WorldStep::RenameAgent { id, name, is_chosen: chosen }),
        M::ImportAgentNames { sessions } if sessions.is_object() => Command::OnWorld(WorldStep::ImportAgentNames(sessions)),
        M::ImportAgentNames { .. } => Command::Ignore,
        M::RequestDirectorySuggestions => Command::DirectorySuggestions,
        M::RequestConversations { limits } => Command::Conversations { limits },
        M::SearchConversations(message) => match search_echo(&message) {
            Some(echo) => Command::Search { message, echo },
            None => Command::Ignore,
        },
        // 標準模式下 focusAgent 由前端自己處理（聚焦抽屜分頁）；其餘四個只有 VS Code 版會處理。照 Node 安靜地忽略。
        M::FocusAgent { .. } | M::ExportLayout | M::ImportLayout | M::ExportFile { .. } | M::OpenSessionsFolder => {
            Command::Ignore
        }
        M::Unknown => Command::Ignore,
    }
}

fn setting(key: AdapterSetting, value: Value, follow_up: SettingFollowUp) -> Command {
    Command::OnWorld(WorldStep::Setting(SettingChange { key, value, follow_up }))
}

/// JS 的真值判斷（`if (x)`）：null、false、0、NaN、空字串是假。
fn is_truthy(value: &Value) -> bool {
    match value {
        Value::Null => false,
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Array(_) | Value::Object(_) => true,
    }
}

/// JSON 數字是整數就回它（`Number.isInteger`：`3.0` 也算）。
pub(crate) fn json_integer(value: &Value) -> Option<i64> {
    value.as_i64().or_else(|| {
        value.as_f64().filter(|f| f.fract() == 0.0 && f.abs() <= MAX_SAFE_INTEGER).map(|f| f as i64)
    })
}

/// `saveAgentSeats` 的 seats：每個 key 是 agent id 的字串。值的型別不對的欄位當作沒給（TS 的
/// `meta.palette !== undefined && Number.isInteger(...)` 擋的就是這些）。範圍在套用外觀時才檢查（要知道角色數）。
fn parse_seats(seats: &Map<String, Value>) -> IndexMap<String, PersistedSeat> {
    seats
        .iter()
        .map(|(id, meta)| {
            let number = |name: &str| meta.get(name).and_then(json_integer).and_then(|n| u32::try_from(n).ok());
            let seat = PersistedSeat {
                palette: number("palette"),
                repeat: number("repeat"),
                seat_id: meta.get("seatId").and_then(Value::as_str).map(str::to_owned),
            };
            (id.clone(), seat)
        })
        .collect()
}

/// 一個還沒有外觀的 agent 要補上的外觀。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LookFill {
    pub id: AgentId,
    pub palette: Option<u32>,
    pub repeat: Option<u32>,
}

#[derive(Clone, Copy)]
pub(crate) struct SeatLooks<'a> {
    pub agents: &'a Agents,
    pub seats: &'a IndexMap<String, PersistedSeat>,
    pub palette_count: u32,
}

/// server 擁有每個 agent 的外觀（建立時就挑好）；座位存檔只補「還沒有外觀」的 agent，重連的瀏覽器存回的舊外觀
/// 不能蓋掉 server 的。palette 與 repeat 各自檢查範圍（TS 也是分開判斷，一個無效不影響另一個）。
pub(crate) fn seat_look_fills(input: SeatLooks<'_>) -> Vec<LookFill> {
    input
        .seats
        .iter()
        .filter_map(|(id, seat)| {
            let id = agent_id_from_key(id)?;
            let agent = input.agents.get(id)?;
            if agent.palette.is_some() {
                return None;
            }
            Some(LookFill {
                id,
                palette: seat.palette.filter(|palette| *palette < input.palette_count),
                repeat: seat.repeat.filter(|repeat| *repeat <= MAX_CHARACTER_REPEAT),
            })
        })
        .collect()
}

/// TS 的 `Number(idStr)`：前後空白可以、`"07"` 是 7；其他寫法（`"1e1"` 之類）前端不會送，當作不是 id。
fn agent_id_from_key(key: &str) -> Option<AgentId> {
    key.trim().parse().ok()
}

/// `conversationQueryFrom`：query 必須是字串、limit 必須是整數、directoryPath 有給就必須是字串。
pub(crate) fn search_echo(message: &Map<String, Value>) -> Option<SearchEcho> {
    let query = message.get("query")?.as_str()?;
    let limit = json_integer(message.get("limit")?)?;
    let directory_path = match message.get("directoryPath") {
        None => None,
        Some(Value::String(path)) => Some(path.clone()),
        Some(_) => return None,
    };
    Some(SearchEcho { query: truncate_utf16(query, CONVERSATION_QUERY_MAX_CHARS), directory_path, limit: clamp_limit(limit) })
}

/// `clampLimit`：1～CONVERSATIONS_LIMIT_MAX。
fn clamp_limit(count: i64) -> usize {
    let max = i64::try_from(CONVERSATIONS_LIMIT_MAX).unwrap_or(i64::MAX);
    usize::try_from(count.clamp(1, max)).unwrap_or(1)
}

/// JS 的 `slice(0, n)` 以 UTF-16 單位計算；切在代理對中間時 JS 會留下半個字元，這裡改成整個字元不要（只差在罕見的 emoji 邊界）。
fn truncate_utf16(text: &str, max_units: usize) -> String {
    text.chars()
        .scan(0usize, |units, c| {
            *units += c.len_utf16();
            (*units <= max_units).then_some(c)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::agent::test_support::agent;
    use crate::core::agent::AgentState;
    use crate::core::store::AgentStateStore;
    use serde_json::json;

    const WS_AUTH_GOLDEN: &str = include_str!("../../../../scripts/server-conformance/golden/ws-auth.json");
    const WS_MESSAGES_GOLDEN: &str = include_str!("../../../../scripts/server-conformance/golden/ws-messages.json");

    fn golden(text: &str) -> Value {
        serde_json::from_str::<Value>(text).expect("golden 是合法 JSON")["result"].clone()
    }

    /// golden 裡唯讀連線收到的回覆 → 對應的 Refusal 種類。
    fn refusal_kind_of(reply: &[Value]) -> &'static str {
        match reply.first().and_then(|m| m["type"].as_str()) {
            None => "silent",
            Some("settingsLoaded") => "settings",
            Some("hooksStatus") => "hooks",
            Some("externalAssetDirectoriesUpdated") => "assets",
            Some("cardOrderLoaded") => "cardOrder",
            Some("areaMappingsLoaded") => "areas",
            Some("characterProfilesLoaded") => "profiles",
            Some(other) => panic!("golden 有沒想到的回覆 {other}"),
        }
    }

    fn kind_of(refusal: &Refusal) -> &'static str {
        match refusal {
            Refusal::Silent => "silent",
            Refusal::SettingsSnapshot => "settings",
            Refusal::HooksStatus { .. } => "hooks",
            Refusal::AssetDirectories => "assets",
            Refusal::CardOrder => "cardOrder",
            Refusal::AreaMappings => "areas",
            Refusal::ProfilesAnswer { .. } => "profiles",
        }
    }

    #[test]
    fn read_only_refusals_match_the_node_golden_for_all_26_types() {
        let result = golden(WS_AUTH_GOLDEN);
        let refusals = result["readOnlyRefusals"].as_array().expect("有 readOnlyRefusals");
        assert_eq!(refusals.len(), 26);
        for case in refusals {
            let sent = case["send"].clone();
            let expected = refusal_kind_of(case["reply"].as_array().expect("reply 是陣列"));
            let Command::Refuse { message_type, reply } = route(sent.clone(), Access::ReadOnly) else {
                panic!("唯讀連線的 {sent} 沒被拒絕");
            };
            assert_eq!(message_type, sent["type"].as_str().expect("有 type"));
            assert_eq!(kind_of(&reply), expected, "{sent}");
            // 另一個分頁什麼都沒看到：被拒絕的訊息不會有任何廣播。
            assert_eq!(case["observerSaw"], json!([]));
        }
    }

    #[test]
    fn refused_profile_saves_echo_the_save_id_and_hooks_refusals_carry_the_provider() {
        let profiles = route(json!({ "type": "saveCharacterProfiles", "profiles": "x", "saveId": "ro-1" }), Access::ReadOnly);
        assert!(matches!(profiles, Command::Refuse { reply: Refusal::ProfilesAnswer { save_id }, .. } if save_id == json!("ro-1")));
        let hooks = route(json!({ "type": "setHooksEnabled", "providerId": "claude", "enabled": true }), Access::ReadOnly);
        assert!(matches!(hooks, Command::Refuse { reply: Refusal::HooksStatus { provider_id }, .. } if provider_id == json!("claude")));
    }

    #[test]
    fn a_read_only_connection_may_still_load_the_office() {
        assert_eq!(route(json!({ "type": "webviewReady" }), Access::ReadOnly), Command::WebviewReady);
    }

    #[test]
    fn new_message_types_are_privileged_by_default() {
        let command = route(json!({ "type": "somethingAddedLater" }), Access::ReadOnly);
        assert!(matches!(command, Command::Refuse { reply: Refusal::Silent, .. }));
    }

    #[test]
    fn malformed_and_vscode_only_messages_are_ignored_like_the_golden() {
        // ws-auth 的「壞掉的訊息」：送完再送 requestDiagnostics，之前沒有任何回覆、連線沒斷。
        let malformed = &golden(WS_AUTH_GOLDEN)["malformedAndNoOpMessages"];
        assert_eq!(malformed["repliesBeforeDiagnostics"], json!([]));
        assert_eq!(malformed["stillOpen"], json!(true));
        for message in [
            json!({ "noType": true }),
            json!({ "type": 3 }),
            json!("not an object"),
            json!({ "type": "definitelyNotAMessageType" }),
            json!({ "type": "focusAgent", "id": 999 }),
            json!({ "type": "exportLayout" }),
            json!({ "type": "importLayout" }),
            json!({ "type": "openSessionsFolder" }),
            json!({ "type": "exportFile", "filename": "x.json", "dataBase64": "e30=" }),
            json!({ "type": "closeAgent", "id": "not a number" }),
        ] {
            assert_eq!(route(message.clone(), Access::Privileged), Command::Ignore, "{message}");
        }
    }

    /// ws-messages 的每一步：有權限的分頁送出後，訊息被轉成什麼。跟 golden 的「誰收到什麼」對照：
    /// 廣播（兩個分頁都收到）的是 bypass／資料夾／卡片順序／角色；只有送出者的是建議、對話、搜尋、診斷、素材資料夾；
    /// 都沒有的是純設定。
    #[test]
    fn ws_messages_steps_route_to_the_expected_commands() {
        let result = golden(WS_MESSAGES_GOLDEN);
        let steps = result["steps"].as_array().expect("有 steps");
        let routed: Vec<(String, Command)> = steps
            .iter()
            .filter(|step| step["send"].is_object())
            .map(|step| (step["label"].as_str().unwrap_or_default().to_owned(), route(step["send"].clone(), Access::Privileged)))
            .collect();
        let find = |label: &str| {
            routed.iter().find(|(l, _)| l == label).map(|(_, c)| c.clone()).unwrap_or_else(|| panic!("golden 沒有 {label}"))
        };
        let setting_follow_up = |label: &str| match find(label) {
            Command::OnWorld(WorldStep::Setting(change)) => Some(change.follow_up),
            _ => None,
        };
        assert_eq!(setting_follow_up("setSoundEnabled false"), Some(SettingFollowUp::None));
        assert_eq!(setting_follow_up("setHooksInfoShown"), Some(SettingFollowUp::None));
        assert_eq!(setting_follow_up("setWatchAllSessions true"), Some(SettingFollowUp::WatchAllSessions(true)));
        assert_eq!(setting_follow_up("setWatchAllSessions false"), Some(SettingFollowUp::WatchAllSessions(false)));
        assert_eq!(setting_follow_up("setBypassPermissions true"), Some(SettingFollowUp::BroadcastBypass));
        assert_eq!(find("setBypassPermissions 不是布林（忽略）"), Command::Ignore);
        assert_eq!(setting_follow_up("setShowHostDirectories true"), Some(SettingFollowUp::BroadcastDirectories));
        assert!(matches!(find("saveDirectory 新增"), Command::OnWorld(WorldStep::SaveDirectory(_))));
        assert!(matches!(find("removeDirectory 第二個"), Command::OnWorld(WorldStep::RemoveDirectory(_))));
        assert_eq!(find("requestDirectorySuggestions"), Command::DirectorySuggestions);
        assert!(matches!(find("saveCardOrder（沒有 agent，會被清空）"), Command::OnWorld(WorldStep::SaveCardOrder(_))));
        assert!(matches!(find("saveLayout"), Command::OnWorld(WorldStep::SaveLayout(_))));
        assert!(matches!(
            find("saveCharacterProfiles 內容不合格式（拒絕）"),
            Command::OnWorld(WorldStep::SaveProfiles { save_id, .. }) if save_id == json!("save-2")
        ));
        assert!(matches!(find("addExternalAssetDirectory（空資料夾）"), Command::AddAssetDirectory(_)));
        assert!(matches!(find("removeExternalAssetDirectory"), Command::RemoveAssetDirectory(_)));
        assert!(matches!(find("requestConversations（MCP 的寫法：不帶 limits）"), Command::Conversations { limits } if limits.is_null()));
        assert_eq!(find("requestDiagnostics（沒有 agent）"), Command::OnWorld(WorldStep::Diagnostics));
        // 座位存檔裡 golden 把外觀遮成 "<palette>"（字串），那就跟 TS 一樣當作沒給。
        let Command::OnWorld(WorldStep::SaveSeats(seats)) = find("saveAgentSeats（不存在的 agent）") else {
            panic!("座位存檔沒有被轉成 SaveSeats");
        };
        assert_eq!(seats.get("7").and_then(|s| s.seat_id.as_deref()), Some("seat-a"));
    }

    #[test]
    fn search_echo_matches_the_golden_replies() {
        let result = golden(WS_MESSAGES_GOLDEN);
        let searches = result["steps"]
            .as_array()
            .expect("有 steps")
            .iter()
            .filter(|step| step["send"]["type"] == "searchConversations")
            .collect::<Vec<_>>();
        assert_eq!(searches.len(), 2);
        for step in searches {
            let Command::Search { echo, .. } = route(step["send"].clone(), Access::Privileged) else {
                panic!("搜尋沒有被接受：{}", step["send"]);
            };
            let reply = &step["sender"][0];
            assert_eq!(json!(echo.query), reply["query"]);
            assert_eq!(json!(echo.limit), reply["limit"]);
            assert_eq!(echo.directory_path.map(Value::from).unwrap_or(Value::Null), reply.get("directoryPath").cloned().unwrap_or(Value::Null));
        }
    }

    #[test]
    fn search_echo_validates_and_clamps_like_conversation_query_from() {
        let map = |v: Value| v.as_object().cloned().expect("物件");
        assert_eq!(search_echo(&map(json!({ "query": "a", "limit": 0 }))).map(|e| e.limit), Some(1));
        assert_eq!(search_echo(&map(json!({ "query": "a", "limit": 5.0 }))).map(|e| e.limit), Some(5));
        assert_eq!(search_echo(&map(json!({ "query": "a", "limit": 99_999 }))).map(|e| e.limit), Some(CONVERSATIONS_LIMIT_MAX));
        assert_eq!(search_echo(&map(json!({ "query": "a", "limit": 1.5 }))), None);
        assert_eq!(search_echo(&map(json!({ "query": 3, "limit": 1 }))), None);
        assert_eq!(search_echo(&map(json!({ "query": "a", "limit": 1, "directoryPath": 3 }))), None);
        let long = "字".repeat(CONVERSATION_QUERY_MAX_CHARS + 10);
        let echo = search_echo(&map(json!({ "query": long, "limit": 1, "directoryPath": "/p" }))).expect("合法");
        assert_eq!(echo.query.chars().count(), CONVERSATION_QUERY_MAX_CHARS);
        assert_eq!(echo.directory_path.as_deref(), Some("/p"));
        assert_eq!(truncate_utf16("a😀b", 2), "a");
    }

    #[test]
    fn typed_fields_are_checked_like_the_ts_typeof_guards() {
        let privileged = |v: Value| route(v, Access::Privileged);
        assert_eq!(privileged(json!({ "type": "setHooksEnabled", "providerId": "claude" })), Command::Ignore);
        assert_eq!(privileged(json!({ "type": "setUsageBridgeEnabled", "providerId": "claude", "enabled": "yes" })), Command::Ignore);
        assert_eq!(privileged(json!({ "type": "addExternalAssetDirectory", "path": "" })), Command::Ignore);
        assert_eq!(privileged(json!({ "type": "saveAreaMappings", "mappings": "x" })), Command::Ignore);
        assert_eq!(privileged(json!({ "type": "saveLayout", "layout": null })), Command::Ignore);
        assert_eq!(privileged(json!({ "type": "saveAgentSeats", "seats": 3 })), Command::Ignore);
        assert_eq!(
            privileged(json!({ "type": "setHooksEnabled", "providerId": "claude", "enabled": false })),
            Command::SetHooksEnabled { provider_id: "claude".into(), enabled: false }
        );
        assert_eq!(
            privileged(json!({ "type": "launchAgent", "directoryPath": "/x", "palette": 2 })),
            Command::Launch { directory_path: Some("/x".into()), palette: json!(2) }
        );
        assert_eq!(privileged(json!({ "type": "closeAgent", "id": 4 })), Command::Close(4));
        assert!(matches!(
            privileged(json!({ "type": "setHooksInfoShown" })),
            Command::OnWorld(WorldStep::Setting(SettingChange { value: Value::Bool(true), .. }))
        ));
    }

    fn agents_with(list: Vec<AgentState>) -> AgentStateStore {
        let mut store = AgentStateStore::new();
        list.into_iter().for_each(|a| store.insert(a));
        store
    }

    fn seats(raw: Value) -> IndexMap<String, PersistedSeat> {
        parse_seats(raw.as_object().expect("物件"))
    }

    #[test]
    fn seat_saves_fill_only_missing_looks_within_range() {
        let store = agents_with(vec![agent(1), AgentState { palette: Some(4), repeat: Some(1), ..agent(2) }]);
        let raw = seats(json!({
            "1": { "palette": 5, "repeat": 2, "seatId": "s1" },
            "2": { "palette": 0, "repeat": 0 },
            "9": { "palette": 1 }
        }));
        let fills = seat_look_fills(SeatLooks { agents: store.agents(), seats: &raw, palette_count: 6 });
        // agent 2 已經有外觀（server 給的）、agent 9 不存在：都不動。
        assert_eq!(fills, vec![LookFill { id: 1, palette: Some(5), repeat: Some(2) }]);
    }

    #[test]
    fn seat_saves_drop_out_of_range_and_non_integer_values_independently() {
        let store = agents_with(vec![agent(1), agent(2), agent(3), agent(4)]);
        let raw = seats(json!({
            "1": { "palette": 6, "repeat": 1 },
            "2": { "palette": 2, "repeat": -1 },
            "3": { "palette": 1.5, "repeat": MAX_CHARACTER_REPEAT },
            "4": { "palette": 0, "repeat": MAX_CHARACTER_REPEAT + 1 }
        }));
        let fills = seat_look_fills(SeatLooks { agents: store.agents(), seats: &raw, palette_count: 6 });
        assert_eq!(
            fills,
            vec![
                LookFill { id: 1, palette: None, repeat: Some(1) },
                LookFill { id: 2, palette: Some(2), repeat: None },
                LookFill { id: 3, palette: None, repeat: Some(MAX_CHARACTER_REPEAT) },
                LookFill { id: 4, palette: Some(0), repeat: None },
            ]
        );
    }

    #[test]
    fn the_palette_ceiling_includes_external_characters() {
        // 6 個角色＋2 張外部 char_N.png＝8 種外觀：palette 7 合法。
        let store = agents_with(vec![agent(1)]);
        let raw = seats(json!({ "1": { "palette": 7 } }));
        let fills = seat_look_fills(SeatLooks { agents: store.agents(), seats: &raw, palette_count: 8 });
        assert_eq!(fills[0].palette, Some(7));
    }

    #[test]
    fn json_integers_follow_number_is_integer() {
        assert_eq!(json_integer(&json!(3)), Some(3));
        assert_eq!(json_integer(&json!(3.0)), Some(3));
        assert_eq!(json_integer(&json!(-2)), Some(-2));
        assert_eq!(json_integer(&json!(2.5)), None);
        assert_eq!(json_integer(&json!("3")), None);
        assert!(is_truthy(&json!({})) && !is_truthy(&json!(0)) && !is_truthy(&json!("")));
    }
}
