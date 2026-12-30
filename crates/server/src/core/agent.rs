//! 一個 agent 在 server 端的狀態：`server/src/types.ts`、`agentState.ts`、`agentMessages.ts`，
//! 以及 `agentPersistence.ts` 裡「存檔」那一半（`toPersistedAgent`、`isPersistedSpawnChild`）。
//! 「讀檔還原」那一半（`restoredAgentInit`）要讀對話紀錄判斷背景 agent 是否已結束，放在 transcript 區塊。
//!
//! 注意：
//! - JS 的 Map／Set 依加入順序走訪，重送狀態（resend）與清除時的廣播順序靠它，所以集合一律用 IndexMap／IndexSet。
//!   刪除元素要用 `shift_remove`（保持順序）；`swap_remove` 會打亂順序，送給前端的訊息順序就跟 Node 不同。
//! - `lineBuffer` 改成位元組：Node 把每次讀到的區塊各自轉成字串，多位元組字元剛好被切在區塊邊界時會變成 U+FFFD；
//!   這裡留到湊滿一行才解碼，修掉這個問題（行為只會更正確）。
//! - VS Code 才有的 `terminalRef` 沒搬；存檔的 terminalName 一律是空字串。

use indexmap::{IndexMap, IndexSet};
use std::collections::HashSet;

use super::constants::DEFAULT_MAX_CONTEXT_TOKENS;
use super::messages::{AgentId, ServerMessage};
use super::schemas::{PersistedAgent, PersistedSpawn};

/// lead 的一個還活著的背景 agent。key 是它跑在底下的 tool id（spawn 呼叫的，或當機後用 SendMessage 喚回時那次呼叫的）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BackgroundSpawn {
    /// CLI 給這個 agent 的 id（task id）；完成通知與對話紀錄檔名可能用它而不是 tool id。
    pub task_id: Option<String>,
    /// 最後一則通知是「暫停」（interim）時的時間（ms）。不存檔，還原時從通知重新讀出。
    pub paused_at: Option<u64>,
}

pub type BackgroundSpawns = IndexMap<String, BackgroundSpawn>;

/// 撞到方案的用量上限。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UsageLimitHit {
    /// 什麼時候重置（epoch 秒）；CLI 沒說就是 None。
    pub resets_at: Option<u64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AgentState {
    pub id: AgentId,
    pub session_id: String,
    /// 從別人的終端機認領來的（不是本 server 開的 PTY）。stale 檢查與還原只處理這種。
    pub is_external: bool,
    pub project_dir: String,
    pub jsonl_file: String,
    /// 對話紀錄已讀到的位元組位置。
    pub file_offset: u64,
    /// 還沒湊滿一行的尾巴（位元組，見模組說明）。
    pub line_buffer: Vec<u8>,
    pub active_tool_ids: IndexSet<String>,
    pub active_tool_statuses: IndexMap<String, String>,
    pub active_tool_names: IndexMap<String, String>,
    /// parentToolId → 進行中的子工具 id。
    pub active_subagent_tool_ids: IndexMap<String, IndexSet<String>>,
    /// parentToolId → (子工具 id → 工具名稱)。
    pub active_subagent_tool_names: IndexMap<String, IndexMap<String, String>>,
    pub background_spawns: BackgroundSpawns,
    pub is_waiting: bool,
    /// 上次告訴前端這個 agent 在工作（active，還沒 waiting）。新連上的前端也要被告知：兩個工具之間沒有進行中的工具可以表示它在忙。
    pub turn_active: bool,
    pub permission_sent: bool,
    /// 被方案的用量上限擋下來，在等重置。開始新的一輪、或重置時間到了就清掉。不存檔。
    pub usage_limit: Option<UsageLimitHit>,
    pub had_tools_in_turn: bool,
    /// 這一輪到目前為止，最後一個指令（Bash／PowerShell）是失敗的。後面有指令成功就清掉。不存檔。
    pub last_command_failed: bool,
    /// 角色的來源標籤（啟動時所在資料夾的名字）。
    pub directory_name: Option<String>,
    /// 我們開的 agent 在哪個資料夾跑（完整路徑）；外部 agent 沒有。前端靠它找 repo，不能用名稱反查：資料夾會同名。
    pub launch_path: Option<String>,
    /// 最後收到對話紀錄資料的時間（ms）；0 代表從來沒有。
    pub last_data_at: u64,
    pub lines_processed: u64,
    /// 已經警告過的未知 record.type（避免洗版）。
    pub seen_unknown_record_types: HashSet<String>,
    /// 收過這個 agent 的 hook 事件（有 hook 就不跑猜測式計時器）。
    pub hook_delivered: bool,
    /// 沒有對話紀錄，狀態全靠 hook。
    pub hooks_only: bool,
    pub provider_id: Option<String>,
    /// SessionEnd(reason=clear) 之後、SessionStart(source=clear) 之前。
    pub pending_clear: bool,
    pub current_hook_tool_id: Option<String>,
    pub current_hook_tool_name: Option<String>,
    /// 目前這次 PreToolUse 是不是產生隊友；PostToolUse 不清掉（PostToolUse 可能比 SubagentStart 先到）。
    pub current_hook_is_teammate_spawn: bool,

    // ── Context window（transcript 區塊的 contextUsage）──
    pub context_tokens: u64,
    pub max_context_tokens: u64,
    pub saw_main_chain_usage: bool,
    pub reported_context_window: Option<u64>,
    /// 已經送過 agentContextUsage：/clear 後的 0 是真的讀數，每次連線都要重送。
    pub context_reported: bool,

    // ── Agent Teams ──
    pub team_name: Option<String>,
    pub agent_name: Option<String>,
    /// teamName 是從 session 自己的紀錄標籤讀到的（權威，不會被 spawn 結果改掉）。不存檔。
    pub team_name_from_tags: bool,
    pub is_team_lead: Option<bool>,
    pub lead_agent_id: Option<AgentId>,
    pub team_uses_tmux: Option<bool>,
    /// 升格成角色的匿名背景 agent：產生它的 lead 的 Agent tool_use id。
    pub spawn_tool_use_id: Option<String>,
    /// 輸入帶 `name` 的 spawn 呼叫（未來的隊友）；重送 agentToolStart 時要帶 isTeammateSpawn。不存檔。
    pub teammate_spawn_tool_ids: IndexSet<String>,

    // ── 外觀 ──
    pub palette: Option<u32>,
    pub repeat: Option<u32>,
    /// 出現時想坐的位子（接續的對話原本的座位）；被佔了就坐別處。
    pub seat_id: Option<String>,
}

