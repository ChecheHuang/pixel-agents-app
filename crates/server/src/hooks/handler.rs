//! hook 事件 → agent 狀態：`hookEventHandler.ts`。
//!
//! 對外只透過 [`super::handle_hook_event`]、[`super::register_session`]、[`super::unregister_session`]。
//!
//! 要點（照 TS）：
//! - 提供者的 `protocol_version` 不是 1 就丟掉事件（第一次警告一次）。
//! - `provider.normalize_hook_event` 轉成 `core::provider::AgentEvent` 再分派。
//! - 外部 session：SessionStart 先記成 pending，等確認事件（Stop、Notification、PermissionRequest 等）才通知 transcript
//!   區塊（濾掉 Claude Code 擴充套件一閃即逝的 session：只有 SessionStart＋SessionEnd、沒有任何活動）。
//! - inline 隊友（`core::team::inline_teammates`）共用 lead 的 session id，事件要轉給它們。
//! - SessionEnd 有寬限期（`SESSION_END_GRACE_MS`）：/clear、/resume 會先送 SessionEnd 再送 SessionStart。
//! - 收到 hook 就標記 `hook_delivered`，取消猜測式的計時器（`core::timers`）。
//!
//! 生命週期反應（transcript 區塊的 `on_*`）經過 [`LifecycleSink`]：正式環境直接呼叫 transcript 區塊，
//! 測試換成記錄用的 sink（TS 的 setLifecycleCallbacks）。

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::Value;

use super::image_paths::{image_paths_of, ToolCall};
use super::router::{BufferedEvent, PendingExternalSession};
use super::{IncomingHookEvent, SessionAgent};
use crate::core::constants::{HOOK_EVENT_BUFFER_MS, SESSION_END_GRACE_MS};
use crate::core::messages::{AgentActivityStatus, AgentId, ServerMessage};
use crate::core::path_key::{paths_match, to_path_key};
use crate::core::provider::{AgentEvent, HookProvider, SubagentTurnEndReason, ToolCallQuery};
use crate::core::schemas::HookEvent;
use crate::core::team::{has_inline_teammates, has_promoted_background_agent, inline_teammates};
use crate::core::timers::{cancel_permission_timer, cancel_waiting_timer, main_store, TimerTarget};
use crate::core::world::World;
use crate::transcript::parser::BackgroundAgentCompleted;
use crate::transcript::runtime::{ExternalSession, SessionClear, SessionEnd, TeammateDetected};

/// 這個處理器懂的協定版本。
pub const SUPPORTED_PROTOCOL_VERSION: u32 = 1;
/// 除錯紀錄的環境變數（CI／e2e 診斷用，跟 TS 相同）。
const DEBUG_LOG_ENV: &str = "PIXEL_AGENTS_DEBUG_LOG";
/// session id 在紀錄裡只顯示前幾個字。
const SESSION_ID_LOG_CHARS: usize = 8;

/// hook 事件引起的生命週期反應（TS 的 SessionLifecycleCallbacks＋notifyBackgroundAgentCompleted）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LifecycleEvent {
    ExternalSessionDetected(ExternalSession),
    SessionClear(SessionClear),
    SessionResume(PathBuf),
    SessionEnd(SessionEnd),
    TeammateDetected(TeammateDetected),
    BackgroundAgentCompleted(BackgroundAgentCompleted),
}

pub type LifecycleSink = Arc<dyn Fn(&mut World, LifecycleEvent) + Send + Sync>;

/// 正式環境：交給 transcript 區塊。
pub fn transcript_sink() -> LifecycleSink {
    Arc::new(|world: &mut World, event: LifecycleEvent| match event {
        LifecycleEvent::ExternalSessionDetected(session) => crate::transcript::runtime::on_external_session_detected(world, session),
        LifecycleEvent::SessionClear(clear) => crate::transcript::runtime::on_session_clear(world, clear),
        LifecycleEvent::SessionResume(path) => crate::transcript::runtime::on_session_resume(world, &path),
        LifecycleEvent::SessionEnd(end) => crate::transcript::runtime::on_session_end(world, end),
        LifecycleEvent::TeammateDetected(detected) => crate::transcript::runtime::on_teammate_detected(world, detected),
        LifecycleEvent::BackgroundAgentCompleted(completed) => {
            crate::transcript::parser::notify_background_agent_completed(world, completed);
        }
    })
}

