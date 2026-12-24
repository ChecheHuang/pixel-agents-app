//! 回合狀態的計時器：`server/src/timerManager.ts`。
//!
//! - 等待計時器（猜測式）：對話紀錄一段時間沒動靜就當作這一輪結束（agentStatus waiting, awaitingInput false）。
//! - 允許計時器：工具開始後 7 秒還沒結束、而且不是豁免工具，就猜是在等使用者允許（agentToolPermission）。
//!
//! 主 store 與子 agent 監看的影子 store 都用這套計時器，所以函式不直接寫死 `world.store`，
//! 而是收一個 [`StoreLocator`]：給一個 `&mut World`，找出「哪個 store、哪組計時器」。主 store 用 [`main_store`]；
//! transcript 區塊的影子 store 自己提供一個 locator。用函式指標（不是 closure）是因為計時器到期的工作要能 `Send`
//! 到 World 執行緒，函式指標天生可以。

use std::collections::{BTreeSet, HashMap};

use super::agent::AgentState;
use super::constants::PERMISSION_TIMER_DELAY_MS;
use super::messages::{AgentActivityStatus, AgentId, ServerMessage};
use super::store::{AgentStateStore, Broadcaster};
use super::team::has_promoted_background_agent;
use super::world::{TimerId, World};

/// 每個 agent 一個等待計時器、一個允許計時器。
#[derive(Debug, Default)]
pub struct AgentTimers {
    waiting: HashMap<AgentId, TimerId>,
    permission: HashMap<AgentId, TimerId>,
}

impl AgentTimers {
    pub fn has_waiting(&self, id: AgentId) -> bool {
        self.waiting.contains_key(&id)
    }

    pub fn has_permission(&self, id: AgentId) -> bool {
        self.permission.contains_key(&id)
    }
}

/// 從 World 找出計時器要操作的 store 與計時器表。
pub type StoreLocator = fn(&mut World) -> (&mut AgentStateStore, &mut AgentTimers);

/// 主 store 的 locator。
pub fn main_store(world: &mut World) -> (&mut AgentStateStore, &mut AgentTimers) {
    (&mut world.store, &mut world.timers)
}

#[derive(Clone, Copy)]
pub struct TimerTarget {
    pub agent_id: AgentId,
    pub locate: StoreLocator,
}

pub fn cancel_waiting_timer(world: &mut World, target: TimerTarget) {
    let (_, timers) = (target.locate)(world);
    if let Some(timer) = timers.waiting.remove(&target.agent_id) {
        world.scheduler.cancel(timer);
    }
}

pub fn cancel_permission_timer(world: &mut World, target: TimerTarget) {
    let (_, timers) = (target.locate)(world);
    if let Some(timer) = timers.permission.remove(&target.agent_id) {
        world.scheduler.cancel(timer);
    }
}

#[derive(Clone, Copy)]
pub struct WaitingTimerRequest {
    pub target: TimerTarget,
    pub delay_ms: u64,
}

/// 重新開始等待計時器。到期時標記 waiting 並廣播（猜測式：這一輪沒有明確的閒置訊號，所以是「完成」不是「等你輸入」）。
pub fn start_waiting_timer(world: &mut World, request: WaitingTimerRequest) {
    let target = request.target;
    cancel_waiting_timer(world, target);
    let timer = world.scheduler.after(request.delay_ms, move |world| {
        let (store, timers) = (target.locate)(world);
        timers.waiting.remove(&target.agent_id);
        let (agents, bus) = store.parts_mut();
        if let Some(agent) = agents.get_mut(target.agent_id) {
            agent.is_waiting = true;
            agent.turn_active = false;
        }
        bus.broadcast(ServerMessage::AgentStatus {
            id: target.agent_id,
            status: AgentActivityStatus::Waiting,
            awaiting_input: Some(false),
        });
    });
    let (_, timers) = (target.locate)(world);
    timers.waiting.insert(target.agent_id, timer);
}

/// 重新開始允許計時器。到期時還有非豁免的工具（自己的或子 agent 的）在跑，就廣播「可能在等允許」。
pub fn start_permission_timer(world: &mut World, target: TimerTarget) {
    cancel_permission_timer(world, target);
    let exempt = world.provider.permission_exempt_tools().clone();
    let timer = world.scheduler.after(PERMISSION_TIMER_DELAY_MS, move |world| {
        let (store, timers) = (target.locate)(world);
        timers.permission.remove(&target.agent_id);
        let (agents, bus) = store.parts_mut();
        let Some(agent) = agents.get_mut(target.agent_id) else { return };
        let stuck = stuck_tools(agent, &exempt);
        if !stuck.has_non_exempt {
            return;
        }
        agent.permission_sent = true;
        eprintln!("[Pixel Agents] Timer: Agent {} - possible permission wait detected", target.agent_id);
        bus.broadcast(ServerMessage::AgentToolPermission { id: target.agent_id });
        stuck.subagent_parent_tool_ids.into_iter().for_each(|parent_tool_id| {
            bus.broadcast(ServerMessage::SubagentToolPermission { id: target.agent_id, parent_tool_id });
        });
    });
    let (_, timers) = (target.locate)(world);
    timers.permission.insert(target.agent_id, timer);
}

