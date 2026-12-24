//! agent 生命週期：`agentRuntime.ts`＋`agentPersistence.ts` 的 `restoredAgentInit`。
//!
//! TS 的 AgentRuntime 在建構時把 fileWatcher、transcriptParser、hookEventHandler 用 callback 互相接起來；
//! 這裡沒有 callback：hooks 區塊直接呼叫下面的 `on_*`，watcher／parser 直接呼叫 `remove_agent` 等函式。
//! 各函式的行為照 TS 同名方法（`removeAgent`、`removeTeammate`、`closeAgent`……），log 文字也照搬（除錯時好對照）。
//!
//! 計時器：等待／允許計時器用 `core::timers`（locator 是 `core::timers::main_store`）；移除 agent 時要一併取消
//! 它的計時器、監看與「等對話紀錄出現」的工作。

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::core::agent::{is_persisted_spawn_child, AgentInit, AgentState};
use crate::core::constants::PAUSED_SPAWN_CHECK_INTERVAL_MS;
use crate::core::messages::{AgentId, ServerMessage};
use crate::core::path_key::paths_match;
use crate::core::provider::{DiscoverTeammatesRequest, TeamProvider};
use crate::core::schemas::PersistedAgent;
use crate::core::timers::{cancel_permission_timer, cancel_waiting_timer, main_store, TimerTarget};
use crate::core::world::World;
use crate::persistence::conversations::{carry_conversation_look, CarryLook};
use crate::persistence::display_names::{move_session_name, SessionMove};

use super::dismissal::At;
use super::links;
use super::parser::{end_background_spawn, BackgroundAgentCompleted, EndBackgroundSpawn};
use super::spawns::{paused_spawn_fate, restore_background_spawns, still_running_spawns, PausedSpawn, PausedSpawnFate, StillRunning};
use super::subagents::{self, SpawnKey};
use super::watcher::{self, EndedQuery, HookAdoption, TeammateScan, WatchTranscript};

// ── hooks 區塊呼叫的生命週期反應（TS 的 SessionLifecycleCallbacks）──

/// hook 收到一個還沒有 agent 的 session。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalSession {
    pub session_id: String,
    pub transcript_path: Option<PathBuf>,
    pub cwd: PathBuf,
}

/// 外部 session（工坊外開的 Claude）：是已追蹤的 lead 的隊友就接成隊友；否則專案有追蹤或開了「看所有 session」才認領。
pub fn on_external_session_detected(world: &mut World, session: ExternalSession) {
    let project_dir = session.transcript_path.as_deref().and_then(Path::parent).map(Path::to_path_buf).unwrap_or_else(|| session.cwd.clone());
    if let Some(transcript) = session.transcript_path.as_deref() {
        if attach_teammate_session(world, AttachTeammate { session_id: &session.session_id, transcript }) {
            return;
        }
    }
    if !watcher::is_tracked_project_dir(world, &project_dir) && !world.transcript.settings.watch_all_sessions {
        eprintln!(
            "[Pixel Agents] Hook: external session {}... not adopted (project untracked, Watch All Sessions off)",
            short_id(&session.session_id)
        );
        return;
    }
    watcher::adopt_external_session_from_hook(
        world,
        HookAdoption { session_id: &session.session_id, transcript_path: session.transcript_path.as_deref(), cwd: &session.cwd },
    );
}

fn short_id(session_id: &str) -> &str {
    session_id.char_indices().nth(8).map_or(session_id, |(at, _)| &session_id[..at])
}

struct AttachTeammate<'a> {
    session_id: &'a str,
    transcript: &'a Path,
}