fn emit(world: &mut World, event: LifecycleEvent) {
    // 先複製出來再呼叫：sink 需要 &mut World。
    let sink = Arc::clone(&world.hooks.lifecycle);
    sink(world, event);
}

fn short(session_id: &str) -> String {
    session_id.chars().take(SESSION_ID_LOG_CHARS).collect()
}

fn session_id_of(event: &HookEvent) -> String {
    event.get("session_id").and_then(Value::as_str).unwrap_or_default().to_owned()
}

/// 產生子 agent 的工具：有團隊提供者時是「常駐隊友＋回合內子 agent」，否則是提供者的清單。
fn subagent_tool_set(provider: &dyn HookProvider) -> BTreeSet<String> {
    provider.team().map_or_else(
        || provider.subagent_tool_names().clone(),
        |team| team.teammate_spawn_tools().iter().chain(team.within_turn_subagent_tools()).cloned().collect(),
    )
}

/// TS 的 `path.resolve(x).toLowerCase()`：不分平台都轉小寫。
fn project_key(path: &str) -> String {
    to_path_key(path).to_lowercase()
}

fn event_kind(event: &AgentEvent) -> &'static str {
    match event {
        AgentEvent::ToolStart { .. } => "toolStart",
        AgentEvent::ToolEnd { .. } => "toolEnd",
        AgentEvent::TurnEnd { .. } => "turnEnd",
        AgentEvent::SubagentStart { .. } => "subagentStart",
        AgentEvent::SubagentEnd { .. } => "subagentEnd",
        AgentEvent::SubagentTurnEnd { .. } => "subagentTurnEnd",
        AgentEvent::Progress { .. } => "progress",
        AgentEvent::PermissionRequest => "permissionRequest",
        AgentEvent::SessionStart { .. } => "sessionStart",
        AgentEvent::SessionEnd { .. } => "sessionEnd",
    }
}

/// CI／e2e 診斷：`<時間> HOOK kind=.. sid=.. src=..[ toolName=..]`。沒設環境變數就什麼都不做。
fn debug_log(event: &AgentEvent, session_id: &str) {
    let Some(path) = std::env::var_os(DEBUG_LOG_ENV).filter(|v| !v.is_empty()) else { return };
    let source = match event {
        AgentEvent::SessionStart { source, .. } => source.clone().unwrap_or_default(),
        _ => String::new(),
    };
    let extras = match event {
        AgentEvent::ToolStart { tool_name, .. } => format!(" toolName={tool_name}"),
        _ => String::new(),
    };
    let line = format!("{} HOOK kind={} sid={} src={source}{extras}\n", super::iso_time::now_iso(), event_kind(event), short(session_id));
    let written = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .and_then(|mut file| std::io::Write::write_all(&mut file, line.as_bytes()));
    // 診斷紀錄寫不進去不能影響事件處理（TS 也是吞掉），但留一行在 stderr。
    if let Err(error) = written {
        eprintln!("[Pixel Agents] 寫 hook 除錯紀錄失敗：{error}");
    }
}

