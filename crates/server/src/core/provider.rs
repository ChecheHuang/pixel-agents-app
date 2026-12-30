//! CLI 提供者的抽象：`core/src/provider.ts` 與 `core/src/teamProvider.ts`。
//!
//! 目前只有 Claude Code 一個實作（hooks 區塊的 `hooks::claude::ClaudeProvider`）。保留成 trait 是因為
//! transcript 與 hooks 的單元測試要換成假的提供者；不是為了多支援別的 CLI。
//!
//! 跟 TS 的差別：
//! - 安裝／移除 hook、狀態列（`installHooks`、`uninstallHooks`、`areHooksInstalled`、`UsageBridge.install` 等）
//!   會改使用者的檔案、是 async，不放在 trait 上，由 hooks 區塊以 async 函式提供（見 `crate::hooks`）。
//!   trait 只留純計算與「讀小檔」的查詢，方便在 World 執行緒上同步呼叫。
//! - `terminalNamePrefix` 只給 VS Code 認終端機用，沒搬。
//! - `getSessionDirs`、`conversationTitle` 這類會讀檔的方法是同步的：只能在 World 執行緒（本來就可以阻塞）
//!   或 `spawn_blocking` 裡呼叫，不要在 async 工作裡直接呼叫。

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use super::messages::UsageWindow;

