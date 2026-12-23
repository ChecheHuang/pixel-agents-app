//! 區塊 (b) 對話紀錄：監看 Claude 的 JSONL 對話紀錄、解析成工具／狀態訊息、管理 agent 的生命週期
//! （認領外部 session、隊友、背景 agent、/clear、結束、重開後還原）。
//!
//! 取代的 TS 檔（`pixel-agents/server/src/`）：
//! - `agentRuntime.ts` → [`runtime`]（生命週期的總指揮；TS 用 setXxxCallback 把彼此接起來，這裡改成直接呼叫函式）
//! - `agentPersistence.ts` 的 `restoredAgentInit` → [`runtime`]（存檔那一半在 `core::agent`）
//! - `fileWatcher.ts` → [`watcher`]（1600 行，最大的一塊）
//! - `transcriptParser.ts` → [`parser`]
//! - `subagentWatch.ts` → [`subagents`]
//! - `backgroundSpawns.ts` → [`spawns`]（資料型別 `BackgroundSpawn` 在 `core::agent`）
//! - `dismissalTracker.ts` → [`dismissal`]
//! - `endedSessions.ts` → [`ended`]（已完整搬完）
//! - `contextUsage.ts` → [`context_usage`]
//!
//! 新增（TS 沒有，給工坊在同一個程序裡直接呼叫）：[`query`]（agent 的 session id／對話紀錄／cwd／是否外部、
//! 最後一則 assistant 回覆）與 [`status`]（工坊用的「在等你」摘要狀態，純函式，還沒接到任何地方）。
//!
//! 不搬：fileWatcher 的 `setTerminalAdapter`／VS Code 終端機認領（`core/src/terminalAdapter.ts`）與它的
//! `scanForNewJsonlFiles`、每個 agent 輪詢裡的 /clear 偵測（兩者都要 `terminalRef`，只有 VS Code 有，standalone
//! 永遠不會觸發）、`RuntimeLifecycleCallbacks`（只有 VS Code 的 adapter 註冊）。
//!
//! ## 其他區塊會呼叫的介面（本檔與 [`context_usage`]、[`parser`] 的 pub fn）
//!
//! - hooks 區塊（c）：hook 事件導致的生命週期反應 `on_*`、[`parser::notify_background_agent_completed`]、
//!   讀 [`TranscriptState::settings`] 的 `watch_all_sessions`。
//! - terminal 區塊（a）：[`remember_transcript`]、[`watch_transcript_when_present`]、[`close_agent`]、
//!   [`set_active_agent`]、[`context_usage::clear_context_usage`]。
//! - client 區塊（d）：[`close_agent`]、改 [`TranscriptState::settings`]、[`restore_external_agents`]。
//! - http 區塊（g，啟動與關閉）：[`start_project_scan`]、[`start_external_scanning`]、[`start_stale_check`]、
//!   [`restore_external_agents`]、[`dispose`]、[`context_usage::apply_reported_context`]。
//!
//! ## 事件與輪詢：哪些留著、為什麼
//!
//! - **已知 agent 的對話紀錄改用 notify**：TS 每個 agent 每 500ms 輪詢一次（Node 的 fs.watch 在 Windows／macOS
//!   會漏事件）。這裡用 notify 8 監看對話紀錄「所在的資料夾」（同一個資料夾只開一次），事件在 notify 的執行緒上
//!   合併成一批，再 `exec` 回 World 讀新的行（[`watcher`]）。讀檔一律從 `file_offset` 讀到檔尾，不依賴事件次數。
//!   notify 建不起來或資料夾還不存在時，那個 agent 才退回 TS 的 500ms 輪詢。
//! - **等對話紀錄出現**（[`watch_transcript_when_present`]，TS 每秒輪詢）：資料夾已存在就等 notify 的建立事件；
//!   資料夾還不存在（Claude 第一次寫入才建）就照 TS 每秒檢查一次，直到檔案出現（通常幾秒）。
//! - **保留的週期掃描**（都是「發現新東西」，沒有事件可等）：
//!   - 專案掃描 1s（`PROJECT_SCAN_INTERVAL_MS`）：隊友／背景 agent 的 sidecar、團隊設定的成員異動。只看有 live
//!     spawn 或有 teamName 的 lead，沒有就幾乎不做事。
//!   - 外部 session 3s（`EXTERNAL_SCAN_INTERVAL_MS`）：已追蹤專案資料夾裡新的對話紀錄，只認領 2 分鐘內改過的。
//!   - ended 5s（`EXTERNAL_ENDED_CHECK_INTERVAL_MS`）：外部 agent 的 CLI 程序是否還在（被殺掉的不會送 SessionEnd）。
//!     沒有外部 agent 時只看一下清單就返回。
//!   - stale 30s（`EXTERNAL_STALE_CHECK_INTERVAL_MS`，hooks 關閉時才做事）、暫停的背景 agent 30s
//!     （`PAUSED_SPAWN_CHECK_INTERVAL_MS`）。
//!
//! ## 實作注意
//!
//! - 讀檔是同步的、在 World 執行緒上（跟 Node 一樣），每次最多讀 64KB，還有剩就把下一段排回 World 的佇列
//!   （讓其他工作有機會插隊，跟 TS 下一次輪詢再讀的效果一樣）。
//! - 行緩衝是位元組（`AgentState::line_buffer`），湊滿一行才解碼（修掉 Node 把多位元組字元切壞的問題）。
//! - 檔案變短（被截斷或換成新檔）就從頭讀（TS 會卡住永遠不讀，這裡刻意修掉）。
//! - 所有 `Date.now()` 改用 `world.scheduler.now_ms()`，測試才能控制時間。
//! - 路徑比對一律用 `core::path_key`（Windows 大小寫）。
//!
//! ## 要用真的 Claude session 驗證
//!
//! - 工具開始／結束、等待輸入、允許詢問（7 秒）的泡泡跟 Node 版一樣出現與消失（hooks 開與關兩種）。
//! - 在工坊外的終端機開 Claude：被認領成外部 agent；關掉那個終端機後角色在幾秒內消失（ended 檢查）。
//! - `/clear`、`--resume`、壓縮（compact）後角色延續、context 量表歸零或更新。
//! - Agent Teams（隊友）與背景 agent（`run_in_background`）：子角色出現、完成後消失、重開工坊後還原。
//! - 工坊重開：外部 agent 還原、已結束的不還原、背景 agent 的完成通知沒被重播。