/// 一個 hook 事件。
pub fn handle_event(world: &mut World, incoming: IncomingHookEvent) {
    let provider = Arc::clone(&world.provider);
    if provider.protocol_version() != SUPPORTED_PROTOCOL_VERSION {
        if !world.hooks.warned_protocol {
            world.hooks.warned_protocol = true;
            eprintln!(
                "[Pixel Agents] HookProvider \"{}\" reports protocolVersion={}, but handler understands {SUPPORTED_PROTOCOL_VERSION}. Events from this provider will be dropped.",
                provider.id(),
                provider.protocol_version()
            );
        }
        return;
    }
    // 認不得或不感興趣的事件：安靜地丟掉。
    let Some(normalized) = provider.normalize_hook_event(&incoming.event) else { return };
    let session_id = session_id_of(&incoming.event);
    debug_log(&normalized.event, &session_id);

    if let AgentEvent::SessionStart { source, transcript_path, cwd } = &normalized.event {
        return handle_session_start(world, SessionStartEvent { session_id: &session_id, source: source.as_deref(), transcript_path: transcript_path.as_deref(), cwd: cwd.as_deref() });
    }

    // 還沒確認的外部 session 先收到 SessionEnd：一閃即逝的 session，丟掉。
    if matches!(normalized.event, AgentEvent::SessionEnd { .. }) && world.hooks.router.has_pending(&session_id) {
        world.hooks.router.discard_pending(&session_id);
        return;
    }

    // 確認事件到了：先讓 transcript 區塊建立 agent，再重新處理這個事件。
    if let Some(pending) = world.hooks.router.confirm_pending(&session_id) {
        emit(
            world,
            LifecycleEvent::ExternalSessionDetected(ExternalSession {
                session_id: pending.session_id,
                transcript_path: pending.transcript_path,
                cwd: pending.cwd,
            }),
        );
        return handle_event(world, incoming);
    }

    let Some(agent_id) = resolve_or_discover(world, &session_id) else {
        buffer_if_expected(world, incoming, &session_id);
        return;
    };
    let Some(agent) = world.store.get_mut(agent_id) else { return };
    agent.hook_delivered = true;

    match normalized.event {
        AgentEvent::SessionEnd { reason } => handle_session_end(world, agent_id, reason),
        AgentEvent::ToolStart { tool_id, tool_name, input, .. } => {
            handle_pre_tool_use(world, PreToolUse { agent_id, tool_id, tool_name, input: input.unwrap_or_else(|| Value::Object(Default::default())) });
        }
        AgentEvent::ToolEnd { command_failed, .. } => {
            if let (Some(failed), Some(agent)) = (command_failed, world.store.get_mut(agent_id)) {
                agent.last_command_failed = failed;
            }
            handle_post_tool_use(world, agent_id);
            announce_images(world, agent_id, &incoming.event);
        }
        AgentEvent::SubagentStart { tool_id, .. } if provider.team().is_some() => {
            handle_subagent_start(world, SubagentStart { agent_id, event: &incoming.event, sub_tool_id: tool_id });
        }
        AgentEvent::SubagentEnd { agent_transcript_path, .. } if provider.team().is_some() => {
            handle_subagent_stop(world, agent_id, agent_transcript_path.as_deref());
        }
        AgentEvent::PermissionRequest => handle_permission_request(world, agent_id),
        // 等額度重置的 agent 閒置一分鐘也會收到 idle_prompt：它不是在等使用者
        AgentEvent::TurnEnd { awaiting_input: Some(true) } if world.store.get(agent_id).is_some_and(|agent| agent.usage_limit.is_some()) => {}
        AgentEvent::TurnEnd { awaiting_input } => {
            mark_agent_waiting(world, WaitingMark { agent_id, awaiting_input: awaiting_input == Some(true) });
            announce_failed_turn(world, agent_id);
        }
        AgentEvent::SubagentTurnEnd { reason, .. } if provider.team().is_some() => match reason {
            SubagentTurnEndReason::Completed => handle_task_completed(world, agent_id, &incoming.event),
            SubagentTurnEndReason::Idle => handle_teammate_idle(world, agent_id, &incoming.event),
        },
        // 沒有團隊提供者時的子 agent 事件、progress：辦公室還沒用到，丟掉。
        _ => {}
    }
}

/// 對照表裡有就用；沒有就找 session id 相同的 agent 並登記（auto-discovery）。
fn resolve_or_discover(world: &mut World, session_id: &str) -> Option<AgentId> {
    if let Some(agent_id) = world.hooks.router.resolve(session_id) {
        return Some(agent_id);
    }
    let found = world.store.agents().iter().find(|(_, agent)| agent.session_id == session_id).map(|(id, _)| id)?;
    super::register_session(world, SessionAgent { session_id: session_id.to_owned(), agent_id: found });
    Some(found)
}

