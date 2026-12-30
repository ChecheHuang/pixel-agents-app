//! 對話紀錄一行 → 狀態變化與廣播：`transcriptParser.ts`（731 行）。
//!
//! 主 store 與影子 store（子 agent）都用同一個解析器，所以收 [`StoreLocator`]（見 `core::timers`）。
//! TS 的模組層級 callback（背景 agent 偵測到／完成、換團隊）改成直接呼叫 [`super::runtime`] 的函式；
//! 對影子 store 的 agent（id ≥ 1_000_000）呼叫時，那些函式在主 store 找不到人，自然什麼都不做（TS 也是靠這個）。
//!
//! TS 在處理一行的中途呼叫 callback（例如背景 agent 啟動後立刻掃 sidecar），這裡照同樣的順序做：每個需要動到
//! World 其他部分的步驟都先放掉對 agent 的借用，呼叫完再重新取回 agent。

use serde_json::{Map, Value};

use crate::core::agent::{AgentState, UsageLimitHit};
use crate::core::constants::{TEXT_IDLE_DELAY_MS, TOOL_DONE_DELAY_MS};
use crate::core::messages::{AgentActivityStatus, AgentId, ServerMessage};
use crate::core::provider::{HookProvider, SpawnNotices, ToolCallQuery, ToolResultQuery};
use crate::core::store::{Agents, Broadcaster};
use crate::core::team::{has_inline_teammates, has_promoted_background_agent};
use crate::core::timers::{
    cancel_permission_timer, cancel_waiting_timer, clear_agent_activity, start_permission_timer, start_waiting_timer,
    StoreLocator, TimerTarget, WaitingTimerRequest,
};
use crate::core::world::World;

use super::context_usage::{update_context_usage, UpdateContext};
use super::runtime;
use super::spawns::{launch_spawn, notice_order, read_completion_notices, CompletionNotices, LaunchSpawn};

/// 子 agent 的子工具結束後晚一點才送 done（TS 寫死 300，跟 `TOOL_DONE_DELAY_MS` 同一個理由：
/// 太快送出會被 React 的批次更新吃掉，看不到那一下的動作）。
const SUBAGENT_TOOL_DONE_DELAY_MS: u64 = TOOL_DONE_DELAY_MS;

/// 設了這個環境變數才把每個工具呼叫與不認得的紀錄類型寫進 log。
const TRANSCRIPT_LOG_ENV: &str = "PIXEL_AGENTS_LOG_TRANSCRIPT";

/// 預設不寫：這些佔掉 log 的九成、把真正的錯誤擠掉，工具狀態還帶著指令開頭，而 log 會被「複製診斷資訊」貼給別人。
fn logs_transcript() -> bool {
    static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var_os(TRANSCRIPT_LOG_ENV).is_some())
}

/// 認得但刻意不處理的紀錄類型（第一次看到不記 log）。
const KNOWN_SKIPPABLE_TYPES: [&str; 3] = ["file-history-snapshot", "system", "queue-operation"];

/// 已完成的工具是不是「產生子 agent」的工具：TS 這裡寫死名字，不問提供者（hooks 開著時也要送 done）。
const AGENT_SPAWN_TOOL_NAMES: [&str; 2] = ["Task", "Agent"];

#[derive(Clone, Copy)]
pub struct TranscriptLine<'a> {
    pub agent_id: AgentId,
    /// 一整行（不含換行），已解碼成 UTF-8。
    pub line: &'a str,
    pub locate: StoreLocator,
}

/// 這一行要操作的 agent 與 store。
#[derive(Clone, Copy)]
struct Ctx {
    agent_id: AgentId,
    locate: StoreLocator,
}

impl Ctx {
    fn target(self) -> TimerTarget {
        TimerTarget { agent_id: self.agent_id, locate: self.locate }
    }

    /// 借出 agent、整個清單（唯讀用途另外取）與廣播器；agent 不在了回 None。
    fn with<R>(self, world: &mut World, f: impl FnOnce(&mut AgentState, &Broadcaster) -> R) -> Option<R> {
        let (store, _) = (self.locate)(world);
        let (agents, bus) = store.parts_mut();
        agents.get_mut(self.agent_id).map(|agent| f(agent, bus))
    }

    fn with_all<R>(self, world: &mut World, f: impl FnOnce(&mut Agents, &Broadcaster) -> R) -> R {
        let (store, _) = (self.locate)(world);
        let (agents, bus) = store.parts_mut();
        f(agents, bus)
    }

    fn broadcast_later(self, world: &mut World, message: ServerMessage) {
        let locate = self.locate;
        world.scheduler.after(TOOL_DONE_DELAY_MS, move |world| {
            let (store, _) = locate(world);
            store.broadcast(message);
        });
    }
}

/// 處理一行：工具開始／結束（`TOOL_DONE_DELAY_MS` 後才送 done）、回合結束（`turn_duration`）、等待計時器
/// （hook 沒送過才用，`TEXT_IDLE_DELAY_MS`）、允許計時器、子 agent 進度、背景 agent 的啟動與完成通知、
/// 團隊資訊、context 用量。格式不對的行直接忽略（TS 的 catch）。
pub fn process_transcript_line(world: &mut World, line: TranscriptLine<'_>) {
    let ctx = Ctx { agent_id: line.agent_id, locate: line.locate };
    let now = world.scheduler.now_ms();
    let found = ctx.with(world, |agent, _| {
        agent.last_data_at = now;
        agent.lines_processed += 1;
    });
    if found.is_none() {
        return;
    }
    let Ok(Value::Object(record)) = serde_json::from_str::<Value>(line.line) else { return };
    let provider = world.provider.clone();
    let provider = provider.as_ref();
    let spawn_notices = provider.team().and_then(|team| team.read_spawn_notices(&record));

    apply_team_metadata(world, ctx, &record, provider);
    let record_value = Value::Object(record);
    ctx.with(world, |agent, bus| {
        if let Some((tokens, max)) = update_context_usage(UpdateContext { agent, record: &record_value, provider }) {
            bus.broadcast(context_message(ctx.agent_id, tokens, max));
        }
    });
    let Value::Object(record) = record_value else { return };

    let record_type = record.get("type").and_then(Value::as_str).unwrap_or("");
    let content = non_null(record.get("message").and_then(|m| m.get("content"))).or_else(|| non_null(record.get("content")));

    if let Some(limit) = usage_limit_of(&record).filter(|limit| limit.resets_at.is_none_or(|at| at * MS_PER_SEC > now)) {
        return mark_usage_limited(world, ctx, limit);
    }

    match (record_type, content) {
        ("assistant", Some(Value::Array(blocks))) => process_assistant_blocks(world, ctx, blocks, provider),
        ("assistant", Some(Value::String(_))) => {
            let text_idle = ctx.with(world, |agent, _| !agent.had_tools_in_turn && !agent.hook_delivered);
            if text_idle == Some(true) {
                start_waiting_timer(world, WaitingTimerRequest { target: ctx.target(), delay_ms: TEXT_IDLE_DELAY_MS });
            }
        }
        ("assistant", None) => {
            let keys: Vec<&str> = record.keys().map(String::as_str).collect();
            eprintln!("[Pixel Agents] Agent {}: assistant record has no content. Keys: {}", ctx.agent_id, keys.join(", "));
        }
        ("progress", _) => process_progress_record(world, ctx, &record, provider),
        ("user", content) => process_user_record(world, UserRecord { ctx, record: &record, content, provider }),
        _ if spawn_notices.is_some() => {
            if let Some(notices) = spawn_notices {
                apply_spawn_notices(world, ctx, &notices);
            }
        }
        ("system", _) if record.get("subtype").and_then(Value::as_str) == Some("turn_duration") => {
            process_turn_end(world, TurnEnd { ctx, provider, is_interrupted: false })
        }
        (record_type, _) => note_unknown_type(world, ctx, record_type, &record),
    }
}

const MS_PER_SEC: u64 = 1000;

/// 這筆紀錄是不是「撞到方案的用量上限」（Claude Code 自己寫的一則錯誤回覆，帶結構化的重置時間）。純計算。
/// 只認這個代碼：同樣是 429 的短暫限流不是用量用完。
fn usage_limit_of(record: &Map<String, Value>) -> Option<UsageLimitHit> {
    (record.get("apiError").and_then(Value::as_str) == Some("usage_limit_reached"))
        .then(|| UsageLimitHit { resets_at: record.get("quotaLimits").and_then(|quota| quota.get("resetsAt")).and_then(Value::as_u64) })
}