pub mod context_usage;
pub mod dismissal;
pub mod ended;
mod links;
pub mod parser;
pub mod query;
pub mod runtime;
pub mod spawns;
pub mod status;
pub mod subagents;
pub mod watcher;

use std::collections::BTreeSet;
use std::path::Path;

use indexmap::IndexSet;

use crate::core::adapter::AdapterSetting;
use crate::core::messages::AgentId;
use crate::core::path_key::PathSet;
use crate::core::world::{TimerId, World};

pub use runtime::{
    close_agent, dispose, on_external_session_detected, on_session_clear, on_session_end, on_session_resume,
    on_teammate_detected, on_teammate_removed, remove_agent, remove_teammate, remove_teammates, restore_external_agents,
    start_external_scanning, start_project_scan, start_stale_check, stop, ExternalSession, RemoveTeammate, SessionClear,
    SessionEnd, TeammateDetected,
};

/// 使用者可以在設定裡切換、掃描器與 hook 處理都會讀的兩個開關（TS 的 `hooksEnabled`、`watchAllSessions` ref）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuntimeSettings {
    /// hook 開著時，對話紀錄只用來補工具內容，不跑猜測式的等待計時器。
    pub hooks_enabled: bool,
    /// 認領所有專案的外部 session，不只是已追蹤的專案。
    pub watch_all_sessions: bool,
}

impl Default for RuntimeSettings {
    /// 跟 TS 的初始值相同；啟動時再從設定檔覆寫。
    fn default() -> Self {
        Self { hooks_enabled: true, watch_all_sessions: AdapterSetting::WatchAllSessions.is_on_by_default() }
    }
}