/// 找不到 agent：pending、已經在暫存、或有還沒登記的 agent（內部 agent 的競態：hook 比 register 先到）才暫存；
/// 其他（例如沒開「看所有 session」時別的專案）直接丟掉。
fn buffer_if_expected(world: &mut World, incoming: IncomingHookEvent, session_id: &str) {
    let router = &world.hooks.router;
    let has_unregistered_agents =
        world.store.agents().values().any(|agent| !agent.session_id.is_empty() && !router.has_session(&agent.session_id));
    if !(router.has_pending(session_id) || router.has_buffered(session_id) || has_unregistered_agents) {
        return;
    }
    let timestamp = world.scheduler.now_ms();
    world.hooks.router.buffer_event(BufferedEvent { provider_id: incoming.provider_id, event: incoming.event, timestamp });
    ensure_prune_timer(world);
}

/// 暫存不是空的才排清理計時器（閒置時不跑）。
fn ensure_prune_timer(world: &mut World) {
    if world.hooks.prune_timer.is_some() {
        return;
    }
    let timer = world.scheduler.every(HOOK_EVENT_BUFFER_MS, prune_buffer);
    world.hooks.prune_timer = Some(timer);
}

fn prune_buffer(world: &mut World) {
    let now = world.scheduler.now_ms();
    if !world.hooks.router.prune_expired(now) {
        stop_prune_timer(world);
    }
}

pub(super) fn stop_prune_timer(world: &mut World) {
    if let Some(timer) = world.hooks.prune_timer.take() {
        world.scheduler.cancel(timer);
    }
}

pub(super) fn stop_prune_timer_if_idle(world: &mut World) {
    if world.hooks.router.is_buffer_empty() {
        stop_prune_timer(world);
    }
}

struct SessionStartEvent<'a> {
    session_id: &'a str,
    source: Option<&'a str>,
    transcript_path: Option<&'a str>,
    cwd: Option<&'a str>,
}

/// SessionStart：已知的 agent 只做確認；/clear、/resume 把 pendingClear 的 agent 換到新 session；
/// 其他未知 session 記成 pending，等確認事件。
fn handle_session_start(world: &mut World, event: SessionStartEvent<'_>) {
    if let Some(agent_id) = world.hooks.router.resolve(event.session_id) {
        if let Some(agent) = world.store.get_mut(agent_id) {
            agent.hook_delivered = true;
        }
        return;
    }
    let discovered = world.store.agents().iter().find(|(_, agent)| agent.session_id == event.session_id).map(|(id, _)| id);
    if let Some(agent_id) = discovered {
        super::register_session(world, SessionAgent { session_id: event.session_id.to_owned(), agent_id });
        if let Some(agent) = world.store.get_mut(agent_id) {
            agent.hook_delivered = true;
        }
        return;
    }
    let project_dir = event
        .transcript_path
        .map(|path| Path::new(path).parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default())
        .or_else(|| event.cwd.map(str::to_owned))
        .filter(|dir| !dir.is_empty());
    if let (Some(source @ ("clear" | "resume")), Some(project_dir)) = (event.source, project_dir.as_deref()) {
        if reassign_pending_clear(world, Reassign { session_id: event.session_id, source, project_dir, transcript_path: event.transcript_path }) {
            return;
        }
    }
    if event.transcript_path.is_none() && event.cwd.is_none() {
        return;
    }
    // --resume：讓這份對話紀錄可以再被認領。
    if let (Some("resume"), Some(path)) = (event.source, event.transcript_path) {
        emit(world, LifecycleEvent::SessionResume(PathBuf::from(path)));
    }
    world.hooks.router.store_pending(PendingExternalSession {
        session_id: event.session_id.to_owned(),
        transcript_path: event.transcript_path.map(PathBuf::from),
        cwd: PathBuf::from(event.cwd.unwrap_or_default()),
    });
}

struct Reassign<'a> {
    session_id: &'a str,
    source: &'a str,
    project_dir: &'a str,
    transcript_path: Option<&'a str>,
}

