//! 沒名字的背景 agent（子 agent）的對話紀錄監看：`subagentWatch.ts`。
//!
//! 用一個影子 store（`AgentStateStore::new_shadow(SHADOW_ID_BASE)`）：裡面的 agent 照常被解析器驅動，但不存檔、
//! 不顯示成角色。影子 store 的廣播進待送匣，由 [`flush`] 取出翻譯成主 store 的 `subagentToolStart`／
//! `subagentToolDone`／`subagentToolPermission`（以「lead id＋spawn 的 tool_use id」為 key，跟前端子角色用的 key
//! 相同）。協定不用改。
//!
//! 什麼時候翻譯：TS 在影子 store 廣播的當下就同步翻譯。這裡讀新行之後立刻 [`flush`]；計時器（等待、允許、延遲的
//! done）到期時是在 core 的計時器裡廣播，看不到結尾，所以 [`shadow_store`] 這個 locator 每次被呼叫都在 World 的
//! 佇列排一次 [`flush`]——那個計時器工作一結束就翻譯（`flush` 沒東西時什麼都不做）。

use std::path::Path;

use indexmap::{IndexMap, IndexSet};

use crate::core::agent::{AgentInit, AgentState};
use crate::core::messages::{AgentActivityStatus, AgentId, ServerMessage};
use crate::core::path_key::paths_match;
use crate::core::store::AgentStateStore;
use crate::core::timers::{cancel_permission_timer, cancel_waiting_timer, AgentTimers, TimerTarget};
use crate::core::world::World;

use super::watcher::{self, ReadNewLines, WatchTranscript};

/// 影子 agent 的 id 從這裡開始，遠大於任何真的 agent id（見 parser 的說明）。
pub const SHADOW_ID_BASE: AgentId = 1_000_000;

#[derive(Debug, Clone, PartialEq, Eq)]
struct SubKey {
    lead_id: AgentId,
    spawn_tool_use_id: String,
}

/// 放在 `TranscriptState` 裡：影子 store、它的計時器、影子 id → (lead, spawn tool) 的對照、每個影子 agent 進行中的工具。
pub struct ShadowWatch {
    pub(crate) store: AgentStateStore,
    pub(crate) timers: AgentTimers,
    sub_keys: IndexMap<AgentId, SubKey>,
    live_tool_ids: IndexMap<AgentId, IndexSet<String>>,
}

impl ShadowWatch {
    pub(crate) fn new() -> Self {
        Self {
            store: AgentStateStore::new_shadow(SHADOW_ID_BASE),
            timers: AgentTimers::default(),
            sub_keys: IndexMap::new(),
            live_tool_ids: IndexMap::new(),
        }
    }
}

/// 影子 store 的 locator（給解析器與計時器）。順便排一次翻譯，見模組說明。
pub fn shadow_store(world: &mut World) -> (&mut AgentStateStore, &mut AgentTimers) {
    // World 已經停了就沒有要翻譯給誰了。
    let _ = world.handle().exec(flush);
    let shadow = &mut world.transcript.shadow;
    (&mut shadow.store, &mut shadow.timers)
}

#[derive(Clone, Copy)]
pub struct WatchSubagent<'a> {
    pub lead_id: AgentId,
    pub jsonl_path: &'a Path,
    pub tool_use_id: &'a str,
}

/// 開始監看一個子 agent 的對話紀錄（呼叫端已確認沒在監看）。從頭讀：sidecar 通常很小。
pub fn watch_subagent(world: &mut World, request: WatchSubagent<'_>) {
    let Some(lead) = world.store.get(request.lead_id) else { return };
    let now = world.scheduler.now_ms();
    let shadow = &mut world.transcript.shadow;
    let id = shadow.store.next_agent_id;
    shadow.store.next_agent_id += 1;
    let agent = AgentState {
        last_data_at: now,
        lead_agent_id: Some(request.lead_id),
        spawn_tool_use_id: Some(request.tool_use_id.to_owned()),
        ..AgentState::new(AgentInit {
            id,
            session_id: lead.session_id.clone(),
            project_dir: lead.project_dir.clone(),
            jsonl_file: request.jsonl_path.to_string_lossy().into_owned(),
            is_external: true,
        })
    };
    shadow.sub_keys.insert(id, SubKey { lead_id: request.lead_id, spawn_tool_use_id: request.tool_use_id.to_owned() });
    shadow.store.insert(agent);
    eprintln!(
        "[Pixel Agents] Watching background sub-agent transcript for lead Agent {} ({})",
        request.lead_id, request.tool_use_id
    );
    watcher::start_file_watching(world, WatchTranscript { agent_id: id, path: request.jsonl_path, locate: shadow_store });
    watcher::read_new_lines(world, ReadNewLines { agent_id: id, locate: shadow_store });
}