/// 標成「等額度重置」。送 idle 而不是 waiting：waiting 會觸發完成的提示音、手機通知與 agent 接力。
/// 時間到了 Claude Code 會自己接續（新的一輪會清掉這個狀態）；使用者取消等待的話沒有人會說，所以自己排計時器清掉。
fn mark_usage_limited(world: &mut World, ctx: Ctx, limit: UsageLimitHit) {
    cancel_waiting_timer(world, ctx.target());
    ctx.with(world, |agent, bus| {
        agent.usage_limit = Some(limit);
        agent.turn_active = false;
        bus.broadcast(ServerMessage::AgentStatus { id: ctx.agent_id, status: AgentActivityStatus::Idle, awaiting_input: None });
        bus.broadcast(ServerMessage::AgentUsageLimited { id: ctx.agent_id, resets_at: limit.resets_at });
    });
    let Some(resets_at) = limit.resets_at else { return };
    let wait_ms = (resets_at * MS_PER_SEC).saturating_sub(world.scheduler.now_ms());
    world.scheduler.after(wait_ms, move |world: &mut World| {
        ctx.with(world, |agent, bus| {
            if agent.usage_limit != Some(limit) {
                return;
            }
            agent.usage_limit = None;
            bus.broadcast(ServerMessage::AgentStatus { id: ctx.agent_id, status: AgentActivityStatus::Idle, awaiting_input: None });
        });
    });
}

/// TS 的 `a ?? b`：null 與不存在都算沒有。
fn non_null(value: Option<&Value>) -> Option<&Value> {
    value.filter(|v| !v.is_null())
}

fn context_message(id: AgentId, context_tokens: u64, max_context_tokens: u64) -> ServerMessage {
    ServerMessage::AgentContextUsage { id, context_tokens, max_context_tokens }
}

fn team_info(id: AgentId, agent: &AgentState) -> ServerMessage {
    ServerMessage::AgentTeamInfo {
        id,
        team_name: agent.team_name.clone(),
        agent_name: agent.agent_name.clone(),
        is_team_lead: agent.is_team_lead,
        lead_agent_id: agent.lead_agent_id,
        team_uses_tmux: None,
    }
}

fn with_tmux(message: ServerMessage) -> ServerMessage {
    match message {
        ServerMessage::AgentTeamInfo { id, team_name, agent_name, is_team_lead, lead_agent_id, .. } => {
            ServerMessage::AgentTeamInfo { id, team_name, agent_name, is_team_lead, lead_agent_id, team_uses_tmux: Some(true) }
        }
        other => other,
    }
}

fn is_subagent_tool(provider: &dyn HookProvider, tool_name: Option<&str>) -> bool {
    tool_name.is_some_and(|name| !name.is_empty() && provider.subagent_tool_names().contains(name))
}

fn exempt(provider: &dyn HookProvider, tool_name: &str) -> bool {
    provider.permission_exempt_tools().contains(tool_name)
}

/// 紀錄本身帶的團隊標籤（Claude：record.teamName＋agentName）。跟目前的 teamName 不同才更新。
fn apply_team_metadata(world: &mut World, ctx: Ctx, record: &Map<String, Value>, provider: &dyn HookProvider) {
    let Some(meta) = provider.team().and_then(|team| team.team_metadata_from_record(record)) else { return };
    let Some(team_name) = meta.team_name.filter(|name| !name.is_empty()) else { return };
    ctx.with_all(world, |agents, bus| {
        let Some(agent) = agents.get_mut(ctx.agent_id) else { return };
        if agent.team_name.as_deref() == Some(team_name.as_str()) {
            return;
        }
        agent.team_name = Some(team_name.clone());
        agent.team_name_from_tags = true;
        agent.agent_name = meta.agent_name.clone();
        agent.is_team_lead = None;
        agent.lead_agent_id = None;
        eprintln!(
            "[Pixel Agents] Agent {} team metadata: team={}, role={}",
            ctx.agent_id,
            team_name,
            meta.agent_name.as_deref().unwrap_or("lead")
        );
        link_teammates(agents, &team_name);
        if let Some(agent) = agents.get(ctx.agent_id) {
            bus.broadcast(team_info(ctx.agent_id, agent));
        }
    });
}

/// 同一個團隊裡找出 lead（沒有 agentName 的；沒有的話已標成 lead 的），其他人指向它。
/// 只有隊友被追蹤（真的 lead 還沒出現）時什麼都不做，免得把隊友標成 LEAD。
pub(crate) fn link_teammates(agents: &mut Agents, team_name: &str) {
    let members: Vec<(AgentId, bool, bool)> = agents
        .iter()
        .filter(|(_, a)| a.team_name.as_deref() == Some(team_name))
        .map(|(id, a)| (id, a.agent_name.as_deref().is_some_and(|n| !n.is_empty()), a.is_team_lead == Some(true)))
        .collect();
    let lead = members
        .iter()
        .find(|(_, named, _)| !named)
        .or_else(|| members.iter().find(|(_, _, is_lead)| *is_lead))
        .map(|(id, _, _)| *id);
    let Some(lead) = lead else { return };
    members.iter().for_each(|(id, _, _)| {
        if let Some(agent) = agents.get_mut(*id) {
            let is_lead = *id == lead;
            agent.is_team_lead = Some(is_lead);
            agent.lead_agent_id = (!is_lead).then_some(lead);
        }
    });
}

fn process_assistant_blocks(world: &mut World, ctx: Ctx, blocks: &[Value], provider: &dyn HookProvider) {
    let has_tool_use = blocks.iter().any(|b| block_type(b) == Some("tool_use"));
    if !has_tool_use {
        let has_text = blocks.iter().any(|b| block_type(b) == Some("text"));
        let text_idle = ctx.with(world, |agent, _| has_text && !agent.had_tools_in_turn && !agent.hook_delivered);
        if text_idle == Some(true) {
            start_waiting_timer(world, WaitingTimerRequest { target: ctx.target(), delay_ms: TEXT_IDLE_DELAY_MS });
        }
        return;
    }
    cancel_waiting_timer(world, ctx.target());
    let start_permission = ctx.with_all(world, |agents, bus| {
        let Some(agent) = agents.get_mut(ctx.agent_id) else { return false };
        agent.is_waiting = false;
        agent.usage_limit = None;
        agent.turn_active = true;
        agent.had_tools_in_turn = true;
        bus.broadcast(ServerMessage::AgentStatus { id: ctx.agent_id, status: AgentActivityStatus::Active, awaiting_input: None });
        let has_non_exempt = blocks
            .iter()
            .filter(|b| block_type(b) == Some("tool_use"))
            .filter_map(|b| b.get("id").and_then(Value::as_str).filter(|id| !id.is_empty()).map(|id| (id, b)))
            .fold(false, |has_non_exempt, (tool_id, block)| {
                let tool_name = block.get("name").and_then(Value::as_str).unwrap_or("");
                start_tool(StartTool { agents, bus, ctx, tool_id, tool_name, block, provider }) || has_non_exempt
            });
        agents.get(ctx.agent_id).is_some_and(|a| has_non_exempt && !a.hook_delivered && a.lead_agent_id.is_none())
    });
    // 隊友不跑猜測式的允許計時器：它們的工具（WebFetch、WebSearch）本來就慢，會誤判；隊友的允許詢問由 lead 的 hook 轉來。
    if start_permission {
        start_permission_timer(world, ctx.target());
    }
}

fn block_type(block: &Value) -> Option<&str> {
    block.get("type").and_then(Value::as_str)
}

struct StartTool<'a> {
    agents: &'a mut Agents,
    bus: &'a Broadcaster,
    ctx: Ctx,
    tool_id: &'a str,
    tool_name: &'a str,
    block: &'a Value,
    provider: &'a dyn HookProvider,
}

/// 一個 tool_use：記下工具、偵測 tmux 團隊、送 agentToolStart。回傳它是不是非豁免工具。
fn start_tool(start: StartTool<'_>) -> bool {
    let StartTool { agents, bus, ctx, tool_id, tool_name, block, provider } = start;
    let empty = Map::new();
    let input_map = block.get("input").and_then(Value::as_object).unwrap_or(&empty);
    let input_value = block.get("input").filter(|v| !v.is_null()).cloned().unwrap_or_else(|| Value::Object(Map::new()));
    let status = provider.format_tool_status(tool_name, Some(&input_value));
    if logs_transcript() {
        eprintln!("[Pixel Agents] JSONL: Agent {} - tool start: {tool_id} {status}", ctx.agent_id);
    }
    let query = ToolCallQuery { tool_name, input: input_map };
    let team = provider.team();
    let use_jsonl_tool_events = {
        let hook_delivered = agents.get(ctx.agent_id).is_some_and(|a| a.hook_delivered);
        hook_delivered && has_inline_teammates(agents, ctx.agent_id)
    };
    let Some(agent) = agents.get_mut(ctx.agent_id) else { return false };
    agent.active_tool_ids.insert(tool_id.to_owned());
    agent.active_tool_statuses.insert(tool_id.to_owned(), status.clone());
    agent.active_tool_names.insert(tool_id.to_owned(), tool_name.to_owned());
    let is_non_exempt = !exempt(provider, tool_name);

    // 從產生隊友的呼叫判斷 tmux 還是 inline 團隊。
    let is_tmux_spawn = agent.team_name.as_deref().is_some_and(|n| !n.is_empty())
        && team.is_some_and(|team| team.is_teammate_spawn_call(&query))
        && agent.team_uses_tmux != Some(true);
    if is_tmux_spawn {
        mark_team_tmux(agents, bus, ctx.agent_id);
    }
    let Some(agent) = agents.get_mut(ctx.agent_id) else { return is_non_exempt };

    // hook 開著時 PreToolUse 已經送過，這裡不重複送。例外：產生子 agent 的工具一律用對話紀錄（子角色要用真的
    // tool id 建立，SubagentStop 與 subagentClear 都用真的 id），inline 隊友的工具也只有對話紀錄看得到。
    let is_subagent_spawn = is_subagent_tool(provider, Some(tool_name));
    // 帶 `name` 的 spawn 是未來的隊友：先標記，前端就不會先長出一個幾秒後被取代的子角色。
    let is_teammate_spawn = is_subagent_spawn && team.is_some_and(|team| team.names_teammate(&query));
    if is_teammate_spawn {
        agent.teammate_spawn_tool_ids.insert(tool_id.to_owned());
    }
    if !agent.hook_delivered || use_jsonl_tool_events || is_subagent_spawn {
        let run_in_background = is_subagent_spawn && input_map.get("run_in_background") == Some(&Value::Bool(true));
        bus.broadcast(ServerMessage::AgentToolStart {
            id: ctx.agent_id,
            tool_id: tool_id.to_owned(),
            status,
            tool_name: Some(tool_name.to_owned()),
            permission_active: Some(agent.permission_sent),
            run_in_background: Some(run_in_background),
            is_teammate_spawn: is_teammate_spawn.then_some(true),
        });
    }
    is_non_exempt
}