/// 週期工作的計時器（TS 的 projectScanTimer、externalScanTimer、staleCheckTimer、endedCheckTimer、pausedSpawnTimer）。
#[derive(Debug, Default)]
pub(crate) struct ScanTimers {
    pub project: Option<TimerId>,
    pub external: Option<TimerId>,
    pub stale: Option<TimerId>,
    pub ended: Option<TimerId>,
    pub paused_spawns: Option<TimerId>,
}

/// transcript 區塊在 World 裡的狀態（TS 的 AgentRuntime 欄位＋fileWatcher.ts 的模組層級變數）。
/// `new()` 可以在測試的 World 裡直接建立（不碰檔案、不開執行緒；notify 等第一次監看才建）。
pub struct TranscriptState {
    pub settings: RuntimeSettings,
    /// 已知的對話紀錄（啟動時種下的、認領過的、launcher 預先登記的）：外部掃描不再認領它們。
    pub(crate) known_jsonl_files: PathSet,
    /// 已經接成隊友的對話紀錄（TS 的 `knownTeammateFiles`）。
    pub(crate) known_teammate_files: PathSet,
    /// 專案掃描與外部掃描看的資料夾（依加入順序）。
    pub(crate) tracked_project_dirs: IndexSet<String>,
    pub(crate) dismissal: dismissal::DismissalTracker,
    pub(crate) shadow: subagents::ShadowWatch,
    pub(crate) watches: watcher::Watches,
    pub(crate) scans: ScanTimers,
    /// 上一次 ended 檢查判定結束的 agent（連續兩次才算數，見 [`ended`]）。
    pub(crate) ended_before: BTreeSet<AgentId>,
    /// 「目前選中的 agent」：TS 的 `activeAgentId`，只有 VS Code 的 /clear 偵測讀它，這裡照樣記下。
    pub(crate) active_agent_id: Option<AgentId>,
    /// 測試用：記錄呼叫其他區塊的接縫（見 [`links`]）。
    #[cfg(test)]
    pub(crate) link_calls: Vec<links::LinkCall>,
}

impl TranscriptState {
    pub fn new() -> Self {
        Self {
            settings: RuntimeSettings::default(),
            known_jsonl_files: PathSet::new(),
            known_teammate_files: PathSet::new(),
            tracked_project_dirs: IndexSet::new(),
            dismissal: dismissal::DismissalTracker::default(),
            shadow: subagents::ShadowWatch::new(),
            watches: watcher::Watches::default(),
            scans: ScanTimers::default(),
            ended_before: BTreeSet::new(),
            active_agent_id: None,
            #[cfg(test)]
            link_calls: Vec::new(),
        }
    }
}

impl Default for TranscriptState {
    fn default() -> Self {
        Self::new()
    }
}

/// 預先登記一份對話紀錄（launcher 開 agent 時），免得專案掃描把它誤認成 /clear 產生的新檔。
pub fn remember_transcript(world: &mut World, transcript: &Path) {
    world.transcript.known_jsonl_files.insert(&transcript.to_string_lossy());
}

/// 等這個 agent 的對話紀錄出現再開始監看（TS 的 `startJsonlPoll`：每秒檢查一次，10 秒還沒有就警告一次）。
/// 資料夾已存在時等 notify 的建立事件；agent 在等待期間被關掉就放棄。
pub fn watch_transcript_when_present(world: &mut World, agent_id: AgentId) {
    watcher::watch_when_present(world, agent_id);
}

/// 「目前選中的 agent」（TS 的 `activeAgentId`；專案掃描把 /clear 產生的新檔交給它）。
pub fn set_active_agent(world: &mut World, agent_id: AgentId) {
    world.transcript.active_agent_id = Some(agent_id);
}

#[cfg(test)]
pub(crate) mod test_support {
    //! transcript 區塊的測試共用：可設定的提供者與團隊、建 World、收廣播。