/// 掃描器去重用：這份對話紀錄是否已經在監看。
pub fn is_watching(world: &World, jsonl_path: &Path) -> bool {
    let path = jsonl_path.to_string_lossy();
    world.transcript.shadow.store.agents().values().any(|agent| paths_match(&agent.jsonl_file, &path))
}

#[derive(Debug, Clone, Copy)]
pub struct SpawnKey<'a> {
    pub lead_id: AgentId,
    pub tool_use_id: &'a str,
}

/// 停止第一個符合的監看。
pub fn remove_by_spawn(world: &mut World, key: SpawnKey<'_>) {
    let found = world
        .transcript
        .shadow
        .sub_keys
        .iter()
        .find(|(_, sub)| sub.lead_id == key.lead_id && sub.spawn_tool_use_id == key.tool_use_id)
        .map(|(id, _)| *id);
    if let Some(id) = found {
        remove(world, id);
    }
}

pub fn remove_by_lead(world: &mut World, lead_id: AgentId) {
    let ids: Vec<AgentId> =
        world.transcript.shadow.sub_keys.iter().filter(|(_, sub)| sub.lead_id == lead_id).map(|(id, _)| *id).collect();
    ids.into_iter().for_each(|id| remove(world, id));
}

/// 全部停掉（server 關閉）。
pub(crate) fn dispose(world: &mut World) {
    let ids: Vec<AgentId> = world.transcript.shadow.sub_keys.keys().copied().collect();
    ids.into_iter().for_each(|id| remove(world, id));
}

fn remove(world: &mut World, id: AgentId) {
    watcher::stop_file_watching(world, id);
    let target = TimerTarget { agent_id: id, locate: shadow_store };
    cancel_waiting_timer(world, target);
    cancel_permission_timer(world, target);
    let shadow = &mut world.transcript.shadow;
    shadow.sub_keys.shift_remove(&id);
    shadow.live_tool_ids.shift_remove(&id);
    shadow.store.remove(id);
    // 已經在待送匣的廣播屬於被移除的 agent，翻譯時找不到 key 會被丟掉（跟 TS 一樣）。
}

/// 取出影子 store 的廣播，翻譯成主 store 的子角色訊息。
pub(crate) fn flush(world: &mut World) {
    let messages = world.transcript.shadow.store.bus().drain_outbox();
    let translated: Vec<ServerMessage> =
        messages.into_iter().flat_map(|message| translate(&mut world.transcript.shadow, message)).collect();
    translated.into_iter().for_each(|message| world.store.broadcast(message));
}

fn translate(shadow: &mut ShadowWatch, message: ServerMessage) -> Vec<ServerMessage> {
    let shadow_id = message_agent_id(&message);
    let Some(key) = shadow_id.and_then(|id| shadow.sub_keys.get(&id)).cloned() else { return Vec::new() };
    let Some(shadow_id) = shadow_id else { return Vec::new() };
    let SubKey { lead_id, spawn_tool_use_id } = key;
    match message {
        ServerMessage::AgentToolStart { tool_id, status, .. } => {
            shadow.live_tool_ids.entry(shadow_id).or_default().insert(tool_id.clone());
            vec![ServerMessage::SubagentToolStart { id: lead_id, parent_tool_id: spawn_tool_use_id, tool_id, status }]
        }
        ServerMessage::AgentToolsClear { .. } => finish_sub_turn(shadow, FinishSubTurn { shadow_id, lead_id, spawn_tool_use_id }),
        ServerMessage::AgentStatus { status: AgentActivityStatus::Waiting, .. } => {
            finish_sub_turn(shadow, FinishSubTurn { shadow_id, lead_id, spawn_tool_use_id })
        }
        ServerMessage::AgentToolPermission { .. } => {
            vec![ServerMessage::SubagentToolPermission { id: lead_id, parent_tool_id: spawn_tool_use_id }]
        }
        _ => Vec::new(),
    }
}

fn message_agent_id(message: &ServerMessage) -> Option<AgentId> {
    match message {
        ServerMessage::AgentToolStart { id, .. }
        | ServerMessage::AgentToolsClear { id }
        | ServerMessage::AgentStatus { id, .. }
        | ServerMessage::AgentToolPermission { id } => Some(*id),
        _ => None,
    }
}

struct FinishSubTurn {
    shadow_id: AgentId,
    lead_id: AgentId,
    spawn_tool_use_id: String,
}

/// 影子 agent 的一輪結束：還在跑的子工具一次送完 done，子角色在兩輪之間才會閒下來。
fn finish_sub_turn(shadow: &mut ShadowWatch, finish: FinishSubTurn) -> Vec<ServerMessage> {
    let Some(live) = shadow.live_tool_ids.get_mut(&finish.shadow_id) else { return Vec::new() };
    live.drain(..)
        .map(|tool_id| ServerMessage::SubagentToolDone {
            id: finish.lead_id,
            parent_tool_id: finish.spawn_tool_use_id.clone(),
            tool_id,
        })
        .collect()
}