#[derive(Debug, PartialEq, Eq)]
struct StuckTools {
    has_non_exempt: bool,
    /// 有非豁免子工具在跑的子 agent（以 parentToolId 表示），依加入順序。
    subagent_parent_tool_ids: Vec<String>,
}

fn stuck_tools(agent: &AgentState, exempt: &BTreeSet<String>) -> StuckTools {
    let own = agent.active_tool_ids.iter().any(|tool_id| {
        let name = agent.active_tool_names.get(tool_id).map(String::as_str).unwrap_or("");
        !exempt.contains(name)
    });
    let subagent_parent_tool_ids: Vec<String> = agent
        .active_subagent_tool_names
        .iter()
        .filter(|(_, names)| names.values().any(|name| !exempt.contains(name)))
        .map(|(parent, _)| parent.clone())
        .collect();
    StuckTools { has_non_exempt: own || !subagent_parent_tool_ids.is_empty(), subagent_parent_tool_ids }
}

/// 新一輪開始（使用者送出訊息）：清掉前景工具與等待狀態、取消允許計時器，背景 agent 的工具保留並重送
/// （前端收到 agentToolsClear 會清掉全部，要靠重送把背景子角色長回來；已升格成角色的不送，免得多一個幽靈）。
pub fn clear_agent_activity(world: &mut World, target: TimerTarget) {
    let agent_id = target.agent_id;
    let exists = (target.locate)(world).0.has(agent_id);
    if !exists {
        return;
    }
    cancel_permission_timer(world, target);
    let (store, _) = (target.locate)(world);
    let (agents, bus) = store.parts_mut();
    let Some(agent) = agents.get_mut(agent_id) else { return };
    clear_foreground_tools(agent);
    agent.is_waiting = false;
    agent.usage_limit = None;
    agent.turn_active = true;
    agent.permission_sent = false;
    bus.broadcast(ServerMessage::AgentToolsClear { id: agent_id });
    resend_background_tools(ResendBackground { agents: store.agents(), bus: store.bus(), agent_id });
    store.broadcast(ServerMessage::AgentStatus { id: agent_id, status: AgentActivityStatus::Active, awaiting_input: None });
}

/// 背景 agent 的工具不清（它們跨回合存活）；子 agent 表以 parentToolId 為 key，刪不是 parent 的 key 不會怎樣。
fn clear_foreground_tools(agent: &mut AgentState) {
    let foreground: Vec<String> =
        agent.active_tool_ids.iter().filter(|id| !agent.background_spawns.contains_key(*id)).cloned().collect();
    foreground.iter().for_each(|tool_id| {
        agent.active_tool_ids.shift_remove(tool_id);
        agent.active_tool_statuses.shift_remove(tool_id);
        agent.active_tool_names.shift_remove(tool_id);
        agent.active_subagent_tool_ids.shift_remove(tool_id);
        agent.active_subagent_tool_names.shift_remove(tool_id);
    });
}

struct ResendBackground<'a> {
    agents: &'a super::store::Agents,
    bus: &'a Broadcaster,
    agent_id: AgentId,
}