/// /clear 與 /resume 都先送 SessionEnd（設 pendingClear）再送 SessionStart：找同一個專案資料夾裡 pendingClear 的 agent。
/// 路徑比對不分大小寫（Windows 的磁碟代號大小寫可能不同）。
fn reassign_pending_clear(world: &mut World, request: Reassign<'_>) -> bool {
    let key = project_key(request.project_dir);
    let Some((agent_id, old_session)) = world
        .store
        .agents()
        .iter()
        .find(|(_, agent)| agent.pending_clear && project_key(&agent.project_dir) == key)
        .map(|(id, agent)| (id, agent.session_id.clone()))
    else {
        return false;
    };
    if let Some(agent) = world.store.get_mut(agent_id) {
        agent.pending_clear = false;
    }
    eprintln!("[Pixel Agents] Hook: Agent {agent_id} - /{} detected, reassigning to {}", request.source, request.session_id);
    world.hooks.router.unregister(&old_session);
    super::register_session(world, SessionAgent { session_id: request.session_id.to_owned(), agent_id });
    emit(
        world,
        LifecycleEvent::SessionClear(SessionClear {
            agent_id,
            new_session_id: request.session_id.to_owned(),
            new_transcript_path: request.transcript_path.map(PathBuf::from),
            is_clear: request.source == "clear",
        }),
    );
    true
}

/// /clear、/resume 之後會有 SessionStart：先等一下；其他原因（exit、logout、prompt_input_exit）立刻結束。
fn handle_session_end(world: &mut World, agent_id: AgentId, reason: Option<String>) {
    let expects_follow_up = matches!(reason.as_deref(), Some("clear" | "resume"));
    if !expects_follow_up {
        mark_agent_waiting(world, WaitingMark { agent_id, awaiting_input: false });
        emit(world, LifecycleEvent::SessionEnd(SessionEnd { agent_id, reason: reason.unwrap_or_else(|| "unknown".to_owned()) }));
        return;
    }
    if let Some(agent) = world.store.get_mut(agent_id) {
        agent.pending_clear = true;
    }
    mark_agent_waiting(world, WaitingMark { agent_id, awaiting_input: false });
    // 安全網：SessionStart 一直沒來就清掉這個殭屍 agent。同一個 agent 的上一個寬限計時器換掉
    // （TS 不換：連續兩次 /clear 時，第一個計時器會提早結束第二次的寬限）。
    let reason = reason.unwrap_or_default();
    let timer = world.scheduler.after(SESSION_END_GRACE_MS, move |world: &mut World| {
        world.hooks.grace_timers.remove(&agent_id);
        let Some(agent) = world.store.get_mut(agent_id).filter(|agent| agent.pending_clear) else { return };
        agent.pending_clear = false;
        emit(world, LifecycleEvent::SessionEnd(SessionEnd { agent_id, reason }));
    });
    if let Some(previous) = world.hooks.grace_timers.insert(agent_id, timer) {
        world.scheduler.cancel(previous);
    }
}

struct PreToolUse {
    agent_id: AgentId,
    tool_id: String,
    tool_name: String,
    input: Value,
}

/// PreToolUse：立刻標成工作中（不用等 500ms 的對話紀錄輪詢）。詳細的工具追蹤仍由對話紀錄負責。
fn handle_pre_tool_use(world: &mut World, request: PreToolUse) {
    let provider = Arc::clone(&world.provider);
    let status = provider.format_tool_status(&request.tool_name, Some(&request.input));
    let empty = serde_json::Map::new();
    let input_map = request.input.as_object().unwrap_or(&empty);
    let is_teammate_spawn =
        provider.team().is_some_and(|team| team.is_teammate_spawn_call(&ToolCallQuery { tool_name: &request.tool_name, input: input_map }));
    let agent_id = request.agent_id;
    // 給 PostToolUse／SubagentStart 對應用（即使下面不顯示也要記）。currentHookIsTeammateSpawn 不在 PostToolUse 清掉，
    // 因為 PostToolUse 可能比 SubagentStart 先到。
    if let Some(agent) = world.store.get_mut(agent_id) {
        agent.current_hook_tool_id = Some(request.tool_id.clone());
        agent.current_hook_tool_name = Some(request.tool_name.clone());
        agent.current_hook_is_teammate_spawn = is_teammate_spawn;
    }
    // lead 有 inline 隊友時，hook 的工具事件分不出是誰的（共用 session id）：不在 lead 上顯示，交給對話紀錄。
    if has_inline_teammates(world.store.agents(), agent_id) {
        return;
    }
    cancel_waiting_timer(world, TimerTarget { agent_id, locate: main_store });
    if let Some(agent) = world.store.get_mut(agent_id) {
        agent.is_waiting = false;
        agent.usage_limit = None;
        agent.turn_active = true;
        agent.permission_sent = false;
        agent.had_tools_in_turn = true;
    }
    // Task／Agent 不送：子角色要用對話紀錄裡穩定的 tool id，SubagentStop／tool_result 才找得到它來清掉。
    if request.tool_name != "Task" && request.tool_name != "Agent" {
        world.store.broadcast(ServerMessage::AgentToolStart {
            id: agent_id,
            tool_id: request.tool_id,
            status,
            tool_name: Some(request.tool_name),
            permission_active: None,
            run_in_background: None,
            is_teammate_spawn: None,
        });
    }
    world.store.broadcast(ServerMessage::AgentStatus { id: agent_id, status: AgentActivityStatus::Active, awaiting_input: None });
}