/// 已追蹤的 lead 的隊友 session：直接接成隊友（不管「看所有 session」：追蹤 lead 就是同意看它的團隊）。
/// 回傳是否已經由團隊探索接走（舊式 tmux 隊友探索找不到，照一般外部 session 認領，之後從紀錄標籤認出自己）。
fn attach_teammate_session(world: &mut World, attach: AttachTeammate<'_>) -> bool {
    let provider = world.provider.clone();
    let Some(meta) = provider.team().and_then(|team| team.team_metadata_for_session(attach.transcript)) else { return false };
    if meta.team_name.is_empty() || meta.agent_name.as_deref().unwrap_or("").is_empty() {
        return false;
    }
    let lead = world
        .store
        .agents()
        .iter()
        .find(|(_, a)| a.team_name.as_deref() == Some(meta.team_name.as_str()) && a.lead_agent_id.is_none())
        .map(|(id, a)| TeammateScan { project_dir: a.project_dir.clone(), session_id: a.session_id.clone(), parent_id: id });
    if let Some(scan) = lead {
        eprintln!(
            "[Pixel Agents] Hook: session {}... is teammate \"{}\" of Agent {}, attaching",
            short_id(attach.session_id),
            meta.agent_name.as_deref().unwrap_or(""),
            scan.parent_id
        );
        watcher::scan_for_teammate_files(world, &scan);
    }
    let transcript = attach.transcript.to_string_lossy();
    world.store.agents().values().any(|a| paths_match(&a.jsonl_file, &transcript))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionClear {
    pub agent_id: AgentId,
    pub new_session_id: String,
    pub new_transcript_path: Option<PathBuf>,
    /// 名字、外觀這些「屬於 agent」的東西要不要跟到新的 session：`/clear` 是同一個 agent 重新開始，要；
    /// `/resume` 是換成另一段對話，不要。
    pub is_clear: bool,
}

/// `/clear`：agent 換到新的對話紀錄與 session id（重新登記 hook 路由）。
/// 跟 TS 一樣：有新對話紀錄時，換檔已經把 sessionId 改成新檔名，所以取消登記的是新檔名那個 id（通常就是新的 session id）。
pub fn on_session_clear(world: &mut World, clear: SessionClear) {
    // 換檔會先把 session id 改掉，原本的要在這裡就記下來
    let Some(from) = world.store.get(clear.agent_id).map(|agent| agent.session_id.clone()) else { return };
    if let Some(path) = &clear.new_transcript_path {
        let file = path.to_string_lossy().into_owned();
        world.transcript.known_jsonl_files.insert(&file);
        watcher::reassign_agent_to_file(world, clear.agent_id, &file);
    }
    let Some(old_session) = world.store.get(clear.agent_id).map(|a| a.session_id.clone()) else { return };
    links::unregister_session(world, &old_session);
    if let Some(agent) = world.store.get_mut(clear.agent_id) {
        agent.session_id = clear.new_session_id.clone();
    }
    links::register_session(world, &clear.new_session_id, clear.agent_id);
    world.store.broadcast(ServerMessage::AgentSessionChanged {
        agent_id: clear.agent_id,
        previous_session_id: from.clone(),
        session_id: clear.new_session_id.clone(),
        is_clear: clear.is_clear,
    });
    if !clear.is_clear {
        return;
    }
    carry_conversation_look(CarryLook { paths: &world.paths, from: &from, to: &clear.new_session_id });
    // 要等 agent 換到新 session 之後才搬：搬完會廣播每個 agent 目前的名字
    if let Err(error) = move_session_name(world, SessionMove { from: &from, to: &clear.new_session_id }) {
        eprintln!("[Pixel Agents] Agent {} 的名字沒有跟著換 session：{error}", clear.agent_id);
    }
}

/// `--resume`：這份對話紀錄可以再被認領（清掉 dismiss 與啟動時記下的修改時間）。
pub fn on_session_resume(world: &mut World, transcript_path: &Path) {
    world.transcript.dismissal.clear_dismissal(transcript_path);
    world.transcript.dismissal.clear_seeded_mtime(transcript_path);
    world.transcript.known_jsonl_files.remove(&transcript_path.to_string_lossy());
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionEnd {
    pub agent_id: AgentId,
    pub reason: String,
}

/// SessionEnd：dismiss 對話紀錄、移除隊友與子 agent；外部 agent 連自己一起移除。
/// `reason` 在 TS 這一層沒有用到（clear／resume 的寬限由 hooks 區塊處理）。
pub fn on_session_end(world: &mut World, end: SessionEnd) {
    let Some(agent) = world.store.get(end.agent_id).cloned() else { return };
    let now = world.scheduler.now_ms();
    let file = Path::new(&agent.jsonl_file);
    world.transcript.dismissal.clear_seeded_mtime(file);
    world.transcript.dismissal.dismiss(At { path: file, now });
    // 真的團隊 lead 與背景隊友的 lead（有子角色但沒有 teamName）都適用；沒有隊友時什麼都不做。
    remove_teammates(world, end.agent_id);
    // 沒名字的背景 spawn 也跟著 lead 的 session 結束。
    subagents::remove_by_lead(world, end.agent_id);
    if agent.is_external {
        links::unregister_session(world, &agent.session_id);
        remove_agent(world, end.agent_id);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeammateDetected {
    pub parent_agent_id: AgentId,
    pub session_id: String,
    pub agent_type: String,
}

/// lead 產生了隊友：掃描隊友的對話紀錄（inline 隊友不登記 hook 路由：它們跟 lead 共用 session id）。
pub fn on_teammate_detected(world: &mut World, detected: TeammateDetected) {
    let Some(project_dir) = world.store.get(detected.parent_agent_id).map(|a| a.project_dir.clone()) else { return };
    watcher::scan_for_teammate_files(
        world,
        &TeammateScan { project_dir, session_id: detected.session_id, parent_id: detected.parent_agent_id },
    );
}

pub fn on_teammate_removed(world: &mut World, teammate_id: AgentId) {
    remove_teammate(world, RemoveTeammate { teammate_id, source: "hooks" });
}

// ── parser 呼叫的反應（TS 的 setBackgroundAgentDetectedCallback 等）──

/// lead 的 tool_result 回報背景 agent 啟動：先存檔（重開後完成通知才對得上），再依 sidecar 名字分類。
pub(crate) fn on_background_agent_detected(world: &mut World, lead_id: AgentId) {
    world.store.persist();
    watcher::scan_for_background_agent_files(world, lead_id);
}

/// spawn 工具結束：移除它升格成的隊友角色、停止影子監看、存檔（存檔裡不再列出這個 spawn；server 沒在跑時寫入的
/// 完成通知由還原時的 `still_running_spawns` 補上）。
pub(crate) fn on_background_agent_completed(world: &mut World, completed: &BackgroundAgentCompleted) {
    let teammate = world
        .store
        .agents()
        .iter()
        .find(|(_, a)| {
            a.lead_agent_id == Some(completed.lead_agent_id) && a.spawn_tool_use_id.as_deref() == Some(completed.tool_use_id.as_str())
        })
        .map(|(id, _)| id);
    if let Some(teammate_id) = teammate {
        remove_teammate(world, RemoveTeammate { teammate_id, source: "background-complete" });
    }
    subagents::remove_by_spawn(world, SpawnKey { lead_id: completed.lead_agent_id, tool_use_id: &completed.tool_use_id });
    world.store.persist();
}

pub(crate) struct TeamSwitch {
    pub lead_id: AgentId,
    pub previous_team: String,
}

/// 接續的 lead 又產生隊友：它屬於新的隱含團隊，舊團隊的隊友作廢。升格的匿名背景 agent（沒有 teamName）不動。
pub(crate) fn on_team_switch(world: &mut World, switch: TeamSwitch) {
    let stale: Vec<AgentId> = world
        .store
        .agents()
        .iter()
        .filter(|(_, a)| a.lead_agent_id == Some(switch.lead_id) && a.team_name.as_deref() == Some(switch.previous_team.as_str()))
        .map(|(id, _)| id)
        .collect();
    stale.into_iter().for_each(|teammate_id| remove_teammate(world, RemoveTeammate { teammate_id, source: "team-switch" }));
}

// ── 移除 ──

/// 停止監看、取消計時器、從 store 移除並存檔。
pub fn remove_agent(world: &mut World, agent_id: AgentId) {
    if !world.store.has(agent_id) {
        return;
    }
    stop_watching(world, agent_id);
    world.store.remove(agent_id);
    world.store.persist();
}

/// 停掉 agent 的監看與計時器，agent 留在 store。
fn stop_watching(world: &mut World, agent_id: AgentId) {
    watcher::stop_file_watching(world, agent_id);
    let target = TimerTarget { agent_id, locate: main_store };
    cancel_waiting_timer(world, target);
    cancel_permission_timer(world, target);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveTeammate {
    pub teammate_id: AgentId,
    /// 只用於 log（'team-config'、'hooks'、'background-complete'、'team-switch'）。
    pub source: &'static str,
}

/// 移除一個隊友；團隊沒人了就拿掉 lead 的 LEAD 標記（teamName 保留）。
pub fn remove_teammate(world: &mut World, request: RemoveTeammate) {
    let Some(agent) = world.store.get(request.teammate_id).cloned() else { return };
    eprintln!("[Pixel Agents] Removing teammate {} (source: {})", request.teammate_id, request.source);
    let now = world.scheduler.now_ms();
    world.transcript.dismissal.dismiss(At { path: Path::new(&agent.jsonl_file), now });
    // 背景隊友跟 lead 共用 session id；取消登記會把 lead 自己踢出路由。
    if agent.spawn_tool_use_id.is_none() {
        links::unregister_session(world, &agent.session_id);
    }
    remove_agent(world, request.teammate_id);
    if let Some(lead_id) = agent.lead_agent_id {
        demote_lead_if_team_empty(world, lead_id);
    }
}

/// 最後一個隊友離開時拿掉 LEAD 標記。teamName 保留：同一代晚到的隊友還要靠它探索。
fn demote_lead_if_team_empty(world: &mut World, lead_id: AgentId) {
    let (agents, bus) = world.store.parts_mut();
    let has_teammates = agents.values().any(|a| a.lead_agent_id == Some(lead_id));
    let Some(lead) = agents.get_mut(lead_id).filter(|lead| lead.is_team_lead == Some(true)) else { return };
    if has_teammates {
        return;
    }
    lead.is_team_lead = None;
    bus.broadcast(ServerMessage::AgentTeamInfo {
        id: lead_id,
        team_name: lead.team_name.clone(),
        agent_name: lead.agent_name.clone(),
        is_team_lead: None,
        lead_agent_id: lead.lead_agent_id,
        team_uses_tmux: None,
    });
    world.store.persist();
}

pub fn remove_teammates(world: &mut World, lead_id: AgentId) {
    let teammates: Vec<AgentId> =
        world.store.agents().iter().filter(|(_, a)| a.lead_agent_id == Some(lead_id)).map(|(id, _)| id).collect();
    let now = world.scheduler.now_ms();
    teammates.into_iter().for_each(|id| {
        let Some(agent) = world.store.get(id).cloned() else { return };
        eprintln!("[Pixel Agents] Removing teammate {id} (lead {lead_id} closed)");
        world.transcript.dismissal.dismiss(At { path: Path::new(&agent.jsonl_file), now });
        if agent.spawn_tool_use_id.is_none() {
            links::unregister_session(world, &agent.session_id);
        }
        remove_agent(world, id);
    });
}

/// 使用者（或程序結束）關掉 agent：先移除隊友與子 agent，dismiss 對話紀錄，再移除自己。
/// 順序：先孩子——lead 不在了就沒有東西找得到它們（之後的 sessionEnd 對不到任何 agent）。
pub fn close_agent(world: &mut World, agent_id: AgentId) {
    let Some(file) = world.store.get(agent_id).map(|a| a.jsonl_file.clone()) else { return };
    remove_teammates(world, agent_id);
    subagents::remove_by_lead(world, agent_id);
    let now = world.scheduler.now_ms();
    world.transcript.dismissal.dismiss(At { path: Path::new(&file), now });
    remove_agent(world, agent_id);
}

// ── 掃描 ──

/// 專案資料夾的掃描（種下現有的對話紀錄、每秒的隊友／背景 agent 掃描）。
pub fn start_project_scan(world: &mut World, project_dir: &Path) {
    watcher::ensure_project_scan(world, &project_dir.to_string_lossy());
}

/// 外部 session 的掃描（其他終端機開的 Claude）。重複呼叫不會開第二個。TS 的 `projectDir` 參數沒有用到
/// （掃描的是所有已追蹤的資料夾）。
pub fn start_external_scanning(world: &mut World, project_dir: &Path) {
    let _ = project_dir;
    watcher::start_external_session_scanning(world);
}

/// stale 檢查（對話紀錄被刪掉）、ended 檢查（CLI 程序結束）、暫停的背景 agent 檢查。重複呼叫不會開第二組。
/// 後兩個不管 hook 開不開都要跑：被殺掉的 CLI 不會送 SessionEnd，暫停的背景 agent 消失也沒有 hook 會說。
pub fn start_stale_check(world: &mut World) {
    if world.transcript.scans.stale.is_some() {
        return;
    }
    watcher::start_checks(world);
    let timer = world.scheduler.every(PAUSED_SPAWN_CHECK_INTERVAL_MS, end_quiet_paused_spawns);
    world.transcript.scans.paused_spawns = Some(timer);
}

/// 每個 lead 暫停中的背景 spawn（最後一則通知是 interim）看它自己的對話紀錄：之後有寫入就取消暫停，
/// 安靜太久就結束（`paused_spawn_fate`）。
pub(crate) fn end_quiet_paused_spawns(world: &mut World) {
    let now = world.scheduler.now_ms();
    let provider = world.provider.clone();
    let leads: Vec<AgentId> = world
        .store
        .agents()
        .iter()
        .filter(|(_, a)| a.background_spawns.values().any(|s| s.paused_at.is_some()))
        .map(|(id, _)| id)
        .collect();
    leads.into_iter().for_each(|lead_id| {
        let Some(lead) = world.store.get(lead_id).cloned() else { return };
        let sidecars = match provider.team() {
            Some(team) if !lead.session_id.is_empty() && !lead.project_dir.is_empty() => team.discover_teammates(&DiscoverTeammatesRequest {
                project_dir: Path::new(&lead.project_dir),
                lead_session_id: &lead.session_id,
                team_name: None,
            }),
            _ => Vec::new(),
        };
        lead.background_spawns.iter().for_each(|(tool_id, spawn)| {
            let Some(paused_at) = spawn.paused_at else { return };
            let sidecar = sidecars.iter().find(|e| {
                (spawn.task_id.is_some() && e.task_id == spawn.task_id) || e.tool_use_id.as_deref() == Some(tool_id.as_str())
            });
            // 找不到就跟一直沒寫一樣安靜。
            let written_at = sidecar.and_then(|s| watcher::mtime_ms(&s.jsonl_path.to_string_lossy()));
            match paused_spawn_fate(PausedSpawn { paused_at, transcript_written_at: written_at, now }) {
                PausedSpawnFate::Resumed => {
                    if let Some(spawn) = world.store.get_mut(lead_id).and_then(|l| l.background_spawns.get_mut(tool_id)) {
                        spawn.paused_at = None;
                    }
                }
                PausedSpawnFate::Ended => end_background_spawn(world, EndBackgroundSpawn { agent_id: lead_id, tool_id, locate: main_store }),
                PausedSpawnFate::Paused => {}
            }
        });
    });
}

// ── 還原 ──

/// 從存檔還原外部 agent（只有外部的：server 開的 PTY 跟著上一個 server 一起結束了）。
/// 已結束的 session、背景 agent 的子角色、對話紀錄不存在的都跳過；更新 `next_agent_id`；存檔。
pub fn restore_external_agents(world: &mut World) {
    if world.store.adapter().is_none() {
        return;
    }
    let persisted = world.store.load_persisted_agents();
    if persisted.is_empty() {
        return;
    }
    // server 沒在看的時候結束的 session 不還原。存檔裡每個 agent 的 session 都算有人認領。
    let live = world.provider.live_sessions();
    let claimed: BTreeSet<String> = persisted.iter().map(|p| p.session_id.clone().unwrap_or_default()).collect();
    let max_id = persisted.iter().fold(0, |max_id, p| {
        let restored = restore_one(world, RestoreOne { persisted: p, live: live.as_deref(), claimed: &claimed });
        if restored {
            max_id.max(p.id)
        } else {
            max_id
        }
    });
    if max_id >= world.store.next_agent_id {
        world.store.next_agent_id = max_id + 1;
    }
    world.store.persist();
}

struct RestoreOne<'a> {
    persisted: &'a PersistedAgent,
    live: Option<&'a [crate::core::provider::LiveSession]>,
    claimed: &'a BTreeSet<String>,
}

/// 還原一個；回傳它的 id 是否算進 maxId（已在 store 的也算）。
fn restore_one(world: &mut World, restore: RestoreOne<'_>) -> bool {
    let p = restore.persisted;
    if p.is_external != Some(true) || is_persisted_spawn_child(p) || !Path::new(&p.jsonl_file).exists() {
        return false;
    }
    if world.store.has(p.id) {
        world.transcript.known_jsonl_files.insert(&p.jsonl_file);
        return true;
    }
    let session_id = p.session_id.as_deref().filter(|s| !s.is_empty());
    let ended = match (session_id, restore.live) {
        (Some(session_id), Some(live)) => {
            watcher::is_session_ended(EndedQuery { live, claimed: restore.claimed, session_id, project_dir: &p.project_dir })
        }
        _ => false,
    };
    if ended {
        return false;
    }
    let provider = world.provider.clone();
    let mut agent = restored_agent(RestoreAgent { persisted: p, is_external: true, team: provider.team() });
    links::assign_palette(world, &mut agent);
    let size = std::fs::metadata(&p.jsonl_file).map(|m| m.len());
    let id = agent.id;
    world.store.insert(agent);
    world.transcript.known_jsonl_files.insert(&p.jsonl_file);
    // stat 失敗就不監看（TS 也是）。
    if let Ok(size) = size {
        if let Some(agent) = world.store.get_mut(id) {
            agent.file_offset = size;
        }
        watcher::start_file_watching(world, WatchTranscript { agent_id: id, path: Path::new(&p.jsonl_file), locate: main_store });
    }
    let session_id = world.store.get(id).map(|a| a.session_id.clone()).unwrap_or_default();
    links::register_session(world, &session_id, id);
    let file_name = Path::new(&p.jsonl_file).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    eprintln!("[Pixel Agents] Restored external agent {id} -> {file_name}");
    true
}

// ── 停止 ──

/// 停掉所有掃描、監看、計時器，agent 與存檔保持原樣。
pub fn stop(world: &mut World) {
    links::dispose_hooks(world);
    subagents::dispose(world);
    let scans = std::mem::take(&mut world.transcript.scans);
    [scans.project, scans.external, scans.ended, scans.stale, scans.paused_spawns]
        .into_iter()
        .flatten()
        .for_each(|timer| world.scheduler.cancel(timer));
    let ids = world.store.agents().ids();
    ids.into_iter().for_each(|id| stop_watching(world, id));
    watcher::stop_all(world);
}

/// `stop` 再移除所有 agent（工坊關閉：終端機都結束了，下次啟動不該還原它們）。
pub fn dispose(world: &mut World) {
    stop(world);
    let ids = world.store.agents().ids();
    ids.into_iter().for_each(|id| remove_agent(world, id));
}

// ── 還原用的純計算 ──

#[derive(Clone, Copy)]
pub struct RestoreAgent<'a> {
    pub persisted: &'a PersistedAgent,
    pub is_external: bool,
    /// 用來讀對話紀錄裡的背景 agent 完成通知（沒有團隊功能的提供者傳 None）。
    pub team: Option<&'a dyn TeamProvider>,
}

/// 存檔 → AgentState（TS 的 `createAgentState({ ...restoredAgentInit(p), isExternal })`）。
/// - sessionId 缺少時用對話紀錄檔名（去掉 `.jsonl`）；directoryName 缺少時用舊欄位 folderName。
/// - 還在跑的背景 agent 才保留：用 [`super::spawns::still_running_spawns`] 過濾掉對話紀錄裡已經完成的
///   （server 沒在跑時寫入的完成通知，存檔沒機會更新）。會讀對話紀錄，所以只在 World 執行緒上呼叫。
///   沒寫時間的暫停通知用系統時鐘當暫停時間（這個函式拿不到 World 的時鐘；只影響 10 分鐘的結束判斷）。
/// - 有名字（agentName）的是隊友，絕不還原成 lead。
/// - 舊存檔的 clothesHue／hueShift（角度）轉成 repeat：0 度是 0，其他是 1。
pub fn restored_agent(request: RestoreAgent<'_>) -> AgentState {
    let p = request.persisted;
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
    let session_id = p.session_id.clone().filter(|s| !s.is_empty()).unwrap_or_else(|| watcher::session_id_of(&p.jsonl_file));
    let saved_spawns = restore_background_spawns(p);
    let background_spawns =
        still_running_spawns(StillRunning { spawns: &saved_spawns, transcript: Path::new(&p.jsonl_file), team: request.team, now });
    let has_agent_name = p.agent_name.as_deref().is_some_and(|n| !n.is_empty());
    AgentState {
        background_spawns,
        directory_name: p.directory_name.clone().or_else(|| p.folder_name.clone()),
        team_name: p.team_name.clone(),
        agent_name: p.agent_name.clone(),
        is_team_lead: if has_agent_name { None } else { p.is_team_lead },
        lead_agent_id: p.lead_agent_id,
        team_uses_tmux: p.team_uses_tmux,
        palette: p.palette,
        repeat: p.repeat.or_else(|| legacy_repeat(p.clothes_hue.or(p.hue_shift))),
        ..AgentState::new(AgentInit {
            id: p.id,
            session_id,
            project_dir: p.project_dir.clone(),
            jsonl_file: p.jsonl_file.clone(),
            is_external: request.is_external,
        })
    }
}

/// 舊存檔的外觀（角度）：分不出是哪個顏色了，只知道是不是重複的。
fn legacy_repeat(degrees: Option<f64>) -> Option<u32> {
    degrees.map(|d| if d == 0.0 { 0 } else { 1 })
}

#[cfg(test)]
mod tests;