/// toolName 與 runInBackground 一定要帶：沒有的話前端認不出這是子 agent 的 spawn，不會重建子角色。
fn resend_background_tools(request: ResendBackground<'_>) {
    let ResendBackground { agents, bus, agent_id } = request;
    let Some(agent) = agents.get(agent_id) else { return };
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
        .for_each(|message| bus.broadcast(message));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::agent::{test_support::agent, BackgroundSpawn};
    use crate::core::store::test_support::{received, subscribe};
    use crate::core::store::Access;
    use crate::core::world::test_support::test_world;
    use serde_json::json;

    fn target(agent_id: AgentId) -> TimerTarget {
        TimerTarget { agent_id, locate: main_store }
    }

    fn with_tool(mut a: AgentState, tool_id: &str, name: &str) -> AgentState {
        a.active_tool_ids.insert(tool_id.into());
        a.active_tool_statuses.insert(tool_id.into(), "Running".into());
        a.active_tool_names.insert(tool_id.into(), name.into());
        a
    }

    #[test]
    fn waiting_timer_marks_the_agent_done_after_the_delay() {
        let mut world = test_world();
        world.store.insert(AgentState { turn_active: true, ..agent(1) });
        let mut rx = subscribe(&world.store, Access::Privileged);
        start_waiting_timer(&mut world, WaitingTimerRequest { target: target(1), delay_ms: 5_000 });
        assert!(world.timers.has_waiting(1));
        world.advance_time(4_999);
        assert!(received(&mut rx).is_empty());
        world.advance_time(1);
        assert_eq!(received(&mut rx), vec![json!({ "type": "agentStatus", "id": 1, "status": "waiting", "awaitingInput": false })]);
        assert!(world.store.get(1).is_some_and(|a| a.is_waiting && !a.turn_active));
        assert!(!world.timers.has_waiting(1));
    }

    #[test]
    fn restarting_the_waiting_timer_postpones_it() {
        let mut world = test_world();
        world.store.insert(agent(1));
        let mut rx = subscribe(&world.store, Access::Privileged);
        start_waiting_timer(&mut world, WaitingTimerRequest { target: target(1), delay_ms: 1_000 });
        world.advance_time(800);
        start_waiting_timer(&mut world, WaitingTimerRequest { target: target(1), delay_ms: 1_000 });
        world.advance_time(800);
        assert!(received(&mut rx).is_empty());
        world.advance_time(200);
        assert_eq!(received(&mut rx).len(), 1);
    }

    #[test]
    fn cancelled_waiting_timer_never_fires() {
        let mut world = test_world();
        world.store.insert(agent(1));
        let mut rx = subscribe(&world.store, Access::Privileged);
        start_waiting_timer(&mut world, WaitingTimerRequest { target: target(1), delay_ms: 1_000 });
        cancel_waiting_timer(&mut world, target(1));
        world.advance_time(10_000);
        assert!(received(&mut rx).is_empty());
    }

    #[test]
    fn permission_timer_flags_non_exempt_tools_and_stuck_subagents() {
        let mut world = test_world();
        let mut a = with_tool(agent(1), "t1", "Bash");
        a.active_subagent_tool_names.insert("parent-ok".into(), [("s1".to_owned(), "Read".to_owned())].into_iter().collect());
        a.active_subagent_tool_names.insert("parent-stuck".into(), [("s2".to_owned(), "Bash".to_owned())].into_iter().collect());
        world.store.insert(a);
        let mut rx = subscribe(&world.store, Access::Privileged);
        start_permission_timer(&mut world, target(1));
        world.advance_time(PERMISSION_TIMER_DELAY_MS);
        assert_eq!(
            received(&mut rx),
            vec![
                json!({ "type": "agentToolPermission", "id": 1 }),
                json!({ "type": "subagentToolPermission", "id": 1, "parentToolId": "parent-stuck" }),
            ]
        );
        assert!(world.store.get(1).is_some_and(|a| a.permission_sent));
    }

    #[test]
    fn permission_timer_ignores_exempt_tools() {
        let mut world = test_world();
        world.store.insert(with_tool(agent(1), "t1", "Read"));
        let mut rx = subscribe(&world.store, Access::Privileged);
        start_permission_timer(&mut world, target(1));
        world.advance_time(PERMISSION_TIMER_DELAY_MS);
        assert!(received(&mut rx).is_empty());
        assert!(world.store.get(1).is_some_and(|a| !a.permission_sent));
    }

    #[test]
    fn permission_timer_for_a_removed_agent_does_nothing() {
        let mut world = test_world();
        world.store.insert(with_tool(agent(1), "t1", "Bash"));
        start_permission_timer(&mut world, target(1));
        world.store.remove(1);
        let mut rx = subscribe(&world.store, Access::Privileged);
        world.advance_time(PERMISSION_TIMER_DELAY_MS);
        assert!(received(&mut rx).is_empty());
    }

    #[test]
    fn clear_activity_keeps_and_resends_background_tools() {
        let mut world = test_world();
        let mut lead = with_tool(with_tool(agent(1), "fg", "Bash"), "bg", "Agent");
        lead.background_spawns.insert("bg".into(), BackgroundSpawn::default());
        lead.is_waiting = true;
        lead.permission_sent = true;
        world.store.insert(lead);
        start_permission_timer(&mut world, target(1));
        let mut rx = subscribe(&world.store, Access::Privileged);
        clear_agent_activity(&mut world, target(1));
        assert_eq!(
            received(&mut rx),
            vec![
                json!({ "type": "agentToolsClear", "id": 1 }),
                json!({ "type": "agentToolStart", "id": 1, "toolId": "bg", "status": "Running", "toolName": "Agent", "runInBackground": true }),
                json!({ "type": "agentStatus", "id": 1, "status": "active" }),
            ]
        );
        let a = world.store.get(1).expect("還在");
        assert_eq!(a.active_tool_ids.iter().collect::<Vec<_>>(), vec!["bg"]);
        assert!(!a.is_waiting && a.turn_active && !a.permission_sent);
        assert!(!world.timers.has_permission(1));
    }

    #[test]
    fn clear_activity_for_unknown_agent_is_silent() {
        let mut world = test_world();
        let mut rx = subscribe(&world.store, Access::Privileged);
        clear_agent_activity(&mut world, target(9));
        assert!(received(&mut rx).is_empty());
    }

    #[test]
    fn stuck_tools_treats_unnamed_tools_as_non_exempt() {
        let mut a = agent(1);
        a.active_tool_ids.insert("t".into());
        let exempt: BTreeSet<String> = ["Read".to_owned()].into_iter().collect();
        assert!(stuck_tools(&a, &exempt).has_non_exempt);
    }
}
