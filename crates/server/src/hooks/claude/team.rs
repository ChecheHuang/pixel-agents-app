//! Agent Teams：`claude/claudeTeamProvider.ts`（`claudeTeamProvider`），實作 `core::provider::TeamProvider`。
//! 會讀 `~/.claude/teams/<team>/config.json` 與 lead 對話紀錄旁的 sidecar（`<sessionId>/subagents/*.meta.json`）。
//! 讀檔的方法只在 World 執行緒或 spawn_blocking 裡呼叫。

use std::collections::{BTreeSet, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

use regex::Regex;
use serde_json::{Map, Value};

use super::constants::CLAUDE_SUBAGENT_TOOLS;
use super::CLAUDE_PROVIDER_ID;
use crate::core::paths::AppPaths;
use crate::core::provider::{
    BackgroundAgentLaunch, DiscoverTeammatesRequest, RecordTeamMetadata, SpawnNotice, SpawnNotices, TeamMetadata, TeamProvider,
    TeammateSpawn, TeammateTranscript, ToolCallQuery, ToolResultQuery,
};

/// 正規式是常數；編譯失敗只會是程式寫錯，第一次用到就會在測試裡爆出來。
fn constant_regex(pattern: &str) -> Regex {
    Regex::new(pattern).expect("常數正規式")
}

/// spawn 的 tool_result 會有一行 `agent_id: <名字>@<團隊>`；新版 harness 每個 Agent spawn 都在背景跑，
/// 這行是 lead 這邊唯一能看出（隱含）團隊的地方。
static AGENT_ID_RESULT: LazyLock<Regex> = LazyLock::new(|| constant_regex(r"agent_id:\s*([^\s@]+)@(\S+)"));
/// 背景 spawn 的 tool_result 開頭，後面用 `agentId: <id>` 點名。
const ASYNC_LAUNCH_PREFIX: &str = "Async agent launched successfully.";
/// `\b` 用 ASCII 版（JS 的 `\b` 只認 ASCII 字元）。
static ASYNC_LAUNCH_AGENT_ID: LazyLock<Regex> = LazyLock::new(|| constant_regex(r"(?-u:\b)agentId: ([A-Za-z0-9_-]+)"));
/// 對停下來的 agent SendMessage 會讓它復活，結果會寫 `"resumedAgentId":"…"`；對還在跑的不會。
const REVIVE_TOOL: &str = "SendMessage";
static RESUMED_AGENT_ID: LazyLock<Regex> = LazyLock::new(|| constant_regex(r#""resumedAgentId"\s*:\s*"([A-Za-z0-9_-]+)""#));
/// 背景 agent 停下來等自己的背景工作時，會收到長得像完成的通知（Claude Code 2.1.309）；只有這兩句能分辨。
static INTERIM_NOTICE_SUMMARY: LazyLock<Regex> =
    LazyLock::new(|| constant_regex(r"<summary>[^<]*is waiting on its own background work\s*</summary>"));
static INTERIM_NOTICE_NOTE: LazyLock<Regex> =
    LazyLock::new(|| constant_regex(r"<note>[^<]*(?-u:\b)may be interim(?-u:\b)[^<]*</note>"));
static TOOL_USE_ID_TAG: LazyLock<Regex> = LazyLock::new(|| constant_regex(r"<tool-use-id>(.*?)</tool-use-id>"));
static TASK_ID_TAG: LazyLock<Regex> = LazyLock::new(|| constant_regex(r"<task-id>(.*?)</task-id>"));
/// sidecar 型 spawn 的對話紀錄以 agent id 命名。
static AGENT_TRANSCRIPT_NAME: LazyLock<Regex> = LazyLock::new(|| constant_regex(r"^agent-([A-Za-z0-9_-]+)\.jsonl$"));
/// session 對話紀錄的檔名 `<uuid>.jsonl`；專案資料夾裡其他東西（sidecar、編輯器暫存）不是隊友候選。
static SESSION_FILE: LazyLock<Regex> =
    LazyLock::new(|| constant_regex(r"(?i)^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\.jsonl$"));

/// 讀對話紀錄開頭多少位元組找團隊標記（新版會先寫幾筆沒有標記的設定紀錄）。
const TEAM_METADATA_SCAN_BYTES: u64 = 16_384;
const JSONL_SUFFIX: &str = ".jsonl";
const SIDECAR_SUFFIX: &str = ".meta.json";

/// sidecar 的內容：`agentType` 必填，其他有才有。
struct SidecarMeta {
    agent_type: String,
    tool_use_id: Option<String>,
    description: Option<String>,
    name: Option<String>,
}

fn string_field(object: &Map<String, Value>, key: &str) -> Option<String> {
    object.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn sidecar_path(jsonl_path: &Path) -> PathBuf {
    let text = jsonl_path.to_string_lossy();
    PathBuf::from(text.strip_suffix(JSONL_SUFFIX).map_or_else(|| text.to_string(), |stem| format!("{stem}{SIDECAR_SUFFIX}")))
}

fn parse_sidecar_meta(jsonl_path: &Path) -> Option<SidecarMeta> {
    let text = std::fs::read_to_string(sidecar_path(jsonl_path)).ok()?;
    let data: Value = serde_json::from_str(&text).ok()?;
    let data = data.as_object()?;
    Some(SidecarMeta {
        agent_type: string_field(data, "agentType")?,
        tool_use_id: string_field(data, "toolUseId"),
        description: string_field(data, "description"),
        name: string_field(data, "name"),
    })
}

/// tool_result 內容（字串或 content block 陣列）裡的文字。
fn tool_result_texts(content: &Value) -> Vec<&str> {
    match content {
        Value::String(text) => vec![text.as_str()],
        Value::Array(items) => items.iter().filter_map(|item| item.get("text").and_then(Value::as_str)).collect(),
        _ => Vec::new(),
    }
}

fn first_capture(texts: &[&str], pattern: &Regex) -> Option<String> {
    texts.iter().find_map(|text| pattern.captures(text).map(|c| c[1].to_owned()))
}

fn captures_of(pattern: &Regex, text: &str) -> Vec<String> {
    pattern.captures_iter(text).map(|c| c[1].to_owned()).collect()
}

/// 對話紀錄的團隊標記。
enum TeamTags {
    Found(TeamMetadata),
    /// 對話紀錄（user／assistant）出現了但沒有標記：這份紀錄永遠不會有。
    Never,
    /// 目前只有設定紀錄（或讀不到）：之後再看。
    Unknown,
}

fn read_team_tags(jsonl_path: &Path) -> TeamTags {
    let mut bytes = Vec::new();
    let read = File::open(jsonl_path).and_then(|file| file.take(TEAM_METADATA_SCAN_BYTES).read_to_end(&mut bytes));
    if read.is_err() {
        return TeamTags::Unknown;
    }
    String::from_utf8_lossy(&bytes)
        .split('\n')
        .filter(|line| !line.trim().is_empty())
        // 最後一行可能寫到一半：解析失敗就略過。不是物件的行（TS 讀 null 的欄位會丟例外）也略過。
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter_map(|record| record.as_object().cloned())
        .find_map(|record| {
            if let Some(team_name) = string_field(&record, "teamName") {
                return Some(TeamTags::Found(TeamMetadata { team_name, agent_name: string_field(&record, "agentName") }));
            }
            matches!(record.get("type").and_then(Value::as_str), Some("user" | "assistant")).then_some(TeamTags::Never)
        })
        .unwrap_or(TeamTags::Unknown)
}

fn sorted_dir_names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|entries| entries.filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect())
        .unwrap_or_default();
    // readdir 順序不保證；排序讓結果穩定。
    names.sort();
    names
}

pub struct ClaudeTeamProvider {
    paths: Arc<AppPaths>,
    teammate_spawn_tools: BTreeSet<String>,
    within_turn_subagent_tools: BTreeSet<String>,
    /// 確定沒有團隊標記的對話紀錄（第一筆對話紀錄沒有標記）：之後的掃描不再讀。
    /// 只有設定紀錄的不記（標記之後才會寫進來）。
    confirmed_non_team_files: Mutex<HashSet<PathBuf>>,
}

impl ClaudeTeamProvider {
    pub fn new(paths: Arc<AppPaths>) -> Self {
        Self {
            paths,
            teammate_spawn_tools: ["Agent".to_owned()].into_iter().collect(),
            within_turn_subagent_tools: ["Task".to_owned()].into_iter().collect(),
            confirmed_non_team_files: Mutex::new(HashSet::new()),
        }
    }

    /// 舊式：`<projectDir>/<leadSessionId>/subagents/` 底下有 sidecar 的對話紀錄。
    fn sidecar_teammates(request: &DiscoverTeammatesRequest<'_>) -> Vec<TeammateTranscript> {
        let dir = request.project_dir.join(request.lead_session_id).join("subagents");
        sorted_dir_names(&dir)
            .into_iter()
            .filter(|entry| entry.ends_with(JSONL_SUFFIX))
            .filter_map(|entry| {
                let jsonl_path = dir.join(&entry);
                let meta = parse_sidecar_meta(&jsonl_path)?;
                Some(TeammateTranscript {
                    jsonl_path,
                    teammate_name: meta.agent_type,
                    session_id: None,
                    tool_use_id: meta.tool_use_id,
                    task_id: AGENT_TRANSCRIPT_NAME.captures(&entry).map(|c| c[1].to_owned()),
                    description: meta.description,
                    name: meta.name,
                })
            })
            .collect()
    }

    /// 新式（隱含團隊）：隊友是同一個專案資料夾裡獨立的頂層 session，每筆對話紀錄都標了 teamName／agentName。
    fn tagged_teammates(&self, request: &DiscoverTeammatesRequest<'_>, team_name: &str) -> Vec<TeammateTranscript> {
        let lead_file = request.project_dir.join(format!("{}{JSONL_SUFFIX}", request.lead_session_id));
        sorted_dir_names(request.project_dir)
            .into_iter()
            .filter(|entry| SESSION_FILE.is_match(entry))
            .filter_map(|entry| {
                let jsonl_path = request.project_dir.join(&entry);
                if jsonl_path == lead_file || self.is_confirmed_non_team(&jsonl_path) {
                    return None;
                }
                let meta = match read_team_tags(&jsonl_path) {
                    TeamTags::Found(meta) => meta,
                    TeamTags::Never => {
                        self.confirm_non_team(jsonl_path);
                        return None;
                    }
                    TeamTags::Unknown => return None,
                };
                let agent_name = meta.agent_name.filter(|name| !name.is_empty() && meta.team_name == team_name)?;
                Some(TeammateTranscript {
                    jsonl_path,
                    teammate_name: agent_name,
                    session_id: Some(entry[..entry.len() - JSONL_SUFFIX.len()].to_owned()),
                    ..TeammateTranscript::default()
                })
            })
            .collect()
    }

    fn is_confirmed_non_team(&self, path: &Path) -> bool {
        // 鎖中毒只代表別的執行緒在持鎖時 panic；集合本身仍然一致（只有 insert／contains）。
        self.confirmed_non_team_files.lock().unwrap_or_else(PoisonError::into_inner).contains(path)
    }

    fn confirm_non_team(&self, path: PathBuf) {
        self.confirmed_non_team_files.lock().unwrap_or_else(PoisonError::into_inner).insert(path);
    }
}

impl TeamProvider for ClaudeTeamProvider {
    fn provider_id(&self) -> &str {
        CLAUDE_PROVIDER_ID
    }

    fn teammate_spawn_tools(&self) -> &BTreeSet<String> {
        &self.teammate_spawn_tools
    }

    fn within_turn_subagent_tools(&self) -> &BTreeSet<String> {
        &self.within_turn_subagent_tools
    }

    /// Agent 只有 `run_in_background: true` 才是常駐隊友；沒有的話跟 Task 一樣是回合內的子 agent。
    fn is_teammate_spawn_call(&self, call: &ToolCallQuery<'_>) -> bool {
        call.tool_name == "Agent" && call.input.get("run_in_background") == Some(&Value::Bool(true))
    }

    fn extract_teammate_name_from_event(&self, event: &Map<String, Value>) -> Option<String> {
        string_field(event, "teammate_name").or_else(|| string_field(event, "agent_type"))
    }

    fn discover_teammates(&self, request: &DiscoverTeammatesRequest<'_>) -> Vec<TeammateTranscript> {
        let old_style = Self::sidecar_teammates(request);
        let new_style = request.team_name.map(|team| self.tagged_teammates(request, team)).unwrap_or_default();
        old_style.into_iter().chain(new_style).collect()
    }

    fn extract_teammate_spawn_from_tool_result(&self, result: &ToolResultQuery<'_>) -> Option<TeammateSpawn> {
        if !self.teammate_spawn_tools.contains(result.tool_name) {
            return None;
        }
        let text = tool_result_texts(result.result_content).join("\n");
        let captures = AGENT_ID_RESULT.captures(&text)?;
        Some(TeammateSpawn { teammate_name: captures[1].to_owned(), team_name: captures[2].to_owned() })
    }

    fn extract_background_agent_from_tool_result(&self, result: &ToolResultQuery<'_>) -> Option<BackgroundAgentLaunch> {
        let texts = tool_result_texts(result.result_content);
        if CLAUDE_SUBAGENT_TOOLS.contains(&result.tool_name) {
            return texts
                .iter()
                .any(|text| text.starts_with(ASYNC_LAUNCH_PREFIX))
                .then(|| BackgroundAgentLaunch { task_id: first_capture(&texts, &ASYNC_LAUNCH_AGENT_ID) });
        }
        if result.tool_name == REVIVE_TOOL {
            return first_capture(&texts, &RESUMED_AGENT_ID).map(|task_id| BackgroundAgentLaunch { task_id: Some(task_id) });
        }
        None
    }

    /// 背景 agent 的完成通知是 lead 對話紀錄上的 `enqueue` queue-operation，內容是一或多個 `<task-notification>`，
    /// 用 `<tool-use-id>`（spawn 的）或 `<task-id>`（agent 的）點名；當掉的通知會列好幾個 task id。
    fn read_spawn_notices(&self, record: &Map<String, Value>) -> Option<SpawnNotices> {
        let is_enqueue = record.get("type").and_then(Value::as_str) == Some("queue-operation")
            && record.get("operation").and_then(Value::as_str) == Some("enqueue");
        if !is_enqueue {
            return None;
        }
        let content = record.get("content")?.as_str()?;
        let notices = content
            .split("<task-notification>")
            .map(|notice| SpawnNotice {
                tool_ids: captures_of(&TOOL_USE_ID_TAG, notice),
                task_ids: captures_of(&TASK_ID_TAG, notice),
                interim: INTERIM_NOTICE_SUMMARY.is_match(notice) || INTERIM_NOTICE_NOTE.is_match(notice),
            })
            .filter(|notice| !notice.tool_ids.is_empty() || !notice.task_ids.is_empty())
            .collect();
        let at = record
            .get("timestamp")
            .and_then(Value::as_str)
            .and_then(crate::hooks::iso_time::parse_iso)
            .and_then(|ms| u64::try_from(ms).ok());
        Some(SpawnNotices { notices, at })
    }

    fn tool_result_ids(&self, record: &Map<String, Value>) -> Vec<String> {
        record
            .get("message")
            .and_then(|m| m.get("content"))
            .and_then(Value::as_array)
            .map(|blocks| {
                blocks
                    .iter()
                    .filter(|b| b.get("type").and_then(Value::as_str) == Some("tool_result"))
                    .filter_map(|b| b.get("tool_use_id").and_then(Value::as_str).map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// 有名字的 spawn 會成為隊友，除非明說在前景跑（那就是回合內的工作，不管有沒有名字都是子 agent）。
    fn names_teammate(&self, call: &ToolCallQuery<'_>) -> bool {
        call.input.get("name").and_then(Value::as_str).is_some_and(|name| !name.is_empty())
            && call.input.get("run_in_background") != Some(&Value::Bool(false))
    }

    fn team_metadata_for_session(&self, jsonl_path: &Path) -> Option<TeamMetadata> {
        match read_team_tags(jsonl_path) {
            TeamTags::Found(meta) => Some(meta),
            TeamTags::Never | TeamTags::Unknown => None,
        }
    }

    fn team_metadata_from_record(&self, record: &Map<String, Value>) -> Option<RecordTeamMetadata> {
        let team_name = string_field(record, "teamName")?;
        Some(RecordTeamMetadata { team_name: Some(team_name), agent_name: string_field(record, "agentName") })
    }

    /// `isActive: false`＝CLI 標記這個一次性隊友已結束（新版會留在清單裡）；沒有這個欄位＝還在（舊版不寫）。
    fn team_members(&self, team_name: &str) -> Option<BTreeSet<String>> {
        let config = self.paths.claude_dir().join("teams").join(team_name).join("config.json");
        let data: Value = serde_json::from_str(&std::fs::read_to_string(config).ok()?).ok()?;
        let members = data.get("members")?.as_array()?;
        Some(
            members
                .iter()
                .filter(|m| m.get("isActive") != Some(&Value::Bool(false)))
                .filter_map(|m| m.get("name").and_then(Value::as_str).map(str::to_owned))
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests;