/// PostToolUse／PostToolUseFailure：結束 hook 開的工具。回合結束交給 Stop。
fn handle_post_tool_use(world: &mut World, agent_id: AgentId) {
    let Some(tool_id) = world.store.get(agent_id).and_then(|agent| agent.current_hook_tool_id.clone()) else { return };
    if !has_inline_teammates(world.store.agents(), agent_id) {
        world.store.broadcast(ServerMessage::AgentToolDone { id: agent_id, tool_id });
    }
    if let Some(agent) = world.store.get_mut(agent_id) {
        agent.current_hook_tool_id = None;
        agent.current_hook_tool_name = None;
    }
}

/// 一輪結束時最後一個指令還是失敗的就告訴前端，並清掉記號：下一輪重新算，之後的 idle_prompt 也不會再送一次。
/// lead 有 inline 隊友時分不出是誰的指令（共用 session id），不送。
fn announce_failed_turn(world: &mut World, agent_id: AgentId) {
    let Some(agent) = world.store.get_mut(agent_id) else { return };
    let has_failed = std::mem::take(&mut agent.last_command_failed);
    if has_failed && !has_inline_teammates(world.store.agents(), agent_id) {
        world.store.broadcast(ServerMessage::AgentTurnFailed { id: agent_id });
    }
}

/// 工具跑完：它的輸入或結果提到圖片檔就告訴前端（工坊用來提示「Claude 做了一張圖」）。沒提到就什麼都不送。
fn announce_images(world: &mut World, agent_id: AgentId, event: &HookEvent) {
    let call = ToolCall { input: event.get("tool_input"), response: event.get("tool_response"), cwd: event.get("cwd").and_then(Value::as_str) };
    let paths = image_paths_of(&call);
    if !paths.is_empty() {
        world.store.broadcast(ServerMessage::AgentImages { id: agent_id, paths });
    }
}

struct SubagentStart<'a> {
    agent_id: AgentId,
    event: &'a HookEvent,
    sub_tool_id: String,
}

/// SubagentStart：常駐隊友交給 transcript 區塊找它的對話紀錄；回合內的子 agent 立刻在辦公室長出子角色。
fn handle_subagent_start(world: &mut World, request: SubagentStart<'_>) {
    let provider = Arc::clone(&world.provider);
    let Some(team) = provider.team() else { return };
    let agent_type = team.extract_teammate_name_from_event(request.event).unwrap_or_else(|| "unknown".to_owned());
    let Some(agent) = world.store.get(request.agent_id) else { return };
    // 兩個條件都要：這次工具呼叫有隊友旗標，而且對話紀錄已經確認它是 lead（有 teamName）。
    // 少了後者，外部 session 平行開的一般背景子 agent 會被誤判成隊友。
    if agent.current_hook_is_teammate_spawn && agent.team_name.is_some() {
        let session_id = session_id_of(request.event);
        emit(world, LifecycleEvent::TeammateDetected(TeammateDetected { parent_agent_id: request.agent_id, session_id, agent_type }));
        return;
    }
    // 只用對話紀錄填進來的真 id 當父工具；沒有就交給對話紀錄（不然對話紀錄追上時會重複追蹤）。
    let parent_tools = subagent_tool_set(provider.as_ref());
    let Some(parent_tool_id) =
        agent.active_tool_names.iter().find(|(_, name)| parent_tools.contains(*name)).map(|(id, _)| id.clone())
    else {
        return;
    };
    if let Some(agent) = world.store.get_mut(request.agent_id) {
        agent.active_subagent_tool_ids.entry(parent_tool_id.clone()).or_default().insert(request.sub_tool_id.clone());
        agent.active_subagent_tool_names.entry(parent_tool_id.clone()).or_default().insert(request.sub_tool_id.clone(), agent_type.clone());
    }
    world.store.broadcast(ServerMessage::SubagentToolStart {
        id: request.agent_id,
        parent_tool_id,
        tool_id: request.sub_tool_id,
        status: format!("子任務：{agent_type}"),
    });
}

