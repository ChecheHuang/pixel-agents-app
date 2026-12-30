//! Claude Code 提供者：`providers/hook/claude/claude.ts`（`claudeProvider`）與它用到的 Claude 專屬模組。
//!
//! [`ClaudeProvider`] 實作 `core::provider::HookProvider`：hook 事件正規化（`normalizeHookEvent`）、工具狀態文字
//! （`formatToolStatus`，`BASH_COMMAND_DISPLAY_MAX_LENGTH` 等截斷規則）、模型的 context 視窗、session 資料夾
//! （`~/.claude/projects/<normalize_project_path(cwd)>`）、啟動指令（`claude --session-id <id>`／`--resume <id>`，
//! `--dangerously-skip-permissions`）、對話標題、還在跑的 session、團隊（[`team`]）、用量解析（[`usage`]）。
//! 安裝相關的方法不在 trait 上，見 [`super::install`]。
//!
//! 照 TS 搬並把 `__tests__/claude*.test.ts`（provider、team、usage、title、liveSessions、sessionEnv、commandIdentity、
//! hookEntries、settingsFile、statusLine*）一起搬。

pub mod consent_copy;
pub mod constants;
pub mod entries;
pub mod live_sessions;
pub mod session_env;
pub mod settings_file;
pub mod statusline;
pub mod team;
pub mod title;
pub mod usage;


use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use regex::Regex;
use serde_json::{Map, Value};

use crate::core::constants::{BASH_COMMAND_DISPLAY_MAX_LENGTH, TASK_DESCRIPTION_DISPLAY_MAX_LENGTH};
use crate::core::paths::AppPaths;
use crate::core::provider::{
    normalize_project_path, AgentEvent, ConsentDisclosure, HookProvider, LaunchCommand, LaunchRequest, LiveSession,
    NormalizedHookEvent, SubagentTurnEndReason, TeamProvider, UsageReportParser,
};

use self::constants::{
    CLAUDE_LARGE_CONTEXT_WINDOW, CLAUDE_SMALL_CONTEXT_MODEL_PATTERN, CLAUDE_SMALL_CONTEXT_WINDOW, CLAUDE_SUBAGENT_TOOLS,
};

/// 提供者 id（網址 `/api/hooks/claude`、config.json 的 key）。
pub const CLAUDE_PROVIDER_ID: &str = "claude";
const CLAUDE_DISPLAY_NAME: &str = "Claude Code";
/// hook 事件的協定版本。
const CLAUDE_PROTOCOL_VERSION: u32 = 1;
/// PostToolUse／SubagentStop 沒帶 tool id：回這個記號，由事件處理用自己記的 currentHookToolId 對應。
pub const CURRENT_TOOL_ID: &str = "current";
/// 模型 id 不是真的模型（Claude 自己插入的紀錄）。
const SYNTHETIC_MODEL: &str = "<synthetic>";
/// 截斷後補上的刪節號。
const ELLIPSIS: char = '\u{2026}';

/// 不超過 `max_units` 個 UTF-16 單位的最長前綴（JS 的 `slice(0, n)`；不會切開一個字元）。
pub(crate) fn truncate_utf16(text: &str, max_units: usize) -> &str {
    let end = text
        .char_indices()
        .scan(0usize, |units, (index, c)| {
            *units += c.len_utf16();
            Some((index + c.len_utf8(), *units))
        })
        .take_while(|(_, units)| *units <= max_units)
        .last()
        .map_or(0, |(end, _)| end);
    &text[..end]
}

/// 超過 `max_units` 個 UTF-16 單位就截斷並加刪節號（JS 的 `s.length > n ? s.slice(0, n) + '…' : s`）。
fn ellipsize(text: &str, max_units: usize) -> String {
    if text.encode_utf16().count() <= max_units {
        return text.to_owned();
    }
    format!("{}{ELLIPSIS}", truncate_utf16(text, max_units))
}

/// Node 的 `path.basename`：Windows 認 `/` 與 `\`，其他平台只認 `/`；結尾的分隔符號不算。
fn basename(path: &str) -> &str {
    let is_separator = |c: char| c == '/' || (cfg!(windows) && c == '\\');
    path.trim_end_matches(is_separator).rsplit(is_separator).next().unwrap_or("")
}

fn str_field<'a>(input: Option<&'a Value>, key: &str) -> Option<&'a str> {
    input.and_then(|v| v.get(key)).and_then(Value::as_str)
}