    use std::collections::{BTreeSet, HashMap};
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    use serde_json::{json, Map, Value};
    use tokio::sync::mpsc;

    use crate::core::adapter::StateAdapter;
    use crate::core::path_key::to_path_key;
    use crate::core::paths::AppPaths;
    use crate::core::provider::test_support::FakeProvider;
    use crate::core::provider::*;
    use crate::core::store::test_support::{received, subscribe, MemoryAdapter};
    use crate::core::store::{Access, AgentStateStore};
    use crate::core::world::{World, WorldDeps};

    /// 測試用的團隊提供者。通知與 tool_result 用簡化的格式（見 [`launch_line`]、[`finished_notice`]）。
    #[derive(Default)]
    pub struct FakeTeam {
        pub spawn_tools: BTreeSet<String>,
        pub within_turn: BTreeSet<String>,
        /// discover_teammates 回傳的內容（不看參數）。
        pub teammates: Mutex<Vec<TeammateTranscript>>,
        /// 對話紀錄路徑（path key）→ 團隊身分。
        pub session_meta: Mutex<HashMap<String, TeamMetadata>>,
        /// 團隊 → 成員；沒有的團隊回 None（解散）。
        pub members: Mutex<HashMap<String, BTreeSet<String>>>,
        /// 這個工具的結果算「產生了隊友」（teamName、名字）。
        pub teammate_spawn_results: Mutex<HashMap<String, TeammateSpawn>>,
    }

    fn text_of(content: &Value) -> String {
        match content {
            Value::String(text) => text.clone(),
            Value::Array(blocks) => blocks.iter().filter_map(|b| b.get("text").and_then(Value::as_str)).collect(),
            _ => String::new(),
        }
    }

    const LAUNCH_PREFIX: &str = "Async agent launched successfully. agentId: ";

    impl TeamProvider for FakeTeam {
        fn provider_id(&self) -> &str {
            "fake"
        }
        fn teammate_spawn_tools(&self) -> &BTreeSet<String> {
            &self.spawn_tools
        }
        fn within_turn_subagent_tools(&self) -> &BTreeSet<String> {
            &self.within_turn
        }
        fn is_teammate_spawn_call(&self, call: &ToolCallQuery<'_>) -> bool {
            call.input.get("team_name").is_some_and(Value::is_string)
        }
        fn extract_teammate_name_from_event(&self, _event: &Map<String, Value>) -> Option<String> {
            None
        }
        fn discover_teammates(&self, _request: &DiscoverTeammatesRequest<'_>) -> Vec<TeammateTranscript> {
            self.teammates.lock().expect("測試鎖").clone()
        }
        fn extract_teammate_spawn_from_tool_result(&self, result: &ToolResultQuery<'_>) -> Option<TeammateSpawn> {
            let text = text_of(result.result_content);
            self.teammate_spawn_results.lock().expect("測試鎖").get(&text).cloned()
        }
        fn extract_background_agent_from_tool_result(&self, result: &ToolResultQuery<'_>) -> Option<BackgroundAgentLaunch> {
            let text = text_of(result.result_content);
            let task = text.strip_prefix(LAUNCH_PREFIX)?;
            Some(BackgroundAgentLaunch { task_id: (!task.is_empty()).then(|| task.to_owned()) })
        }
        fn read_spawn_notices(&self, record: &Map<String, Value>) -> Option<SpawnNotices> {
            if record.get("type").and_then(Value::as_str) != Some("notice") {
                return None;
            }
            let ids = |key: &str| -> Vec<String> {
                record.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
            };
            Some(SpawnNotices {
                notices: vec![SpawnNotice {
                    tool_ids: ids("toolIds"),
                    task_ids: ids("taskIds"),
                    interim: record.get("interim").and_then(Value::as_bool).unwrap_or(false),
                }],
                at: record.get("at").and_then(Value::as_u64),
            })
        }
        fn tool_result_ids(&self, record: &Map<String, Value>) -> Vec<String> {
            record
                .get("message")
                .and_then(|m| m.get("content"))
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_result"))
                .filter_map(|b| b.get("tool_use_id").and_then(Value::as_str).map(str::to_owned))
                .collect()
        }
        fn names_teammate(&self, call: &ToolCallQuery<'_>) -> bool {
            call.input.get("name").and_then(Value::as_str).is_some_and(|n| !n.is_empty())
                && call.input.get("run_in_background") != Some(&Value::Bool(false))
        }
        fn team_metadata_for_session(&self, jsonl_path: &Path) -> Option<TeamMetadata> {
            self.session_meta.lock().expect("測試鎖").get(&to_path_key(&jsonl_path.to_string_lossy())).cloned()
        }
        fn team_metadata_from_record(&self, record: &Map<String, Value>) -> Option<RecordTeamMetadata> {
            let team_name = record.get("teamName").and_then(Value::as_str).map(str::to_owned)?;
            Some(RecordTeamMetadata {
                team_name: Some(team_name),
                agent_name: record.get("agentName").and_then(Value::as_str).map(str::to_owned),
            })
        }
        fn team_members(&self, team_name: &str) -> Option<BTreeSet<String>> {
            self.members.lock().expect("測試鎖").get(team_name).cloned()
        }
    }