/// lead 與它的隊友都標成 tmux 團隊並各自廣播。
fn mark_team_tmux(agents: &mut Agents, bus: &Broadcaster, lead_id: AgentId) {
    let ids: Vec<AgentId> = std::iter::once(lead_id)
        .chain(agents.iter().filter(|(id, a)| *id != lead_id && a.lead_agent_id == Some(lead_id)).map(|(id, _)| id))
        .collect();
    ids.iter().for_each(|id| {
        if let Some(agent) = agents.get_mut(*id) {
            agent.team_uses_tmux = Some(true);
            bus.broadcast(with_tmux(team_info(*id, agent)));
        }
    });
}

/// 使用者按 Esc 中斷時 Claude 寫的那一則（後面可能接「 for tool use」）。
const INTERRUPTED_PREFIX: &str = "[Request interrupted by user";
/// 在 Claude Code 裡直接處理掉的指令（/model、/clear…）留下的紀錄：說明、指令名稱、輸出。會讓 Claude 做事的自訂指令
/// 是 `<command-message>` 開頭，不在這裡。
const LOCAL_COMMAND_PREFIXES: [&str; 2] = ["<command-name>", "<local-command-"];

fn user_text(content: &Value) -> Option<&str> {
    match content {
        Value::String(text) => Some(text),
        Value::Array(blocks) => blocks.iter().find_map(|b| b.get("text").and_then(Value::as_str)),
        _ => None,
    }
}

fn is_interruption(content: Option<&Value>) -> bool {
    content.and_then(user_text).is_some_and(|text| text.trim_start().starts_with(INTERRUPTED_PREFIX))
}

/// 記成 user、但不是新的一輪：本機指令與壓縮後的摘要。Claude 不會接著回答，也就不會有 Stop；當成新的一輪會一直顯示在忙。
fn starts_no_turn(record: &Map<String, Value>, content: Option<&Value>) -> bool {
    let is_local_command = content
        .and_then(user_text)
        .is_some_and(|text| LOCAL_COMMAND_PREFIXES.iter().any(|prefix| text.trim_start().starts_with(prefix)));
    is_local_command || record.get("isCompactSummary") == Some(&Value::Bool(true))
}

#[derive(Clone, Copy)]
struct UserRecord<'a> {
    ctx: Ctx,
    record: &'a Map<String, Value>,
    content: Option<&'a Value>,
    provider: &'a dyn HookProvider,
}

fn process_user_record(world: &mut World, user: UserRecord<'_>) {
    let UserRecord { ctx, record, content, provider } = user;
    if is_interruption(content) {
        return process_turn_end(world, TurnEnd { ctx, provider, is_interrupted: true });
    }
    if starts_no_turn(record, content) {
        return;
    }
    match content {
        Some(Value::Array(blocks)) if blocks.iter().any(|b| block_type(b) == Some("tool_result")) => {
            blocks
                .iter()
                .filter(|b| block_type(b) == Some("tool_result"))
                .filter_map(|b| b.get("tool_use_id").and_then(Value::as_str).filter(|id| !id.is_empty()).map(|id| (id, b)))
                .for_each(|(tool_id, block)| complete_tool(world, ctx, tool_id, block.get("content"), provider));
            // 工具都結束了：沒有 turn_duration 時，純文字閒置計時器可以當回合結束的後備。
            ctx.with(world, |agent, _| {
                if agent.active_tool_ids.is_empty() {
                    agent.had_tools_in_turn = false;
                }
            });
        }
        Some(Value::Array(_)) => new_turn(world, ctx),
        Some(Value::String(text)) if !text.trim().is_empty() => new_turn(world, ctx),
        _ => {}
    }
}

/// 使用者送出新的訊息：新的一輪開始。
fn new_turn(world: &mut World, ctx: Ctx) {
    cancel_waiting_timer(world, ctx.target());
    clear_agent_activity(world, ctx.target());
    ctx.with(world, |agent, _| {
        agent.had_tools_in_turn = false;
        // 上一輪被使用者中斷時沒有 Stop 來清：不能算到這一輪頭上
        agent.last_command_failed = false;
    });
}

/// 一個 tool_result。
fn complete_tool(world: &mut World, ctx: Ctx, tool_id: &str, result: Option<&Value>, provider: &dyn HookProvider) {
    let null = Value::Null;
    let result = result.unwrap_or(&null);
    let Some(tool_name) = ctx.with(world, |agent, _| agent.active_tool_names.get(tool_id).cloned()) else { return };
    let team = provider.team();

    // 產生隊友的結果（新版 harness：每個 Agent spawn 都是隱含團隊的背景隊友，lead 自己的紀錄沒有團隊標籤，
    // 只有這一行看得出來）：標成 lead 讓隊友探索開始，然後照一般工具結束處理。
    let teammate_spawn = tool_name.as_deref().and_then(|name| {
        team.and_then(|team| team.extract_teammate_spawn_from_tool_result(&ToolResultQuery { tool_name: name, result_content: result }))
    });
    if let Some(spawn) = &teammate_spawn {
        relatch_team(world, ctx, spawn);
    }

    // 這個工具留下一個背景 agent（spawn 的啟動，或用訊息喚回已停的 agent）：工具保持進行中，等完成通知。
    // 結果指名的 agent 已經活著就什麼都不啟動。
    let launch = match (&tool_name, &teammate_spawn) {
        (Some(name), None) => team.and_then(|team| {
            team.extract_background_agent_from_tool_result(&ToolResultQuery { tool_name: name, result_content: result })
        }),
        _ => None,
    };
    if let Some(launch) = launch {
        let launched = ctx
            .with(world, |agent, bus| {
                let task_id = launch.task_id.as_deref();
                if !launch_spawn(&mut agent.background_spawns, LaunchSpawn { tool_id, task_id }) {
                    return false;
                }
                let task = task_id.filter(|t| !t.is_empty()).map(|t| format!(" ({t})")).unwrap_or_default();
                eprintln!("[Pixel Agents] Agent {} background agent launched: {tool_id}{task}", ctx.agent_id);
                // 現在的 harness 在 tool_use 裡省略 run_in_background，原本的 agentToolStart 沒有標記；結果證明它是背景的，
                // 就重送一次有標記的，前端才會在第一次回合結束的清除之前把子角色標成背景的（否則子角色會被移除再換位置重建）。
                if let Some(status) = agent.active_tool_statuses.get(tool_id) {
                    bus.broadcast(ServerMessage::AgentToolStart {
                        id: ctx.agent_id,
                        tool_id: tool_id.to_owned(),
                        status: status.clone(),
                        tool_name: tool_name.clone(),
                        permission_active: None,
                        run_in_background: Some(true),
                        is_teammate_spawn: agent.teammate_spawn_flag(tool_id),
                    });
                }
                true
            })
            .unwrap_or(false);
        if launched {
            // 立刻分類這個 spawn（sidecar 可能還沒寫，每秒的掃描會再試）。
            runtime::on_background_agent_detected(world, ctx.agent_id);
            return;
        }
    }

    if logs_transcript() {
        eprintln!("[Pixel Agents] JSONL: Agent {} - tool done: {tool_id}", ctx.agent_id);
    }
    let spawned_subagent = is_subagent_tool(provider, tool_name.as_deref());
    if spawned_subagent {
        ctx.with(world, |agent, bus| {
            agent.active_subagent_tool_ids.shift_remove(tool_id);
            agent.active_subagent_tool_names.shift_remove(tool_id);
            bus.broadcast(ServerMessage::SubagentClear { id: ctx.agent_id, parent_tool_id: tool_id.to_owned() });
        });
        // 停止前景 spawn 的影子監看。
        notify_background_agent_completed(
            world,
            BackgroundAgentCompleted { lead_agent_id: ctx.agent_id, tool_use_id: tool_id.to_owned() },
        );
    }
    let send_done = ctx.with_all(world, |agents, _| {
        let hook_delivered = agents.get(ctx.agent_id).is_some_and(|a| a.hook_delivered);
        let use_jsonl_tool_events = hook_delivered && has_inline_teammates(agents, ctx.agent_id);
        let Some(agent) = agents.get_mut(ctx.agent_id) else { return false };
        agent.active_tool_ids.shift_remove(tool_id);
        agent.active_tool_statuses.shift_remove(tool_id);
        agent.active_tool_names.shift_remove(tool_id);
        let is_agent_tool = tool_name.as_deref().is_some_and(|name| AGENT_SPAWN_TOOL_NAMES.contains(&name));
        !hook_delivered || use_jsonl_tool_events || is_agent_tool
    });
    if send_done {
        ctx.broadcast_later(world, ServerMessage::AgentToolDone { id: ctx.agent_id, tool_id: tool_id.to_owned() });
    }
}