/// 工具狀態文字（`formatToolStatus`）。純計算。
pub fn format_tool_status(tool_name: &str, input: Option<&Value>) -> String {
    let base = |key: &str| basename(str_field(input, key).unwrap_or(""));
    let non_empty = |key: &str| str_field(input, key).filter(|s| !s.is_empty());
    match tool_name {
        "Read" => format!("讀取 {}", base("file_path")),
        "Edit" => format!("編輯 {}", base("file_path")),
        "Write" => format!("寫入 {}", base("file_path")),
        "Bash" => format!("執行：{}", ellipsize(str_field(input, "command").unwrap_or(""), BASH_COMMAND_DISPLAY_MAX_LENGTH)),
        "Glob" => "搜尋檔案".to_owned(),
        "Grep" => "搜尋程式碼".to_owned(),
        "WebFetch" => "讀取網頁".to_owned(),
        "WebSearch" => "搜尋網路".to_owned(),
        "Task" | "Agent" => non_empty("description")
            .map_or_else(|| "Running subtask".to_owned(), |d| format!("子任務：{}", ellipsize(d, TASK_DESCRIPTION_DISPLAY_MAX_LENGTH))),
        "AskUserQuestion" => "等你回答".to_owned(),
        "EnterPlanMode" => "規劃中".to_owned(),
        "NotebookEdit" => "編輯 notebook".to_owned(),
        "TeamCreate" => non_empty("team_name").map_or_else(|| "Creating team".to_owned(), |t| format!("Creating team: {t}")),
        "SendMessage" => non_empty("recipient").map_or_else(|| "Sending message".to_owned(), |r| format!("-> {r}")),
        other => format!("使用 {other}"),
    }
}

fn now_ms() -> u128 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0)
}