/// SubagentStop：有 inline 隊友時只把結束的那個隊友標成等待（CLI 有給它的對話紀錄時）；
/// 回合內的子 agent 則清掉子角色。
fn handle_subagent_stop(world: &mut World, agent_id: AgentId, stopped_path: Option<&str>) {
    let teammates = inline_teammates(world.store.agents(), agent_id);
    if !teammates.is_empty() {
        // 沒點名的舊版 CLI 才全部標記。
        let stopped: Vec<AgentId> = teammates
            .into_iter()
            .filter(|id| {
                stopped_path.is_none_or(|path| world.store.get(*id).is_some_and(|agent| paths_match(&agent.jsonl_file, path)))
            })
            .collect();
        stopped.into_iter().for_each(|id| mark_agent_waiting(world, WaitingMark { agent_id: id, awaiting_input: false }));
        return;
    }
    let parent_tools = subagent_tool_set(world.provider.as_ref());
    let Some(agent) = world.store.get_mut(agent_id) else { return };
    // 只挑真的還有子 agent 的父工具（同一回合已經清過的不算）。
    let Some(parent_tool_id) = agent
        .active_tool_names
        .iter()
        .find(|(id, name)| parent_tools.contains(*name) && agent.active_subagent_tool_ids.contains_key(*id))
        .map(|(id, _)| id.clone())
    else {
        return;
    };
    agent.active_subagent_tool_ids.shift_remove(&parent_tool_id);
    agent.active_subagent_tool_names.shift_remove(&parent_tool_id);
    world.store.broadcast(ServerMessage::SubagentClear { id: agent_id, parent_tool_id });
}

/// PermissionRequest（含 Notification(permission_prompt)）：取消猜測的計時器、顯示允許泡泡。
/// lead 有 inline 隊友時，泡泡給隊友（hook 帶的是 lead 的 session，但要允許的是隊友）。
fn handle_permission_request(world: &mut World, agent_id: AgentId) {
    let teammates = inline_teammates(world.store.agents(), agent_id);
    if !teammates.is_empty() {
        teammates.into_iter().for_each(|id| {
            cancel_permission_timer(world, TimerTarget { agent_id: id, locate: main_store });
            if let Some(agent) = world.store.get_mut(id) {
                agent.permission_sent = true;
            }
            world.store.broadcast(ServerMessage::AgentToolPermission { id });
        });
        return;
    }
    cancel_permission_timer(world, TimerTarget { agent_id, locate: main_store });
    let Some(agent) = world.store.get_mut(agent_id) else { return };
    agent.permission_sent = true;
    let parents: Vec<String> = agent.active_subagent_tool_names.keys().cloned().collect();
    world.store.broadcast(ServerMessage::AgentToolPermission { id: agent_id });
    parents
        .into_iter()
        .for_each(|parent_tool_id| world.store.broadcast(ServerMessage::SubagentToolPermission { id: agent_id, parent_tool_id }));
}

/// 事件點名的隊友（依 agentName）；找不到就是全部 inline 隊友。
fn teammates_named_by(world: &World, lead_id: AgentId, event: &HookEvent) -> Vec<AgentId> {
    let teammates = inline_teammates(world.store.agents(), lead_id);
    let name = world.provider.team().and_then(|team| team.extract_teammate_name_from_event(event));
    let matched = name.and_then(|name| {
        teammates.iter().copied().find(|id| world.store.get(*id).and_then(|agent| agent.agent_name.as_deref()) == Some(name.as_str()))
    });
    matched.map_or(teammates, |id| vec![id])
}