/// 各提供者的 hook 事件正規化成的共同事件。
#[derive(Debug, Clone, PartialEq)]
pub enum AgentEvent {
    ToolStart {
        tool_id: String,
        tool_name: String,
        input: Option<Value>,
        /// 工具在背景跑（Claude 的 Agent/Task `run_in_background`）：用來避免替隊友產生幽靈子角色。
        run_in_background: Option<bool>,
    },
    ToolEnd {
        tool_id: String,
        /// 結束的是主 agent 跑的指令（Claude 的 Bash／PowerShell）才有值：true＝失敗。其他工具、子 agent 的指令、使用者中斷都是 None。
        command_failed: Option<bool>,
    },
    TurnEnd {
        /// true：agent 停下來等使用者（Notification(idle_prompt)），顯示「等待輸入」；否則是「完成」。
        awaiting_input: Option<bool>,
    },
    SubagentStart {
        parent_tool_id: String,
        tool_id: String,
        tool_name: String,
        input: Option<Value>,
        run_in_background: Option<bool>,
    },
    SubagentEnd {
        parent_tool_id: String,
        tool_id: String,
        /// CLI 有給時，是結束的那個子 agent 自己的對話紀錄（分辨同一個 lead 底下哪個隊友結束了）。
        agent_transcript_path: Option<String>,
    },
    SubagentTurnEnd {
        parent_tool_id: String,
        reason: SubagentTurnEndReason,
    },
    Progress {
        tool_id: String,
        data: Value,
    },
    PermissionRequest,
    SessionStart {
        source: Option<String>,
        transcript_path: Option<String>,
        cwd: Option<String>,
    },
    SessionEnd {
        reason: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubagentTurnEndReason {
    Idle,
    Completed,
}

/// `normalizeHookEvent` 的結果。
#[derive(Debug, Clone, PartialEq)]
pub struct NormalizedHookEvent {
    pub session_id: String,
    pub event: AgentEvent,
}

/// 帳號方案用量（狀態列回報的一次內容），兩個視窗可以各自缺。
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ReportedUsage {
    pub five_hour: Option<UsageWindow>,
    pub seven_day: Option<UsageWindow>,
}

/// CLI 自己量的某個 session 的 context（Claude：狀態列的 `context_window`），比對話紀錄的估計準。
#[derive(Debug, Clone, PartialEq)]
pub struct ReportedContext {
    pub session_id: String,
    /// 0-100。
    pub used_percentage: f64,
    pub window_tokens: u64,
}

/// `buildLaunchCommand` 的選項。兩個布林是 CLI 參數本身的開關（不是切換函式行為的旗標），所以保留成欄位。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LaunchOptions {
    pub bypass_permissions: bool,
    /// 接續既有 session（同一個 id、同一份對話紀錄）。只會問有 `conversation_title` 的提供者。
    pub resume: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchCommand {
    pub command: String,
    pub args: Vec<String>,
    /// 要額外設定的環境變數（蓋在繼承來的環境上）。
    pub env: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchRequest<'a> {
    pub session_id: &'a str,
    pub cwd: &'a Path,
    pub options: LaunchOptions,
}

/// 帳號用量回報（狀態列橋接）裡的純計算部分。安裝、移除、是否已安裝在 hooks 區塊（會改檔案）。
pub trait UsageReportParser: Send + Sync {
    /// 安裝前給使用者看的說明（段落以空行分隔）。
    fn disclosure(&self) -> &str;
    /// 驗證狀態列 POST 來的用量；形狀不對回 None。
    fn normalize_report(&self, raw: &Value) -> Option<ReportedUsage>;
    /// 同一則 POST 裡回報者自己的 context；還沒有（第一個回應前）或形狀不對回 None。
    fn normalize_context(&self, raw: &Value) -> Option<ReportedContext>;
}

/// 有 hook API 的 CLI。
pub trait HookProvider: Send + Sync {
    fn id(&self) -> &str;
    fn display_name(&self) -> &str;
    /// 協定版本；看不懂的版本 server 不處理它的事件。
    fn protocol_version(&self) -> u32;

    /// 原始 hook 內容 → 共同事件；要忽略的事件回 None。
    fn normalize_hook_event(&self, raw: &Map<String, Value>) -> Option<NormalizedHookEvent>;
    /// 第一次安裝 hook 前的同意說明（標題、內文）。原樣送給前端，前端不能自己改字。
    fn consent_disclosure(&self) -> ConsentDisclosure;

    /// 工具狀態文字（"Read" → "Reading foo.ts"）。
    fn format_tool_status(&self, tool_name: &str, input: Option<&Value>) -> String;
    /// 不會觸發「可能在等允許」計時器的工具。
    fn permission_exempt_tools(&self) -> &BTreeSet<String>;
    /// 會產生子 agent 角色的工具。
    fn subagent_tool_names(&self) -> &BTreeSet<String>;
    /// 畫「閱讀」動畫而不是「打字」動畫的工具。
    fn reading_tools(&self) -> &BTreeSet<String>;
    /// 送給前端（`providerCapabilities`）的順序。集合會照字母排，但 Node 版送的是宣告順序，
    /// 前端與比對工具都看得到這個順序，所以提供者可以覆寫成自己的宣告順序。
    fn subagent_tool_names_in_order(&self) -> Vec<String> {
        self.subagent_tool_names().iter().cloned().collect()
    }
    fn reading_tools_in_order(&self) -> Vec<String> {
        self.reading_tools().iter().cloned().collect()
    }

    /// 模型的 context window（token）。認不得的模型回 None，執行端就保留之前的估計。
    fn context_window_for_model(&self, model: Option<&str>) -> Option<u64>;

    /// 某個工作目錄的 session 資料夾（`~/.claude/projects/<正規化路徑>`）。
    fn session_dirs(&self, workspace: &Path) -> Vec<PathBuf>;
    /// 所有 session 的根資料夾（「監看所有 session」用）。
    fn all_session_roots(&self) -> Vec<PathBuf>;
    /// 還在跑的 CLI session（Claude：`~/.claude/sessions/<pid>.json` 且 pid 還活著）。
    /// None＝沒有記錄資料夾（舊版 CLI），這時沒辦法判斷外部 agent 是否已結束。會讀檔。
    fn live_sessions(&self) -> Option<Vec<LiveSession>>;
    /// 「+」按鈕啟動 CLI 的命令。
    fn build_launch_command(&self, request: &LaunchRequest<'_>) -> LaunchCommand;
    /// 這個環境變數是不是 CLI 匯出給子行程、標記「你在某個 session 裡」的記號。
    /// server 若是從 Claude 的 session 裡開的，新開的 agent 不能繼承這些（Claude 看到會關掉對話紀錄）。
    fn is_inherited_session_env(&self, name: &str) -> bool;
    /// 對話紀錄的標題（使用者改過的名字優先）；沒有回 None。會讀檔。
    fn conversation_title(&self, transcript: &Path) -> Option<String>;

    fn usage_report_parser(&self) -> Option<&dyn UsageReportParser>;
    /// Agent Teams（Claude）；不支援團隊的 CLI 回 None。
    fn team(&self) -> Option<&dyn TeamProvider>;
}

/// 一個還在跑的 CLI session。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveSession {
    pub session_id: String,
    /// 對話紀錄所在資料夾的名字（agent 的 projectDir 的最後一段）。
    pub project_dir_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsentDisclosure {
    pub headline: String,
    pub disclosure: String,
}

/// 一則背景 agent 完成通知點名的 agent（spawn 的 tool id 或 task id）。
/// `interim`：agent 只是停下來等自己的背景工作，之後還會再通知，不能結束它的 spawn。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SpawnNotice {
    pub tool_ids: Vec<String>,
    pub task_ids: Vec<String>,
    pub interim: bool,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct SpawnNotices {
    pub notices: Vec<SpawnNotice>,
    /// 這筆紀錄寫入的時間（ms），紀錄有寫才有。
    pub at: Option<u64>,
}

/// `discoverTeammates` 找到的一個隊友對話紀錄。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TeammateTranscript {
    pub jsonl_path: PathBuf,
    pub teammate_name: String,
    /// 獨立 session 的隊友有自己的 id；沒有的跟 lead 共用 session。
    pub session_id: Option<String>,
    pub tool_use_id: Option<String>,
    pub task_id: Option<String>,
    pub description: Option<String>,
    /// 有名字的是隊友（Teammate），沒名字的是子 agent（Sub-agent）。
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamMetadata {
    pub team_name: String,
    /// lead 是 None；隊友是自己的名字。
    pub agent_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RecordTeamMetadata {
    pub team_name: Option<String>,
    pub agent_name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeammateSpawn {
    pub team_name: String,
    pub teammate_name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BackgroundAgentLaunch {
    pub task_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoverTeammatesRequest<'a> {
    pub project_dir: &'a Path,
    pub lead_session_id: &'a str,
    pub team_name: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolResultQuery<'a> {
    pub tool_name: &'a str,
    pub result_content: &'a Value,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolCallQuery<'a> {
    pub tool_name: &'a str,
    pub input: &'a Map<String, Value>,
}

/// Lead＋Teammates（Claude Agent Teams）。語意層的查詢：問「團隊裡有誰」，不問「sidecar 檔在哪」。
/// 會讀檔的方法同樣只能在 World 執行緒或 spawn_blocking 裡呼叫。
pub trait TeamProvider: Send + Sync {
    fn provider_id(&self) -> &str;
    /// 可能產生常駐隊友的工具（只是快速過濾；權威判斷是 `is_teammate_spawn_call`）。
    fn teammate_spawn_tools(&self) -> &BTreeSet<String>;
    /// 回合內的短命子 agent 工具（Claude：Task）。
    fn within_turn_subagent_tools(&self) -> &BTreeSet<String>;
    fn is_teammate_spawn_call(&self, call: &ToolCallQuery<'_>) -> bool;
    fn extract_teammate_name_from_event(&self, event: &Map<String, Value>) -> Option<String>;
    fn discover_teammates(&self, request: &DiscoverTeammatesRequest<'_>) -> Vec<TeammateTranscript>;
    fn extract_teammate_spawn_from_tool_result(&self, result: &ToolResultQuery<'_>) -> Option<TeammateSpawn>;
    fn extract_background_agent_from_tool_result(&self, result: &ToolResultQuery<'_>) -> Option<BackgroundAgentLaunch>;
    fn read_spawn_notices(&self, record: &Map<String, Value>) -> Option<SpawnNotices>;
    fn tool_result_ids(&self, record: &Map<String, Value>) -> Vec<String>;
    fn names_teammate(&self, call: &ToolCallQuery<'_>) -> bool;
    fn team_metadata_for_session(&self, jsonl_path: &Path) -> Option<TeamMetadata>;
    fn team_metadata_from_record(&self, record: &Map<String, Value>) -> Option<RecordTeamMetadata>;
    /// 團隊目前還在的成員名字；讀不到（團隊解散）回 None。
    fn team_members(&self, team_name: &str) -> Option<BTreeSet<String>>;
}

/// `normalizeProjectPath`：Claude 在 `~/.claude/projects/<名字>/` 的命名規則——英數與 `-` 以外的字元都換成 `-`。
/// 以 UTF-16 單位計算（JS 的 regex 逐個 UTF-16 單位取代），所以 BMP 以外的字元（例如 emoji）會變成兩個 `-`。
pub fn normalize_project_path(abs_path: &str) -> String {
    abs_path
        .encode_utf16()
        .map(|unit| match char::from_u32(u32::from(unit)) {
            Some(c) if c.is_ascii_alphanumeric() || c == '-' => c,
            _ => '-',
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// 測試用的提供者：豁免 `Read`、子 agent 工具 `Task`，其他查詢都回空。
    pub struct FakeProvider {
        pub exempt: BTreeSet<String>,
        pub subagent_tools: BTreeSet<String>,
        pub reading: BTreeSet<String>,
    }

    impl Default for FakeProvider {
        fn default() -> Self {
            Self {
                exempt: ["Read".to_owned()].into_iter().collect(),
                subagent_tools: ["Task".to_owned()].into_iter().collect(),
                reading: ["Read".to_owned()].into_iter().collect(),
            }
        }
    }

    impl HookProvider for FakeProvider {
        fn id(&self) -> &str {
            "fake"
        }
        fn display_name(&self) -> &str {
            "Fake"
        }
        fn protocol_version(&self) -> u32 {
            1
        }
        fn normalize_hook_event(&self, _raw: &Map<String, Value>) -> Option<NormalizedHookEvent> {
            None
        }
        fn consent_disclosure(&self) -> ConsentDisclosure {
            ConsentDisclosure { headline: String::new(), disclosure: String::new() }
        }
        fn format_tool_status(&self, tool_name: &str, _input: Option<&Value>) -> String {
            format!("Using {tool_name}")
        }
        fn permission_exempt_tools(&self) -> &BTreeSet<String> {
            &self.exempt
        }
        fn subagent_tool_names(&self) -> &BTreeSet<String> {
            &self.subagent_tools
        }
        fn reading_tools(&self) -> &BTreeSet<String> {
            &self.reading
        }
        fn context_window_for_model(&self, _model: Option<&str>) -> Option<u64> {
            None
        }
        fn session_dirs(&self, _workspace: &Path) -> Vec<PathBuf> {
            Vec::new()
        }
        fn all_session_roots(&self) -> Vec<PathBuf> {
            Vec::new()
        }
        fn live_sessions(&self) -> Option<Vec<LiveSession>> {
            None
        }
        fn build_launch_command(&self, _request: &LaunchRequest<'_>) -> LaunchCommand {
            LaunchCommand { command: "fake".into(), args: Vec::new(), env: Vec::new() }
        }
        fn is_inherited_session_env(&self, _name: &str) -> bool {
            false
        }
        fn conversation_title(&self, _transcript: &Path) -> Option<String> {
            None
        }
        fn usage_report_parser(&self) -> Option<&dyn UsageReportParser> {
            None
        }
        fn team(&self) -> Option<&dyn TeamProvider> {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_project_path_matches_claude_naming() {
        assert_eq!(normalize_project_path("C:\\work\\repo"), "C--work-repo");
        assert_eq!(normalize_project_path("/home/u/my_app.v2"), "-home-u-my-app-v2");
        assert_eq!(normalize_project_path("/tmp/中文"), "-tmp---");
        // emoji 是兩個 UTF-16 單位，JS 會換成兩個 '-'
        assert_eq!(normalize_project_path("/a😀"), "-a--");
    }
}