fn raw_str(raw: &Map<String, Value>, key: &str) -> Option<String> {
    raw.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn is_true(value: Option<&Value>) -> bool {
    value == Some(&Value::Bool(true))
}

/// 跑指令的工具：讀檔、搜尋失敗很常見又無傷大雅，不算「指令失敗」。
const COMMAND_TOOLS: [&str; 2] = ["Bash", "PowerShell"];

/// 這次結束的指令有沒有失敗；不是主 agent 的指令就是 None。子 agent 的 hook 共用主 agent 的 session、多帶 `agent_id`，
/// 它的失敗不算在主 agent 頭上；使用者自己中斷的（`is_interrupt`）也不是出事。
fn command_failed(raw: &Map<String, Value>, event_name: &str) -> Option<bool> {
    let is_command = raw.get("tool_name").and_then(Value::as_str).is_some_and(|name| COMMAND_TOOLS.contains(&name));
    (is_command && !raw.contains_key("agent_id") && !is_true(raw.get("is_interrupt"))).then_some(event_name == "PostToolUseFailure")
}

/// Claude 的原始 hook 內容只在這裡讀；下游只看正規化後的 [`AgentEvent`]。
/// PreToolUse 的 tool id 是合成的 `hook-<時間>`（真的 id 之後從對話紀錄來）；PostToolUse／SubagentStop 回
/// [`CURRENT_TOOL_ID`]。`now_ms` 是產生合成 id 用的時間（照 TS 用 Date.now()）。
pub fn normalize_claude_hook_event(raw: &Map<String, Value>, now_ms: u128) -> Option<NormalizedHookEvent> {
    let event_name = raw.get("hook_event_name")?.as_str()?;
    let session_id = raw.get("session_id")?.as_str()?.to_owned();
    let current = || CURRENT_TOOL_ID.to_owned();
    let event = match event_name {
        "PreToolUse" => {
            // TS 的 typeof === 'object' 也接受陣列；其他型別換成空物件。
            let input = raw.get("tool_input").filter(|v| v.is_object() || v.is_array()).cloned().unwrap_or_else(|| Value::Object(Map::new()));
            AgentEvent::ToolStart {
                tool_id: format!("hook-{now_ms}"),
                tool_name: raw_str(raw, "tool_name").unwrap_or_default(),
                run_in_background: Some(is_true(input.get("run_in_background"))),
                input: Some(input),
            }
        }
        "PostToolUse" | "PostToolUseFailure" => AgentEvent::ToolEnd { tool_id: current(), command_failed: command_failed(raw, event_name) },
        "Stop" => AgentEvent::TurnEnd { awaiting_input: None },
        "SubagentStart" => {
            let agent_type = raw_str(raw, "agent_type").unwrap_or_else(|| "unknown".to_owned());
            AgentEvent::SubagentStart {
                parent_tool_id: current(),
                tool_id: format!("hook-sub-{agent_type}-{now_ms}"),
                tool_name: agent_type,
                input: Some(Value::Object(raw.clone())),
                run_in_background: Some(is_true(raw.get("run_in_background"))),
            }
        }
        "SubagentStop" => AgentEvent::SubagentEnd {
            parent_tool_id: current(),
            tool_id: current(),
            agent_transcript_path: raw_str(raw, "agent_transcript_path"),
        },
        "PermissionRequest" => AgentEvent::PermissionRequest,
        "Notification" => match raw.get("notification_type").and_then(Value::as_str) {
            Some("permission_prompt") => AgentEvent::PermissionRequest,
            // idle_prompt＝Claude 停下來等使用者，不只是回合結束：顯示「等待輸入」而不是「完成」。
            Some("idle_prompt") => AgentEvent::TurnEnd { awaiting_input: Some(true) },
            _ => return None,
        },
        "SessionStart" => AgentEvent::SessionStart {
            source: raw_str(raw, "source"),
            transcript_path: raw_str(raw, "transcript_path"),
            cwd: raw_str(raw, "cwd"),
        },
        "SessionEnd" => AgentEvent::SessionEnd { reason: raw_str(raw, "reason") },
        "TeammateIdle" => AgentEvent::SubagentTurnEnd { parent_tool_id: current(), reason: SubagentTurnEndReason::Idle },
        "TaskCompleted" => AgentEvent::SubagentTurnEnd { parent_tool_id: current(), reason: SubagentTurnEndReason::Completed },
        // UserPromptSubmit、TaskCreated 已經不裝了，但舊安裝還會送：安靜地丟掉。
        _ => return None,
    };
    Some(NormalizedHookEvent { session_id, event })
}

/// Windows 的 `canonicalize` 會加 `\\?\` 前綴；Node 的 realpath 不會。
fn without_verbatim_prefix(path: PathBuf) -> PathBuf {
    let text = path.to_string_lossy();
    if let Some(rest) = text.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{rest}"));
    }
    text.strip_prefix(r"\\?\").map_or_else(|| path.clone(), PathBuf::from)
}

/// 解析符號連結後的路徑；不存在就是 None。Node 的 realpathSync（JS 版）不改大小寫，所以只差大小寫時當作沒變
/// （Windows 的 canonicalize 會回磁碟上的大小寫）。
fn resolved_workspace(workspace: &Path) -> Option<PathBuf> {
    let resolved = without_verbatim_prefix(std::fs::canonicalize(workspace).ok()?);
    let same = if cfg!(windows) {
        resolved.to_string_lossy().to_lowercase() == workspace.to_string_lossy().to_lowercase()
    } else {
        resolved == workspace
    };
    (!same).then_some(resolved)
}

/// Claude Code 提供者。持有家目錄（`~/.claude/...` 的位置），不讀環境變數。
pub struct ClaudeProvider {
    paths: Arc<AppPaths>,
    team: team::ClaudeTeamProvider,
    usage: usage::ClaudeUsageParser,
    permission_exempt_tools: BTreeSet<String>,
    subagent_tools: BTreeSet<String>,
    reading_tools: BTreeSet<String>,
    small_context_models: Regex,
}

/// 宣告順序就是送給前端的順序（跟 Node 版的 `readingTools` 一樣）。
const CLAUDE_READING_TOOLS: [&str; 5] = ["Read", "Grep", "Glob", "WebFetch", "WebSearch"];

fn tool_set(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_owned()).collect()
}

impl ClaudeProvider {
    pub fn new(paths: Arc<AppPaths>) -> Self {
        Self {
            team: team::ClaudeTeamProvider::new(Arc::clone(&paths)),
            paths,
            usage: usage::ClaudeUsageParser::new(),
            permission_exempt_tools: tool_set(&["Task", "Agent", "AskUserQuestion"]),
            subagent_tools: tool_set(&CLAUDE_SUBAGENT_TOOLS),
            reading_tools: tool_set(&CLAUDE_READING_TOOLS),
            // 常數正規式，編譯失敗只會是程式寫錯（單元測試會先爆）。
            small_context_models: Regex::new(CLAUDE_SMALL_CONTEXT_MODEL_PATTERN).expect("常數正規式"),
        }
    }

    /// Claude 放某個工作資料夾的 session 的位置：先找完全相同的資料夾名，再不分大小寫找（Windows 的磁碟代號大小寫
    /// 可能不同），都沒有就回預期的路徑（呼叫端接受不存在的資料夾）。
    fn session_dir_of(&self, workspace: &Path) -> PathBuf {
        let dir_name = normalize_project_path(&workspace.to_string_lossy());
        let projects = self.paths.claude_projects_dir();
        let exact = projects.join(&dir_name);
        if exact.exists() {
            return exact;
        }
        let lower = dir_name.to_lowercase();
        std::fs::read_dir(&projects)
            .ok()
            .and_then(|entries| {
                entries
                    .filter_map(Result::ok)
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .find(|name| name.to_lowercase() == lower)
            })
            .map_or(exact, |name| projects.join(name))
    }
}