/// 沒有團隊標籤的 lead 以最新一次 spawn 的團隊為準（接續的 session 會有好幾代的隱含團隊），舊團隊的隊友移除。
/// 已有 lead 的 agent（隊友自己又產生有名字的 agent）不換：換了會把它從真正的 lead 底下拆走。
fn relatch_team(world: &mut World, ctx: Ctx, spawn: &crate::core::provider::TeammateSpawn) {
    let relatch = ctx.with(world, |agent, _| {
        let relatch = !agent.team_name_from_tags
            && agent.lead_agent_id.is_none()
            && agent.team_name.as_deref() != Some(spawn.team_name.as_str());
        relatch.then(|| agent.team_name.clone())
    });
    let Some(previous) = relatch.flatten() else { return };
    if let Some(previous_team) = previous.filter(|name| !name.is_empty()) {
        runtime::on_team_switch(world, runtime::TeamSwitch { lead_id: ctx.agent_id, previous_team });
    }
    ctx.with_all(world, |agents, bus| {
        let Some(agent) = agents.get_mut(ctx.agent_id) else { return };
        agent.team_name = Some(spawn.team_name.clone());
        agent.is_team_lead = Some(true);
        eprintln!(
            "[Pixel Agents] Agent {} spawned teammate \"{}\" -> lead of team {}",
            ctx.agent_id, spawn.teammate_name, spawn.team_name
        );
        link_teammates(agents, &spawn.team_name);
        if let Some(agent) = agents.get(ctx.agent_id) {
            bus.broadcast(team_info(ctx.agent_id, agent));
        }
    });
}

/// 背景 agent 的完成通知（以 spawn 的 tool id、task id 或兩者指名；當機後的通知一次列好幾個 task id）。
/// 暫停的（interim）只記下暫停時間：之後一直沒寫入就由 runtime 結束它。
fn apply_spawn_notices(world: &mut World, ctx: Ctx, notices: &SpawnNotices) {
    let now = world.scheduler.now_ms();
    let Some((ended, paused)) = ctx.with(world, |agent, _| {
        let CompletionNotices { ended, paused } = read_completion_notices(&agent.background_spawns, &notices.notices);
        (notice_order(&agent.background_spawns, &notices.notices, &ended), paused)
    }) else {
        return;
    };
    ended.iter().for_each(|tool_id| end_background_spawn(world, EndBackgroundSpawn { agent_id: ctx.agent_id, tool_id, locate: ctx.locate }));
    let paused_at = notices.at.unwrap_or(now);
    ctx.with(world, |agent, _| {
        paused.iter().for_each(|tool_id| {
            if let Some(spawn) = agent.background_spawns.get_mut(tool_id) {
                spawn.paused_at = Some(paused_at);
            }
        });
    });
}

/// 回合結束時清掉了什麼（決定要不要送 agentToolsClear 與重送背景工具）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cleared {
    /// 清掉前景工具，背景 agent 保留（要重送）。
    Foreground,
    /// 沒有背景 agent，全部清掉。
    All,
    Nothing,
}

#[derive(Clone, Copy)]
struct TurnEnd<'a> {
    ctx: Ctx,
    provider: &'a dyn HookProvider,
    /// 使用者按 Esc 中斷的：沒有 Stop hook，也不算「做完了」。
    is_interrupted: bool,
}

/// `turn_duration`：明確的回合結束。清掉前景工具（背景 agent 保留並重送），標成 waiting。
/// hook 開著時 Stop hook 已經改過狀態，這裡仍然清狀態當保險，只是不廣播。
/// 中斷則一定要廣播（沒有別人會說），送 idle：waiting 會觸發完成的提示音、手機通知與 agent 接力。
fn process_turn_end(world: &mut World, end: TurnEnd<'_>) {
    let TurnEnd { ctx, provider, is_interrupted } = end;
    cancel_waiting_timer(world, ctx.target());
    cancel_permission_timer(world, ctx.target());
    let Some((cleared, dropped_spawns)) = ctx.with(world, |agent, _| clear_turn_tools(agent, provider)) else { return };
    // 沒有 tool_result 就在回合結束被丟掉的前景 spawn：也要停它的影子監看，不然會留到 sessionEnd。
    dropped_spawns.iter().for_each(|tool_id| {
        notify_background_agent_completed(
            world,
            BackgroundAgentCompleted { lead_agent_id: ctx.agent_id, tool_use_id: tool_id.clone() },
        );
    });
    ctx.with_all(world, |agents, bus| {
        let resends =
            if cleared == Cleared::Foreground || is_interrupted { background_resends(agents, ctx.agent_id) } else { Vec::new() };
        let Some(agent) = agents.get_mut(ctx.agent_id) else { return };
        if is_interrupted || (cleared != Cleared::Nothing && !agent.hook_delivered) {
            bus.broadcast(ServerMessage::AgentToolsClear { id: ctx.agent_id });
        }
        // toolName 與 runInBackground 一定要帶，前端才認得出這是子 agent 的 spawn、把子角色長回來。
        resends.into_iter().for_each(|message| bus.broadcast(message));
        agent.is_waiting = !is_interrupted;
        agent.turn_active = false;
        agent.permission_sent = false;
        agent.had_tools_in_turn = false;
        if is_interrupted {
            agent.current_hook_tool_id = None;
            bus.broadcast(ServerMessage::AgentStatus { id: ctx.agent_id, status: AgentActivityStatus::Idle, awaiting_input: None });
        } else if !agent.hook_delivered && agent.usage_limit.is_none() {
            // turn_duration＝這一輪做完了，所以是「完成」不是「等你輸入」。
            bus.broadcast(ServerMessage::AgentStatus {
                id: ctx.agent_id,
                status: AgentActivityStatus::Waiting,
                awaiting_input: Some(false),
            });
        }
    });
}

/// 清掉回合結束時的工具狀態，回傳清了什麼與被丟掉的前景 spawn。
fn clear_turn_tools(agent: &mut AgentState, provider: &dyn HookProvider) -> (Cleared, Vec<String>) {
    if agent.active_tool_ids.len() > agent.background_spawns.len() {
        let foreground: Vec<String> =
            agent.active_tool_ids.iter().filter(|id| !agent.background_spawns.contains_key(*id)).cloned().collect();
        let dropped = foreground
            .into_iter()
            .filter_map(|tool_id| {
                agent.active_tool_ids.shift_remove(&tool_id);
                agent.active_tool_statuses.shift_remove(&tool_id);
                let name = agent.active_tool_names.shift_remove(&tool_id);
                is_subagent_tool(provider, name.as_deref()).then(|| {
                    agent.active_subagent_tool_ids.shift_remove(&tool_id);
                    agent.active_subagent_tool_names.shift_remove(&tool_id);
                    tool_id
                })
            })
            .collect();
        return (Cleared::Foreground, dropped);
    }
    if !agent.active_tool_ids.is_empty() && agent.background_spawns.is_empty() {
        agent.active_tool_ids.clear();
        agent.active_tool_statuses.clear();
        agent.active_tool_names.clear();
        agent.active_subagent_tool_ids.clear();
        agent.active_subagent_tool_names.clear();
        return (Cleared::All, Vec::new());
    }
    (Cleared::Nothing, Vec::new())
}

fn note_unknown_type(world: &mut World, ctx: Ctx, record_type: &str, record: &Map<String, Value>) {
    if record_type.is_empty() || KNOWN_SKIPPABLE_TYPES.contains(&record_type) {
        return;
    }
    ctx.with(world, |agent, _| {
        if agent.seen_unknown_record_types.insert(record_type.to_owned()) && logs_transcript() {
            let keys: Vec<&str> = record.keys().map(String::as_str).collect();
            eprintln!(
                "[Pixel Agents] JSONL: Agent {} - unrecognized record type '{record_type}'. Keys: {}",
                ctx.agent_id,
                keys.join(", ")
            );
        }
    });
}