    /// 可設定的提供者：視窗大小、團隊、還在跑的 session、全域 session 根目錄。
    pub struct TestProvider {
        base: FakeProvider,
        window: Option<u64>,
        pub team: Option<FakeTeam>,
        pub live: Mutex<Option<Vec<LiveSession>>>,
        pub roots: Mutex<Vec<PathBuf>>,
    }

    impl TestProvider {
        pub fn new(window: Option<u64>) -> Self {
            Self { base: FakeProvider::default(), window, team: None, live: Mutex::new(None), roots: Mutex::new(Vec::new()) }
        }

        pub fn with_team() -> Self {
            let team = FakeTeam {
                spawn_tools: ["Agent".to_owned()].into_iter().collect(),
                within_turn: ["Task".to_owned()].into_iter().collect(),
                ..FakeTeam::default()
            };
            let mut provider = Self::new(None);
            provider.base.subagent_tools = ["Task".to_owned(), "Agent".to_owned()].into_iter().collect();
            provider.base.exempt = ["Read".to_owned(), "Task".to_owned(), "Agent".to_owned()].into_iter().collect();
            provider.team = Some(team);
            provider
        }
    }

    /// 舊名字：context 的測試只需要視窗大小。
    pub type WindowProvider = TestProvider;

    impl HookProvider for TestProvider {
        fn id(&self) -> &str {
            self.base.id()
        }
        fn display_name(&self) -> &str {
            self.base.display_name()
        }
        fn protocol_version(&self) -> u32 {
            1
        }
        fn normalize_hook_event(&self, raw: &Map<String, Value>) -> Option<NormalizedHookEvent> {
            self.base.normalize_hook_event(raw)
        }
        fn consent_disclosure(&self) -> ConsentDisclosure {
            self.base.consent_disclosure()
        }
        fn format_tool_status(&self, tool_name: &str, input: Option<&Value>) -> String {
            self.base.format_tool_status(tool_name, input)
        }
        fn permission_exempt_tools(&self) -> &BTreeSet<String> {
            self.base.permission_exempt_tools()
        }
        fn subagent_tool_names(&self) -> &BTreeSet<String> {
            self.base.subagent_tool_names()
        }
        fn reading_tools(&self) -> &BTreeSet<String> {
            self.base.reading_tools()
        }
        fn context_window_for_model(&self, _model: Option<&str>) -> Option<u64> {
            self.window
        }
        fn session_dirs(&self, workspace: &Path) -> Vec<PathBuf> {
            self.base.session_dirs(workspace)
        }
        fn all_session_roots(&self) -> Vec<PathBuf> {
            self.roots.lock().expect("測試鎖").clone()
        }
        fn live_sessions(&self) -> Option<Vec<LiveSession>> {
            self.live.lock().expect("測試鎖").clone()
        }
        fn build_launch_command(&self, request: &LaunchRequest<'_>) -> LaunchCommand {
            self.base.build_launch_command(request)
        }
        fn is_inherited_session_env(&self, name: &str) -> bool {
            self.base.is_inherited_session_env(name)
        }
        fn conversation_title(&self, transcript: &Path) -> Option<String> {
            self.base.conversation_title(transcript)
        }
        fn usage_report_parser(&self) -> Option<&dyn UsageReportParser> {
            None
        }
        fn team(&self) -> Option<&dyn TeamProvider> {
            self.team.as_ref().map(|t| t as &dyn TeamProvider)
        }
    }