impl HookProvider for ClaudeProvider {
    fn id(&self) -> &str {
        CLAUDE_PROVIDER_ID
    }

    fn display_name(&self) -> &str {
        CLAUDE_DISPLAY_NAME
    }

    fn protocol_version(&self) -> u32 {
        CLAUDE_PROTOCOL_VERSION
    }

    fn normalize_hook_event(&self, raw: &Map<String, Value>) -> Option<NormalizedHookEvent> {
        normalize_claude_hook_event(raw, now_ms())
    }

    fn consent_disclosure(&self) -> ConsentDisclosure {
        ConsentDisclosure {
            headline: consent_copy::CONSENT_INSTALL_HEADLINE.to_owned(),
            disclosure: consent_copy::consent_disclosure(),
        }
    }

    fn format_tool_status(&self, tool_name: &str, input: Option<&Value>) -> String {
        format_tool_status(tool_name, input)
    }

    fn permission_exempt_tools(&self) -> &BTreeSet<String> {
        &self.permission_exempt_tools
    }

    fn subagent_tool_names(&self) -> &BTreeSet<String> {
        &self.subagent_tools
    }

    fn reading_tools(&self) -> &BTreeSet<String> {
        &self.reading_tools
    }

    fn subagent_tool_names_in_order(&self) -> Vec<String> {
        CLAUDE_SUBAGENT_TOOLS.iter().map(|name| (*name).to_owned()).collect()
    }

    fn reading_tools_in_order(&self) -> Vec<String> {
        CLAUDE_READING_TOOLS.iter().map(|name| (*name).to_owned()).collect()
    }

    /// Claude 每筆 assistant 紀錄都寫模型 id 但不寫上限，所以這張表決定量表的分母；認不得的回 None，
    /// 讓執行端保留原本的估計，而不是重新猜一個。
    fn context_window_for_model(&self, model: Option<&str>) -> Option<u64> {
        let model = model.filter(|m| !m.is_empty() && *m != SYNTHETIC_MODEL)?;
        Some(if self.small_context_models.is_match(model) { CLAUDE_SMALL_CONTEXT_WINDOW } else { CLAUDE_LARGE_CONTEXT_WINDOW })
    }

    /// CLI 用解析過符號連結的路徑命名資料夾（不管 PWD），所以經由連結進來的工作區，session 在解析後的路徑底下：
    /// 那個排第一，原本的路徑排第二。
    fn session_dirs(&self, workspace: &Path) -> Vec<PathBuf> {
        let resolved = resolved_workspace(workspace);
        let first = self.session_dir_of(resolved.as_deref().unwrap_or(workspace));
        let second = resolved.map(|_| self.session_dir_of(workspace)).filter(|dir| *dir != first);
        std::iter::once(first).chain(second).collect()
    }

    fn all_session_roots(&self) -> Vec<PathBuf> {
        vec![self.paths.claude_projects_dir()]
    }

    fn live_sessions(&self) -> Option<Vec<LiveSession>> {
        live_sessions::read_live_sessions(&self.paths)
    }

    /// 接續的 session 保留 id、接在原本的對話紀錄後面。
    fn build_launch_command(&self, request: &LaunchRequest<'_>) -> LaunchCommand {
        let session_flag = if request.options.resume { "--resume" } else { "--session-id" };
        let bypass = request.options.bypass_permissions.then(|| "--dangerously-skip-permissions".to_owned());
        LaunchCommand {
            command: "claude".to_owned(),
            args: [session_flag.to_owned(), request.session_id.to_owned()].into_iter().chain(bypass).collect(),
            env: vec![("PWD".to_owned(), request.cwd.to_string_lossy().into_owned())],
        }
    }

    fn is_inherited_session_env(&self, name: &str) -> bool {
        session_env::is_inherited_claude_session_env(name)
    }

    fn conversation_title(&self, transcript: &Path) -> Option<String> {
        title::conversation_title(transcript)
    }

    fn usage_report_parser(&self) -> Option<&dyn UsageReportParser> {
        Some(&self.usage)
    }

    fn team(&self) -> Option<&dyn TeamProvider> {
        Some(&self.team)
    }
}

#[cfg(test)]
mod tests;