/// 建立 agent 時一定要說的事：它是誰、對話紀錄在哪、程序是不是我們的。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentInit {
    pub id: AgentId,
    pub session_id: String,
    pub project_dir: String,
    pub jsonl_file: String,
    pub is_external: bool,
}

impl AgentState {
    /// `createAgentState`：所有建立路徑（終端機啟動、認領、隊友、背景 agent、還原）都從這裡開始，
    /// 其他欄位用 struct update 語法覆寫：`AgentState { directory_name: Some(..), ..AgentState::new(init) }`。
    pub fn new(init: AgentInit) -> Self {
        Self {
            id: init.id,
            session_id: init.session_id,
            is_external: init.is_external,
            project_dir: init.project_dir,
            jsonl_file: init.jsonl_file,
            file_offset: 0,
            line_buffer: Vec::new(),
            active_tool_ids: IndexSet::new(),
            active_tool_statuses: IndexMap::new(),
            active_tool_names: IndexMap::new(),
            active_subagent_tool_ids: IndexMap::new(),
            active_subagent_tool_names: IndexMap::new(),
            background_spawns: IndexMap::new(),
            is_waiting: false,
            turn_active: false,
            permission_sent: false,
            usage_limit: None,
            had_tools_in_turn: false,
            last_command_failed: false,
            directory_name: None,
            launch_path: None,
            last_data_at: 0,
            lines_processed: 0,
            seen_unknown_record_types: HashSet::new(),
            hook_delivered: false,
            hooks_only: false,
            provider_id: None,
            pending_clear: false,
            current_hook_tool_id: None,
            current_hook_tool_name: None,
            current_hook_is_teammate_spawn: false,
            context_tokens: 0,
            max_context_tokens: DEFAULT_MAX_CONTEXT_TOKENS,
            saw_main_chain_usage: false,
            reported_context_window: None,
            context_reported: false,
            team_name: None,
            agent_name: None,
            team_name_from_tags: false,
            is_team_lead: None,
            lead_agent_id: None,
            team_uses_tmux: None,
            spawn_tool_use_id: None,
            teammate_spawn_tool_ids: IndexSet::new(),
            palette: None,
            repeat: None,
            seat_id: None,
        }
    }

    /// 這個 tool id 是不是未來隊友的 spawn（重送 agentToolStart 時的 isTeammateSpawn：`has(id) || undefined`）。
    pub fn teammate_spawn_flag(&self, tool_id: &str) -> Option<bool> {
        self.teammate_spawn_tool_ids.contains(tool_id).then_some(true)
    }
}

/// `agentCreated`（agentMessages.ts）：告訴辦公室有新 agent。
pub fn agent_created_message(agent: &AgentState) -> ServerMessage {
    ServerMessage::AgentCreated {
        id: agent.id,
        directory_name: agent.directory_name.clone(),
        directory_path: agent.launch_path.clone(),
        is_external: agent.is_external.then_some(true),
        is_teammate: agent.lead_agent_id.map(|_| true),
        teammate_name: agent.agent_name.clone(),
        parent_agent_id: agent.lead_agent_id,
        team_name: agent.team_name.clone(),
        hooks_only: agent.hooks_only.then_some(true),
        palette: agent.palette,
        repeat: agent.repeat,
        seat_id: agent.seat_id.clone(),
    }
}