fn process_progress_record(world: &mut World, ctx: Ctx, record: &Map<String, Value>, provider: &dyn HookProvider) {
    let Some(parent_tool_id) = record.get("parentToolUseID").and_then(Value::as_str).filter(|id| !id.is_empty()) else {
        return;
    };
    let Some(data) = record.get("data").filter(|d| d.is_object()) else { return };
    let data_type = data.get("type").and_then(Value::as_str);

    // bash_progress／mcp_progress：工具正在跑、不是卡在等允許，重新開始允許計時器。hook 開著時由 Notification 判斷。
    if matches!(data_type, Some("bash_progress" | "mcp_progress")) {
        let restart = ctx.with(world, |agent, _| {
            agent.active_tool_ids.contains(parent_tool_id) && !agent.hook_delivered && agent.lead_agent_id.is_none()
        });
        if restart == Some(true) {
            start_permission_timer(world, ctx.target());
        }
        return;
    }

    // agent_progress：父工具必須是進行中的子 agent 工具。
    let parent_name = ctx.with(world, |agent, _| agent.active_tool_names.get(parent_tool_id).cloned()).flatten();
    if !is_subagent_tool(provider, parent_name.as_deref()) {
        return;
    }
    let Some(message) = data.get("message").filter(|m| m.is_object()) else { return };
    let Some(Value::Array(content)) = message.get("message").and_then(|m| m.get("content")) else { return };
    match message.get("type").and_then(Value::as_str) {
        Some("assistant") => subagent_tools_started(world, SubagentProgress { ctx, parent_tool_id, content, provider }),
        Some("user") => subagent_tools_done(world, SubagentProgress { ctx, parent_tool_id, content, provider }),
        _ => {}
    }
}

#[derive(Clone, Copy)]
struct SubagentProgress<'a> {
    ctx: Ctx,
    parent_tool_id: &'a str,
    content: &'a [Value],
    provider: &'a dyn HookProvider,
}

fn subagent_tools_started(world: &mut World, progress: SubagentProgress<'_>) {
    let SubagentProgress { ctx, parent_tool_id, content, provider } = progress;
    let restart = ctx.with(world, |agent, bus| {
        let has_non_exempt = content
            .iter()
            .filter(|b| block_type(b) == Some("tool_use"))
            .filter_map(|b| b.get("id").and_then(Value::as_str).filter(|id| !id.is_empty()).map(|id| (id, b)))
            .fold(false, |has_non_exempt, (tool_id, block)| {
                let tool_name = block.get("name").and_then(Value::as_str).unwrap_or("");
                let input = block.get("input").filter(|v| !v.is_null()).cloned().unwrap_or_else(|| Value::Object(Map::new()));
                let status = provider.format_tool_status(tool_name, Some(&input));
                if logs_transcript() {
                    eprintln!(
                        "[Pixel Agents] Agent {} subagent tool start: {tool_id} {status} (parent: {parent_tool_id})",
                        ctx.agent_id
                    );
                }
                agent.active_subagent_tool_ids.entry(parent_tool_id.to_owned()).or_default().insert(tool_id.to_owned());
                agent
                    .active_subagent_tool_names
                    .entry(parent_tool_id.to_owned())
                    .or_default()
                    .insert(tool_id.to_owned(), tool_name.to_owned());
                bus.broadcast(ServerMessage::SubagentToolStart {
                    id: ctx.agent_id,
                    parent_tool_id: parent_tool_id.to_owned(),
                    tool_id: tool_id.to_owned(),
                    status,
                });
                !exempt(provider, tool_name) || has_non_exempt
            });
        has_non_exempt && !agent.hook_delivered
    });
    if restart == Some(true) {
        start_permission_timer(world, ctx.target());
    }
}

