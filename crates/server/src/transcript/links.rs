//! 呼叫其他區塊的接縫：hooks 區塊的 session 路由、persistence 區塊的外觀分配。
//!
//! 正式建置直接呼叫那兩個區塊。單元測試時它們在這個 worktree 裡還是 `todo!()`，所以改成記錄呼叫
//! （[`LinkCall`]），外觀則給一個決定性的值（沒有外觀的給 palette 0、repeat 0），讓本區塊的測試能獨立跑。

use crate::core::agent::AgentState;
use crate::core::messages::AgentId;
use crate::core::world::World;

#[cfg(test)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum LinkCall {
    Register { session_id: String, agent_id: AgentId },
    Unregister { session_id: String },
    DisposeHooks,
}

/// TS 的 `registerAgent(sessionId, agentId)`：讓這個 session 的 hook 事件送到這個 agent。
#[cfg(not(test))]
pub(crate) fn register_session(world: &mut World, session_id: &str, agent_id: AgentId) {
    crate::hooks::register_session(world, crate::hooks::SessionAgent { session_id: session_id.to_owned(), agent_id });
}

#[cfg(test)]
pub(crate) fn register_session(world: &mut World, session_id: &str, agent_id: AgentId) {
    world.transcript.link_calls.push(LinkCall::Register { session_id: session_id.to_owned(), agent_id });
}

#[cfg(not(test))]
pub(crate) fn unregister_session(world: &mut World, session_id: &str) {
    crate::hooks::unregister_session(world, session_id);
}

#[cfg(test)]
pub(crate) fn unregister_session(world: &mut World, session_id: &str) {
    world.transcript.link_calls.push(LinkCall::Unregister { session_id: session_id.to_owned() });
}

#[cfg(not(test))]
pub(crate) fn dispose_hooks(world: &mut World) {
    crate::hooks::dispose(world);
}

#[cfg(test)]
pub(crate) fn dispose_hooks(world: &mut World) {
    world.transcript.link_calls.push(LinkCall::DisposeHooks);
}

/// TS 的 `assignPaletteIfNeeded(agent, store)`（認領、還原沒有指定外觀）。
#[cfg(not(test))]
pub(crate) fn assign_palette(world: &mut World, agent: &mut AgentState) {
    use crate::persistence::palette::{assign_palette_if_needed, AssignPalette, LaunchLook};
    assign_palette_if_needed(world, AssignPalette { agent, launch: LaunchLook::default() });
}

#[cfg(test)]
pub(crate) fn assign_palette(_world: &mut World, agent: &mut AgentState) {
    if agent.palette.is_none() {
        agent.palette = Some(0);
        agent.repeat = Some(0);
    }
}