/// 背景 agent 的存檔形式；沒有活著的就省略。
pub fn persist_background_spawns(spawns: &BackgroundSpawns) -> Option<Vec<PersistedSpawn>> {
    (!spawns.is_empty()).then(|| {
        spawns
            .iter()
            .map(|(tool_id, spawn)| PersistedSpawn { tool_id: tool_id.clone(), task_id: spawn.task_id.clone() })
            .collect()
    })
}

/// 存檔形式；背景 agent 的子角色回 None：它是衍生狀態，重開後每秒的掃描會從 sidecar 重建。
/// 存了的話會復活一個永遠等不到完成通知的角色。
pub fn to_persisted_agent(agent: &AgentState) -> Option<PersistedAgent> {
    if agent.spawn_tool_use_id.is_some() {
        return None;
    }
    Some(PersistedAgent {
        id: agent.id,
        session_id: Some(agent.session_id.clone()),
        terminal_name: String::new(),
        is_external: agent.is_external.then_some(true),
        jsonl_file: agent.jsonl_file.clone(),
        project_dir: agent.project_dir.clone(),
        directory_name: agent.directory_name.clone(),
        team_name: agent.team_name.clone(),
        agent_name: agent.agent_name.clone(),
        is_team_lead: agent.is_team_lead,
        lead_agent_id: agent.lead_agent_id,
        team_uses_tmux: agent.team_uses_tmux,
        background_spawns: persist_background_spawns(&agent.background_spawns),
        palette: agent.palette,
        repeat: agent.repeat,
        ..PersistedAgent::default()
    })
}

/// 存檔裡的背景 agent 子角色（有 leadAgentId 但沒有 teamName）。從不直接還原；舊版存下的也藉此略過。
pub fn is_persisted_spawn_child(persisted: &PersistedAgent) -> bool {
    persisted.lead_agent_id.is_some() && persisted.team_name.as_deref().unwrap_or("").is_empty()
}

#[cfg(test)]
pub(crate) mod test_support {
    use super::*;

    /// 測試用：最少欄位的 agent。
    pub fn agent(id: AgentId) -> AgentState {
        AgentState::new(AgentInit {
            id,
            session_id: format!("session-{id}"),
            project_dir: "/project".into(),
            jsonl_file: format!("/project/session-{id}.jsonl"),
            is_external: false,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::test_support::agent;
    use super::*;
    use serde_json::json;

    #[test]
    fn new_agent_starts_at_rest_with_the_default_window() {
        let a = agent(1);
        assert_eq!(a.max_context_tokens, DEFAULT_MAX_CONTEXT_TOKENS);
        assert!(!a.is_waiting && !a.hook_delivered && a.active_tool_ids.is_empty());
    }

    #[test]
    fn agent_created_message_marks_teammates_and_omits_false_flags() {
        let teammate = AgentState { lead_agent_id: Some(1), agent_name: Some("bob".into()), ..agent(2) };
        let value = serde_json::to_value(agent_created_message(&teammate)).expect("可序列化");
        assert_eq!(
            value,
            json!({ "type": "agentCreated", "id": 2, "isTeammate": true, "teammateName": "bob", "parentAgentId": 1 })
        );
    }

    #[test]
    fn spawn_children_are_never_persisted() {
        let child = AgentState { spawn_tool_use_id: Some("toolu_1".into()), ..agent(5) };
        assert_eq!(to_persisted_agent(&child), None);
    }

    #[test]
    fn persisted_shape_matches_node() {
        let mut a = AgentState { is_external: true, palette: Some(2), repeat: Some(1), ..agent(3) };
        a.background_spawns.insert("t1".into(), BackgroundSpawn::default());
        a.background_spawns.insert("t2".into(), BackgroundSpawn { task_id: Some("x".into()), paused_at: Some(9) });
        let value = serde_json::to_value(to_persisted_agent(&a)).expect("可序列化");
        assert_eq!(
            value,
            json!({
                "id": 3, "sessionId": "session-3", "terminalName": "", "isExternal": true,
                "jsonlFile": "/project/session-3.jsonl", "projectDir": "/project",
                "backgroundSpawns": [{ "toolId": "t1" }, { "toolId": "t2", "taskId": "x" }],
                "palette": 2, "repeat": 1
            })
        );
    }

    #[test]
    fn spawn_child_detection_needs_a_lead_and_no_team() {
        let base = PersistedAgent { id: 1, jsonl_file: "/a".into(), project_dir: "/".into(), ..Default::default() };
        assert!(!is_persisted_spawn_child(&base));
        let child = PersistedAgent { lead_agent_id: Some(2), ..base.clone() };
        assert!(is_persisted_spawn_child(&child));
        let teammate = PersistedAgent { lead_agent_id: Some(2), team_name: Some("t".into()), ..base };
        assert!(!is_persisted_spawn_child(&teammate));
    }
}