    pub struct TestWorld {
        pub world: World,
        pub provider: Arc<TestProvider>,
        pub adapter: Arc<MemoryAdapter>,
        /// 只是讓暫存家目錄活到 World 用完。
        pub _home: tempfile::TempDir,
    }

    /// 測試用 World：手動時鐘、記憶體存檔、暫存家目錄。
    pub fn test_world_with(provider: TestProvider) -> TestWorld {
        let home = tempfile::tempdir().expect("暫存家目錄");
        let provider = Arc::new(provider);
        let adapter = Arc::new(MemoryAdapter::default());
        let world = World::for_test(WorldDeps {
            provider: provider.clone(),
            paths: Arc::new(AppPaths::new(home.path().to_path_buf())),
            adapter: Some(adapter.clone() as Arc<dyn StateAdapter>),
        });
        TestWorld { world, provider, adapter, _home: home }
    }

    /// 只需要 World 的測試（不管存檔與家目錄）。
    pub fn world_with(provider: TestProvider) -> World {
        test_world_with(provider).world
    }

    /// 訂閱主 store 的廣播（特權連線，看得到全部）。
    pub struct Sent(mpsc::UnboundedReceiver<Arc<str>>);

    impl Sent {
        pub fn on(store: &AgentStateStore) -> Self {
            Self(subscribe(store, Access::Privileged))
        }
        pub fn take(&mut self) -> Vec<Value> {
            received(&mut self.0)
        }
        /// 只看訊息類型。
        pub fn types(&mut self) -> Vec<String> {
            self.take().iter().filter_map(|m| m.get("type").and_then(Value::as_str).map(str::to_owned)).collect()
        }
    }

    /// lead 的「背景 agent 啟動」tool_result。
    pub fn launch_line(tool_id: &str, task_id: &str) -> String {
        json!({"type": "user", "message": {"role": "user", "content": [
            {"type": "tool_result", "tool_use_id": tool_id, "content": [{"type": "text", "text": format!("{LAUNCH_PREFIX}{task_id}")}]}
        ]}})
        .to_string()
    }

    fn notice(tool_ids: &[&str], task_ids: &[&str], interim: bool, at: Option<u64>) -> String {
        let mut record = json!({"type": "notice", "toolIds": tool_ids, "taskIds": task_ids, "interim": interim});
        if let (Some(at), Value::Object(map)) = (at, &mut record) {
            map.insert("at".into(), json!(at));
        }
        record.to_string()
    }

    pub fn finished_notice(tool_ids: &[&str], task_ids: &[&str]) -> String {
        notice(tool_ids, task_ids, false, None)
    }

    pub fn interim_notice(tool_ids: &[&str], task_ids: &[&str], at: Option<u64>) -> String {
        notice(tool_ids, task_ids, true, at)
    }

    pub fn tool_use(tool_id: &str, name: &str, input: Value) -> String {
        json!({"type": "assistant", "message": {"content": [{"type": "tool_use", "id": tool_id, "name": name, "input": input}]}})
            .to_string()
    }

    pub fn tool_result(tool_id: &str) -> String {
        json!({"type": "user", "message": {"content": [{"type": "tool_result", "tool_use_id": tool_id, "content": "ok"}]}})
            .to_string()
    }

    pub fn turn_end() -> String {
        json!({"type": "system", "subtype": "turn_duration", "durationMs": 1}).to_string()
    }
}