/// TeammateIdle：點名的隊友（或全部隊友）標成等待；沒有 inline 隊友就當這個 agent 的回合結束。
fn handle_teammate_idle(world: &mut World, agent_id: AgentId, event: &HookEvent) {
    if !has_inline_teammates(world.store.agents(), agent_id) {
        mark_agent_waiting(world, WaitingMark { agent_id, awaiting_input: false });
        return;
    }
    teammates_named_by(world, agent_id, event).into_iter().for_each(|id| mark_agent_waiting(world, WaitingMark { agent_id: id, awaiting_input: false }));
}

/// TaskCompleted：點名的隊友（或全部隊友）標成等待；沒有 inline 隊友就什麼都不做。
fn handle_task_completed(world: &mut World, agent_id: AgentId, event: &HookEvent) {
    if !has_inline_teammates(world.store.agents(), agent_id) {
        return;
    }
    teammates_named_by(world, agent_id, event).into_iter().for_each(|id| mark_agent_waiting(world, WaitingMark { agent_id: id, awaiting_input: false }));
}

struct WaitingMark {
    agent_id: AgentId,
    /// true：停下來等使用者（「等待輸入」）；false：回合完成（「完成」）。
    awaiting_input: bool,
}

/// 轉成等待：清掉前景工具（保留背景 agent）、取消計時器、通知前端。跟對話紀錄的 turn_duration 處理相同。
fn mark_agent_waiting(world: &mut World, mark: WaitingMark) {
    let agent_id = mark.agent_id;
    cancel_waiting_timer(world, TimerTarget { agent_id, locate: main_store });
    cancel_permission_timer(world, TimerTarget { agent_id, locate: main_store });
    let parent_tools = subagent_tool_set(world.provider.as_ref());
    let foreground: Vec<String> = world
        .store
        .get(agent_id)
        .map(|agent| agent.active_tool_ids.iter().filter(|id| !agent.background_spawns.contains_key(*id)).cloned().collect())
        .unwrap_or_default();
    foreground.into_iter().for_each(|tool_id| {
        let Some(agent) = world.store.get_mut(agent_id) else { return };
        agent.active_tool_ids.shift_remove(&tool_id);
        agent.active_tool_statuses.shift_remove(&tool_id);
        let tool_name = agent.active_tool_names.shift_remove(&tool_id);
        if !tool_name.is_some_and(|name| parent_tools.contains(&name)) {
            return;
        }
        agent.active_subagent_tool_ids.shift_remove(&tool_id);
        agent.active_subagent_tool_names.shift_remove(&tool_id);
        // 前景 spawn 在 Stop 時沒有 tool_result 就被丟掉：也要停掉它的影子監看，不然會留到 sessionEnd。
        emit(world, LifecycleEvent::BackgroundAgentCompleted(BackgroundAgentCompleted { lead_agent_id: agent_id, tool_use_id: tool_id }));
    });
    // 回合結束一律送 agentToolsClear（即使工具都已經被 tool_result 清掉），不然子角色與允許泡泡會殘留。
    world.store.broadcast(ServerMessage::AgentToolsClear { id: agent_id });
    resend_background_tools(world, agent_id);
    let Some(agent) = world.store.get_mut(agent_id) else { return };
    agent.is_waiting = true;
    agent.usage_limit = None;
    agent.turn_active = false;
    agent.permission_sent = false;
    agent.had_tools_in_turn = false;
    agent.current_hook_tool_id = None;
    world.store.broadcast(ServerMessage::AgentStatus {
        id: agent_id,
        status: AgentActivityStatus::Waiting,
        awaiting_input: Some(mark.awaiting_input),
    });
}

/// 清除後把背景 agent 的工具送回去。toolName 與 runInBackground 一定要帶，前端才認得是子 agent spawn、重建子角色；
/// 已經升格成自己角色的跳過。
fn resend_background_tools(world: &mut World, agent_id: AgentId) {
    let Some(agent) = world.store.get(agent_id) else { return };
    let messages: Vec<ServerMessage> = agent
        .background_spawns
        .keys()
        .filter(|tool_id| !has_promoted_background_agent(world.store.agents(), agent_id, tool_id))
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
        .collect();
    messages.into_iter().for_each(|message| world.store.broadcast(message));
}

#[cfg(test)]
mod tests;