fn subagent_tools_done(world: &mut World, progress: SubagentProgress<'_>) {
    let SubagentProgress { ctx, parent_tool_id, content, provider } = progress;
    let done: Vec<String> = content
        .iter()
        .filter(|b| block_type(b) == Some("tool_result"))
        .filter_map(|b| b.get("tool_use_id").and_then(Value::as_str).filter(|id| !id.is_empty()).map(str::to_owned))
        .collect();
    let restart = ctx.with(world, |agent, _| {
        done.iter().for_each(|tool_id| {
            if logs_transcript() {
                eprintln!("[Pixel Agents] Agent {} subagent tool done: {tool_id} (parent: {parent_tool_id})", ctx.agent_id);
            }
            if let Some(ids) = agent.active_subagent_tool_ids.get_mut(parent_tool_id) {
                ids.shift_remove(tool_id);
            }
            if let Some(names) = agent.active_subagent_tool_names.get_mut(parent_tool_id) {
                names.shift_remove(tool_id);
            }
        });
        // 一個子 agent 結束、另一個還卡著：重新開始允許計時器。
        let still_non_exempt =
            agent.active_subagent_tool_names.values().flat_map(|names| names.values()).any(|name| !exempt(provider, name));
        still_non_exempt && !agent.hook_delivered
    });
    done.iter().for_each(|tool_id| {
        let message =
            ServerMessage::SubagentToolDone { id: ctx.agent_id, parent_tool_id: parent_tool_id.to_owned(), tool_id: tool_id.clone() };
        let locate = ctx.locate;
        world.scheduler.after(SUBAGENT_TOOL_DONE_DELAY_MS, move |world| locate(world).0.broadcast(message));
    });
    if restart == Some(true) {
        start_permission_timer(world, ctx.target());
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundAgentCompleted {
    pub lead_agent_id: AgentId,
    pub tool_use_id: String,
}

/// 一個 spawn 工具結束了：移除它升格成的隊友角色、停止它的影子監看、存檔。
/// hooks 區塊在 Stop hook 清前景工具時也會呼叫；對從沒被監看的工具呼叫是安全的（找不到就什麼都不做）。
pub fn notify_background_agent_completed(world: &mut World, completed: BackgroundAgentCompleted) {
    runtime::on_background_agent_completed(world, &completed);
}

#[derive(Clone, Copy)]
pub struct EndBackgroundSpawn<'a> {
    pub agent_id: AgentId,
    pub tool_id: &'a str,
    pub locate: StoreLocator,
}

/// lead 的背景 spawn 結束（完成通知，或暫停太久）：從 lead 移除、廣播 subagentClear、通知
/// [`notify_background_agent_completed`]；hook 沒送過的 agent 在 `TOOL_DONE_DELAY_MS` 後送 agentToolDone。
pub fn end_background_spawn(world: &mut World, spawn: EndBackgroundSpawn<'_>) {
    let ctx = Ctx { agent_id: spawn.agent_id, locate: spawn.locate };
    let tool_id = spawn.tool_id;
    let Some(hook_delivered) = ctx.with(world, |agent, bus| {
        eprintln!("[Pixel Agents] Agent {} background agent done: {tool_id}", ctx.agent_id);
        agent.background_spawns.shift_remove(tool_id);
        agent.active_subagent_tool_ids.shift_remove(tool_id);
        agent.active_subagent_tool_names.shift_remove(tool_id);
        bus.broadcast(ServerMessage::SubagentClear { id: ctx.agent_id, parent_tool_id: tool_id.to_owned() });
        agent.active_tool_ids.shift_remove(tool_id);
        agent.active_tool_statuses.shift_remove(tool_id);
        agent.active_tool_names.shift_remove(tool_id);
        agent.hook_delivered
    }) else {
        return;
    };
    notify_background_agent_completed(
        world,
        BackgroundAgentCompleted { lead_agent_id: ctx.agent_id, tool_use_id: tool_id.to_owned() },
    );
    if !hook_delivered {
        ctx.broadcast_later(world, ServerMessage::AgentToolDone { id: ctx.agent_id, tool_id: tool_id.to_owned() });
    }
}

/// 回合結束時保留的背景工具要重送的訊息（已升格成角色的跳過）。
fn background_resends(agents: &Agents, agent_id: AgentId) -> Vec<ServerMessage> {
    let Some(agent) = agents.get(agent_id) else { return Vec::new() };
    agent
        .background_spawns
        .keys()
        .filter(|tool_id| !has_promoted_background_agent(agents, agent_id, tool_id))
        .filter_map(|tool_id| {
            let status = agent.active_tool_statuses.get(tool_id)?;
            Some(ServerMessage::AgentToolStart {
                id: agent_id,
                tool_id: tool_id.clone(),
                status: status.clone(),
                tool_name: agent.active_tool_names.get(tool_id).cloned(),
                permission_active: None,
                run_in_background: Some(true),
                is_teammate_spawn: agent.teammate_spawn_flag(tool_id),
            })
        })
        .collect()
}


#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::agent::test_support::agent;
    use crate::core::constants::PERMISSION_TIMER_DELAY_MS;
    use crate::core::provider::TeammateSpawn;
    use crate::core::timers::main_store;
    use crate::transcript::test_support::{
        finished_notice, interim_notice, launch_line, test_world_with, tool_result, tool_use, turn_end, Sent, TestProvider,
    };
    use serde_json::json;

    fn feed(world: &mut World, agent_id: AgentId, line: &str) {
        process_transcript_line(world, TranscriptLine { agent_id, line, locate: main_store });
    }

    fn text_reply(text: &str) -> String {
        json!({"type": "assistant", "message": {"content": [{"type": "text", "text": text}]}}).to_string()
    }

    fn result_text(tool_id: &str, text: &str) -> String {
        json!({"type": "user", "message": {"content": [
            {"type": "tool_result", "tool_use_id": tool_id, "content": [{"type": "text", "text": text}]}
        ]}})
        .to_string()
    }

    fn world() -> (World, Sent) {
        let mut world = test_world_with(TestProvider::new(None)).world;
        world.store.insert(agent(1));
        let sent = Sent::on(&world.store);
        (world, sent)
    }

    fn team_world() -> (World, Sent, Arc<TestProvider>) {
        let tw = test_world_with(TestProvider::with_team());
        let mut world = tw.world;
        world.store.insert(AgentState { is_external: true, ..agent(1) });
        let sent = Sent::on(&world.store);
        (world, sent, tw.provider)
    }

    use std::sync::Arc;

    fn spawn_result(provider: &TestProvider, text: &str, team_name: &str, teammate_name: &str) {
        let team = provider.team.as_ref().expect("團隊");
        team.teammate_spawn_results
            .lock()
            .unwrap()
            .insert(text.into(), TeammateSpawn { team_name: team_name.into(), teammate_name: teammate_name.into() });
    }

    // ── 工具與計時 ──

    #[test]
    fn tool_start_then_done_after_the_tool_done_delay() {
        let (mut world, mut sent) = world();
        feed(&mut world, 1, &tool_use("t1", "Bash", json!({"command": "ls"})));
        assert_eq!(
            sent.take(),
            vec![
                json!({"type": "agentStatus", "id": 1, "status": "active"}),
                json!({"type": "agentToolStart", "id": 1, "toolId": "t1", "status": "Using Bash", "toolName": "Bash",
                       "permissionActive": false, "runInBackground": false}),
            ]
        );
        feed(&mut world, 1, &tool_result("t1"));
        assert!(sent.take().is_empty());
        world.advance_time(TOOL_DONE_DELAY_MS - 1);
        assert!(sent.take().is_empty());
        world.advance_time(1);
        assert_eq!(sent.take(), vec![json!({"type": "agentToolDone", "id": 1, "toolId": "t1"})]);
        let a = world.store.get(1).unwrap();
        assert!(a.active_tool_ids.is_empty() && !a.had_tools_in_turn);
    }

    #[test]
    fn permission_guess_after_seven_seconds_for_non_exempt_tools_only() {
        let (mut world, mut sent) = world();
        feed(&mut world, 1, &tool_use("t1", "Bash", json!({})));
        sent.take();
        world.advance_time(PERMISSION_TIMER_DELAY_MS - 1);
        assert!(sent.take().is_empty());
        world.advance_time(1);
        assert_eq!(sent.take(), vec![json!({"type": "agentToolPermission", "id": 1})]);

        let (mut world, mut sent) = self::world();
        feed(&mut world, 1, &tool_use("r1", "Read", json!({})));
        sent.take();
        world.advance_time(PERMISSION_TIMER_DELAY_MS * 2);
        assert!(sent.take().is_empty());
    }

    #[test]
    fn no_permission_guess_and_no_tool_events_when_hooks_deliver() {
        let (mut world, mut sent) = world();
        world.store.get_mut(1).unwrap().hook_delivered = true;
        feed(&mut world, 1, &tool_use("t1", "Bash", json!({})));
        assert_eq!(sent.types(), vec!["agentStatus"]);
        world.advance_time(PERMISSION_TIMER_DELAY_MS * 2);
        assert!(sent.take().is_empty());
        feed(&mut world, 1, &tool_result("t1"));
        world.advance_time(TOOL_DONE_DELAY_MS);
        assert!(sent.take().is_empty());
    }

    #[test]
    fn agent_tool_done_is_sent_even_with_hooks() {
        let (mut world, mut sent) = world();
        world.store.get_mut(1).unwrap().hook_delivered = true;
        feed(&mut world, 1, &tool_use("t1", "Task", json!({})));
        feed(&mut world, 1, &tool_result("t1"));
        world.advance_time(TOOL_DONE_DELAY_MS);
        assert_eq!(sent.types(), vec!["agentStatus", "agentToolStart", "subagentClear", "agentToolDone"]);
    }

    #[test]
    fn text_only_reply_goes_idle_after_five_seconds() {
        let (mut world, mut sent) = world();
        feed(&mut world, 1, &text_reply("好了"));
        world.advance_time(TEXT_IDLE_DELAY_MS - 1);
        assert!(sent.take().is_empty());
        world.advance_time(1);
        assert_eq!(sent.types(), vec!["agentStatus"]);
        assert!(world.store.get(1).unwrap().is_waiting);
    }

    #[test]
    fn text_after_tools_in_the_same_turn_does_not_start_the_idle_timer() {
        let (mut world, mut sent) = world();
        feed(&mut world, 1, &tool_use("t1", "Read", json!({})));
        feed(&mut world, 1, &text_reply("讀到了"));
        sent.take();
        world.advance_time(TEXT_IDLE_DELAY_MS * 2);
        assert!(sent.take().is_empty());
    }

    #[test]
    fn turn_duration_clears_tools_and_marks_done_not_awaiting_input() {
        let (mut world, mut sent) = world();
        feed(&mut world, 1, &tool_use("t1", "Bash", json!({})));
        sent.take();
        feed(&mut world, 1, &turn_end());
        assert_eq!(
            sent.take(),
            vec![
                json!({"type": "agentToolsClear", "id": 1}),
                json!({"type": "agentStatus", "id": 1, "status": "waiting", "awaitingInput": false}),
            ]
        );
        let a = world.store.get(1).unwrap();
        assert!(a.is_waiting && !a.turn_active && a.active_tool_ids.is_empty());
        world.advance_time(PERMISSION_TIMER_DELAY_MS);
        assert!(sent.take().is_empty());
    }

    #[test]
    fn interrupting_a_turn_puts_the_agent_at_rest_even_with_hooks() {
        let (mut world, mut sent) = world();
        world.store.get_mut(1).expect("在").hook_delivered = true;
        feed(&mut world, 1, &tool_use("t1", "Bash", json!({})));
        world.store.get_mut(1).expect("在").permission_sent = true;
        sent.take();
        let line = json!({"type": "user", "message": {"content": [{"type": "text", "text": "[Request interrupted by user for tool use]"}]}});
        feed(&mut world, 1, &line.to_string());
        assert_eq!(
            sent.take(),
            vec![json!({"type": "agentToolsClear", "id": 1}), json!({"type": "agentStatus", "id": 1, "status": "idle"})]
        );
        let a = world.store.get(1).expect("在");
        assert!(!a.turn_active && !a.is_waiting && !a.permission_sent && a.active_tool_ids.is_empty());
    }

    #[test]
    fn local_commands_and_compact_summaries_do_not_start_a_turn() {
        let (mut world, mut sent) = world();
        [
            json!({"type": "user", "isMeta": true, "message": {"content": "<local-command-caveat>Caveat</local-command-caveat>"}}),
            json!({"type": "user", "message": {"content": "<command-name>/model</command-name>"}}),
            json!({"type": "user", "message": {"content": "<local-command-stdout>Set model</local-command-stdout>"}}),
            json!({"type": "user", "isCompactSummary": true, "message": {"content": "This session is being continued"}}),
        ]
        .iter()
        .for_each(|line| feed(&mut world, 1, &line.to_string()));
        assert!(sent.take().is_empty());
        assert!(!world.store.get(1).expect("在").turn_active);
        // 自訂指令會讓 Claude 做事
        feed(&mut world, 1, &json!({"type": "user", "message": {"content": "<command-message>release</command-message>"}}).to_string());
        assert!(world.store.get(1).expect("在").turn_active);
    }

    fn limit_record(resets_at: u64) -> String {
        json!({
            "type": "assistant", "error": "rate_limit", "apiError": "usage_limit_reached",
            "quotaLimits": { "status": "rejected", "resetsAt": resets_at, "rateLimitType": "five_hour" },
            "message": { "model": "<synthetic>", "content": [{ "type": "text", "text": "You've hit your session limit" }] }
        })
        .to_string()
    }

    #[test]
    fn a_usage_limit_is_shown_until_the_next_turn_and_is_not_done() {
        let (mut world, mut sent) = world();
        let resets_at = world.scheduler.now_ms() / MS_PER_SEC + 600;
        feed(&mut world, 1, &json!({"type": "user", "message": {"content": "做事"}}).to_string());
        sent.take();
        feed(&mut world, 1, &limit_record(resets_at));
        feed(&mut world, 1, &json!({"type": "system", "subtype": "turn_duration"}).to_string());
        assert_eq!(
            sent.take(),
            vec![json!({ "type": "agentStatus", "id": 1, "status": "idle" }), json!({ "type": "agentUsageLimited", "id": 1, "resetsAt": resets_at })],
            "回合結束不能再送 waiting，不然會當成做完了"
        );
        feed(&mut world, 1, &json!({"type": "user", "message": {"content": "接續"}}).to_string());
        assert_eq!(world.store.get(1).unwrap().usage_limit, None);
    }

    #[test]
    fn a_cancelled_wait_ends_at_the_reset() {
        let (mut world, mut sent) = world();
        let resets_at = world.scheduler.now_ms() / MS_PER_SEC + 600;
        feed(&mut world, 1, &limit_record(resets_at));
        sent.take();
        world.advance_time(601 * MS_PER_SEC);
        assert_eq!(sent.take(), vec![json!({ "type": "agentStatus", "id": 1, "status": "idle" })]);
        assert_eq!(world.store.get(1).unwrap().usage_limit, None);
    }

    #[test]
    fn a_limit_that_already_reset_or_a_short_throttle_is_not_a_wait() {
        let (mut world, _sent) = world();
        let now = world.scheduler.now_ms() / MS_PER_SEC;
        feed(&mut world, 1, &limit_record(now));
        feed(&mut world, 1, &json!({"type": "assistant", "error": "rate_limit", "message": {"content": [{"type": "text", "text": "API Error"}]}}).to_string());
        assert_eq!(world.store.get(1).unwrap().usage_limit, None);
    }

    #[test]
    fn user_prompt_starts_a_new_turn() {
        let (mut world, mut sent) = world();
        feed(&mut world, 1, &tool_use("t1", "Bash", json!({})));
        sent.take();
        feed(&mut world, 1, &json!({"type": "user", "message": {"content": "繼續"}}).to_string());
        assert_eq!(sent.types(), vec!["agentToolsClear", "agentStatus"]);
        assert!(world.store.get(1).unwrap().active_tool_ids.is_empty());
        // 空白的提示不算
        feed(&mut world, 1, &json!({"type": "user", "message": {"content": "  "}}).to_string());
        assert!(sent.take().is_empty());
    }

    #[test]
    fn broken_lines_and_unknown_types_are_counted_but_ignored() {
        let (mut world, mut sent) = world();
        feed(&mut world, 1, "{not json");
        feed(&mut world, 1, &json!({"type": "mystery"}).to_string());
        feed(&mut world, 1, &json!({"type": "mystery"}).to_string());
        feed(&mut world, 1, &json!({"type": "file-history-snapshot"}).to_string());
        let a = world.store.get(1).unwrap();
        assert_eq!(a.lines_processed, 4);
        assert_eq!(a.seen_unknown_record_types.iter().collect::<Vec<_>>(), vec!["mystery"]);
        assert!(sent.take().is_empty());
    }

    // ── 子 agent 進度 ──

    fn progress(parent: &str, kind: &str, content: Value) -> String {
        json!({"type": "progress", "parentToolUseID": parent,
               "data": {"type": "agent_progress", "message": {"type": kind, "message": {"content": content}}}})
        .to_string()
    }

    #[test]
    fn subagent_progress_starts_and_finishes_subtools() {
        let (mut world, mut sent) = world();
        feed(&mut world, 1, &tool_use("task", "Task", json!({})));
        sent.take();
        feed(&mut world, 1, &progress("task", "assistant", json!([{"type": "tool_use", "id": "s1", "name": "Bash", "input": {}}])));
        assert_eq!(
            sent.take(),
            vec![json!({"type": "subagentToolStart", "id": 1, "parentToolId": "task", "toolId": "s1", "status": "Using Bash"})]
        );
        feed(&mut world, 1, &progress("task", "user", json!([{"type": "tool_result", "tool_use_id": "s1"}])));
        assert!(sent.take().is_empty());
        world.advance_time(TOOL_DONE_DELAY_MS);
        assert_eq!(
            sent.take(),
            vec![json!({"type": "subagentToolDone", "id": 1, "parentToolId": "task", "toolId": "s1"})]
        );
        assert!(world.store.get(1).unwrap().active_subagent_tool_ids["task"].is_empty());
    }

    #[test]
    fn progress_for_a_non_subagent_parent_is_ignored() {
        let (mut world, mut sent) = world();
        feed(&mut world, 1, &tool_use("b", "Bash", json!({})));
        sent.take();
        feed(&mut world, 1, &progress("b", "assistant", json!([{"type": "tool_use", "id": "s1", "name": "Bash"}])));
        assert!(sent.take().is_empty());
    }

    #[test]
    fn bash_progress_restarts_the_permission_timer() {
        let (mut world, mut sent) = world();
        feed(&mut world, 1, &tool_use("b", "Bash", json!({})));
        sent.take();
        world.advance_time(PERMISSION_TIMER_DELAY_MS - 1000);
        let line = json!({"type": "progress", "parentToolUseID": "b", "data": {"type": "bash_progress"}}).to_string();
        feed(&mut world, 1, &line);
        world.advance_time(1000);
        assert!(sent.take().is_empty());
        world.advance_time(PERMISSION_TIMER_DELAY_MS);
        assert_eq!(sent.types(), vec!["agentToolPermission"]);
    }

    // ── 背景 agent ──

    #[test]
    fn background_launch_keeps_the_tool_until_the_completion_notice() {
        let (mut world, mut sent, _) = team_world();
        feed(&mut world, 1, &tool_use("bg", "Agent", json!({"run_in_background": true})));
        feed(&mut world, 1, &launch_line("bg", "task-1"));
        let a = world.store.get(1).unwrap();
        assert!(a.background_spawns.contains_key("bg") && a.active_tool_ids.contains("bg"));
        assert_eq!(a.background_spawns["bg"].task_id.as_deref(), Some("task-1"));
        let types = sent.types();
        assert_eq!(types.iter().filter(|t| *t == "agentToolStart").count(), 2, "{types:?}");

        // 回合結束：前景工具清掉，背景工具保留並重送（只有背景工具時什麼都不清、不重送，跟 TS 一樣）
        feed(&mut world, 1, &tool_use("fg", "Bash", json!({})));
        sent.take();
        feed(&mut world, 1, &turn_end());
        let messages = sent.take();
        assert!(messages.iter().any(|m| m["type"] == "agentToolStart" && m["toolId"] == "bg" && m["runInBackground"] == true));
        assert!(world.store.get(1).unwrap().active_tool_ids.contains("bg"));

        feed(&mut world, 1, &finished_notice(&[], &["task-1"]));
        assert_eq!(sent.types(), vec!["subagentClear"]);
        world.advance_time(TOOL_DONE_DELAY_MS);
        assert_eq!(sent.types(), vec!["agentToolDone"]);
        let a = world.store.get(1).unwrap();
        assert!(a.background_spawns.is_empty() && a.active_tool_ids.is_empty());
    }

    #[test]
    fn interim_notice_only_records_the_pause() {
        let (mut world, mut sent, _) = team_world();
        feed(&mut world, 1, &tool_use("bg", "Agent", json!({})));
        feed(&mut world, 1, &launch_line("bg", "task-1"));
        sent.take();
        feed(&mut world, 1, &interim_notice(&["bg"], &[], Some(42)));
        assert!(sent.take().is_empty());
        assert_eq!(world.store.get(1).unwrap().background_spawns["bg"].paused_at, Some(42));
        let now = world.scheduler.now_ms();
        feed(&mut world, 1, &interim_notice(&["bg"], &[], None));
        assert_eq!(world.store.get(1).unwrap().background_spawns["bg"].paused_at, Some(now));
    }

    #[test]
    fn launching_an_already_running_task_is_a_normal_tool_result() {
        let (mut world, mut sent, _) = team_world();
        feed(&mut world, 1, &tool_use("bg", "Agent", json!({})));
        feed(&mut world, 1, &launch_line("bg", "task-1"));
        feed(&mut world, 1, &tool_use("msg", "SendMessage", json!({})));
        sent.take();
        feed(&mut world, 1, &launch_line("msg", "task-1"));
        world.advance_time(TOOL_DONE_DELAY_MS);
        assert_eq!(sent.types(), vec!["agentToolDone"]);
        assert_eq!(world.store.get(1).unwrap().background_spawns.len(), 1);
    }

    // ── 團隊（transcriptParser.test.ts）──

    const SPAWNED: &str = "Spawned successfully.\nagent_id: wa-research@session-abc12345";

    #[test]
    fn marks_the_agent_as_team_lead_when_a_spawn_result_names_a_team() {
        let (mut world, mut sent, provider) = team_world();
        spawn_result(&provider, SPAWNED, "session-abc12345", "wa-research");
        feed(&mut world, 1, &tool_use("toolu_1", "Agent", json!({"name": "wa-research"})));
        assert_eq!(world.store.get(1).unwrap().active_tool_names["toolu_1"], "Agent");
        feed(&mut world, 1, &result_text("toolu_1", SPAWNED));
        let a = world.store.get(1).unwrap();
        assert_eq!((a.team_name.as_deref(), a.is_team_lead), (Some("session-abc12345"), Some(true)));
        let info = sent.take().into_iter().find(|m| m["type"] == "agentTeamInfo").unwrap();
        assert_eq!((info["id"].clone(), info["teamName"].clone(), info["isTeamLead"].clone()), (json!(1), json!("session-abc12345"), json!(true)));
    }

    #[test]
    fn spawn_result_completes_the_tool_normally() {
        let (mut world, mut sent, provider) = team_world();
        spawn_result(&provider, SPAWNED, "session-abc12345", "wa-research");
        feed(&mut world, 1, &tool_use("toolu_1", "Agent", json!({"name": "wa-research"})));
        feed(&mut world, 1, &result_text("toolu_1", SPAWNED));
        let a = world.store.get(1).unwrap();
        assert!(a.background_spawns.is_empty() && !a.active_tool_ids.contains("toolu_1"));
        assert!(sent.take().iter().any(|m| m["type"] == "subagentClear" && m["parentToolId"] == "toolu_1"));
    }

    #[test]
    fn record_tags_are_authoritative_over_spawn_results() {
        let (mut world, _sent, provider) = team_world();
        spawn_result(&provider, SPAWNED, "session-abc12345", "helper");
        feed(&mut world, 1, &json!({"type": "assistant", "teamName": "explicit-team", "message": {"content": []}}).to_string());
        assert_eq!(world.store.get(1).unwrap().team_name.as_deref(), Some("explicit-team"));
        feed(&mut world, 1, &tool_use("toolu_1", "Agent", json!({"name": "helper"})));
        feed(&mut world, 1, &result_text("toolu_1", SPAWNED));
        assert_eq!(world.store.get(1).unwrap().team_name.as_deref(), Some("explicit-team"));
    }

    #[test]
    fn resumed_lead_relatches_to_the_newest_team_and_drops_the_old_teammates() {
        let (mut world, mut sent, provider) = team_world();
        let first = "Spawned successfully.\nagent_id: demo-15s@session-aaaa1111";
        let second = "Spawned successfully.\nagent_id: demo-15s@session-bbbb2222";
        spawn_result(&provider, first, "session-aaaa1111", "demo-15s");
        spawn_result(&provider, second, "session-bbbb2222", "demo-15s");
        feed(&mut world, 1, &tool_use("toolu_1", "Agent", json!({"name": "demo-15s"})));
        feed(&mut world, 1, &result_text("toolu_1", first));
        assert_eq!(world.store.get(1).unwrap().team_name.as_deref(), Some("session-aaaa1111"));
        // 舊團隊的隊友
        world.store.insert(AgentState {
            team_name: Some("session-aaaa1111".into()),
            agent_name: Some("demo-15s".into()),
            lead_agent_id: Some(1),
            ..agent(2)
        });

        feed(&mut world, 1, &tool_use("toolu_2", "Agent", json!({"name": "demo-15s"})));
        feed(&mut world, 1, &result_text("toolu_2", second));
        let a = world.store.get(1).unwrap();
        assert_eq!((a.team_name.as_deref(), a.is_team_lead), (Some("session-bbbb2222"), Some(true)));
        assert!(!world.store.has(2), "舊團隊的隊友要移除");
        let infos: Vec<Value> = sent.take().into_iter().filter(|m| m["type"] == "agentTeamInfo").collect();
        let last = infos.last().unwrap();
        assert_eq!((last["teamName"].clone(), last["isTeamLead"].clone()), (json!("session-bbbb2222"), json!(true)));
    }

    #[test]
    fn teammate_spawning_its_own_named_agent_does_not_relatch() {
        let (mut world, _sent, provider) = team_world();
        let nested = "Spawned successfully.\nagent_id: nested-helper@session-cccc3333";
        spawn_result(&provider, nested, "session-cccc3333", "nested-helper");
        world.store.insert(AgentState {
            team_name: Some("session-aaaa1111".into()),
            agent_name: Some("helper".into()),
            lead_agent_id: Some(1),
            ..agent(2)
        });
        feed(&mut world, 2, &tool_use("toolu_9", "Agent", json!({"name": "nested-helper"})));
        feed(&mut world, 2, &result_text("toolu_9", nested));
        let t = world.store.get(2).unwrap();
        assert_eq!(t.team_name.as_deref(), Some("session-aaaa1111"));
        assert_ne!(t.is_team_lead, Some(true));
        assert_eq!(t.lead_agent_id, Some(1));
    }

    #[test]
    fn adopted_teammate_is_not_badged_lead_when_its_lead_is_untracked() {
        let (mut world, _sent, _) = team_world();
        let line = json!({"type": "user", "teamName": "session-abc12345", "agentName": "demo-15s", "message": {"content": "hello"}});
        feed(&mut world, 1, &line.to_string());
        let a = world.store.get(1).unwrap();
        assert_eq!((a.agent_name.as_deref(), a.team_name.as_deref()), (Some("demo-15s"), Some("session-abc12345")));
        assert_ne!(a.is_team_lead, Some(true));
    }

    #[test]
    fn links_an_earlier_adopted_teammate_once_the_lead_latches() {
        let (mut world, _sent, provider) = team_world();
        let spawned = "Spawned successfully.\nagent_id: demo-15s@session-abc12345";
        spawn_result(&provider, spawned, "session-abc12345", "demo-15s");
        world.store.insert(agent(2));
        let line = json!({"type": "user", "teamName": "session-abc12345", "agentName": "demo-15s", "message": {"content": "hello"}});
        feed(&mut world, 2, &line.to_string());
        assert_eq!(world.store.get(2).unwrap().lead_agent_id, None);
        feed(&mut world, 1, &tool_use("toolu_1", "Agent", json!({"name": "demo-15s"})));
        feed(&mut world, 1, &result_text("toolu_1", spawned));
        assert_eq!(world.store.get(1).unwrap().is_team_lead, Some(true));
        let t = world.store.get(2).unwrap();
        assert_eq!((t.lead_agent_id, t.is_team_lead), (Some(1), Some(false)));
    }

    #[test]
    fn results_of_non_spawn_tools_never_set_a_team() {
        let (mut world, _sent, provider) = team_world();
        let text = "agent_id: someone@session-abc12345";
        spawn_result(&provider, text, "session-abc12345", "someone");
        feed(&mut world, 1, &tool_use("toolu_1", "Read", json!({"file_path": "/tmp/x"})));
        // FakeTeam 不看工具名，所以這裡用「工具不在紀錄裡」的情況驗證：沒有對應的 tool_use 就不處理。
        feed(&mut world, 1, &result_text("other", text));
        let a = world.store.get(1).unwrap();
        assert_eq!((a.team_name.as_deref(), a.is_team_lead), (None, None));
    }

    #[test]
    fn tmux_spawn_call_marks_the_team_as_tmux() {
        let (mut world, mut sent, _) = team_world();
        world.store.get_mut(1).unwrap().team_name = Some("t".into());
        world.store.insert(AgentState { lead_agent_id: Some(1), team_name: Some("t".into()), ..agent(2) });
        feed(&mut world, 1, &tool_use("x", "Agent", json!({"team_name": "t", "name": "w"})));
        assert_eq!(world.store.get(1).unwrap().team_uses_tmux, Some(true));
        assert_eq!(world.store.get(2).unwrap().team_uses_tmux, Some(true));
        let infos: Vec<Value> = sent.take().into_iter().filter(|m| m["type"] == "agentTeamInfo").collect();
        assert_eq!(infos.len(), 2);
        assert!(infos.iter().all(|m| m["teamUsesTmux"] == true));
    }

    #[test]
    fn named_spawn_is_flagged_as_a_future_teammate() {
        let (mut world, mut sent, _) = team_world();
        feed(&mut world, 1, &tool_use("x", "Agent", json!({"name": "w"})));
        let start = sent.take().into_iter().find(|m| m["type"] == "agentToolStart").unwrap();
        assert_eq!(start["isTeammateSpawn"], true);
        assert!(world.store.get(1).unwrap().teammate_spawn_tool_ids.contains("x"));
    }

    #[test]
    fn context_usage_is_broadcast_from_assistant_usage() {
        let (mut world, mut sent) = world();
        let line = json!({"type": "assistant", "message": {"usage": {"input_tokens": 0, "cache_creation_input_tokens": 0, "cache_read_input_tokens": 1000}, "content": []}});
        feed(&mut world, 1, &line.to_string());
        assert!(sent.take().iter().any(|m| m["type"] == "agentContextUsage" && m["contextTokens"] == 1000));
    }
}
