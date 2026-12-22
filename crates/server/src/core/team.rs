//! Lead＋隊友關係的純函式：`server/src/teamUtils.ts`。
//!
//! 「inline 隊友」跟 lead 同一個程序（沒有自己的終端機），hook 事件裡帶的是 lead 的 session_id，
//! 所以路由要把事件從 lead 轉給隊友；「tmux 隊友」有自己的 session_id，不用轉。

use super::agent::AgentState;
use super::messages::AgentId;
use super::store::Agents;

/// 是不是這個 lead 的 inline（非 tmux）隊友。
pub fn is_inline_teammate_of(agent: &AgentState, lead_id: AgentId) -> bool {
    agent.lead_agent_id == Some(lead_id) && agent.team_uses_tmux != Some(true)
}

/// lead 的所有 inline 隊友 id（依加入順序）。
pub fn inline_teammates(agents: &Agents, lead_id: AgentId) -> Vec<AgentId> {
    agents.iter().filter(|(_, agent)| is_inline_teammate_of(agent, lead_id)).map(|(id, _)| id).collect()
}

pub fn has_inline_teammates(agents: &Agents, lead_id: AgentId) -> bool {
    agents.values().any(|agent| is_inline_teammate_of(agent, lead_id))
}

/// lead 的這個背景 spawn 是否已經升格成自己的角色（有名字的背景隊友）。
/// 回合結束重送工具時要跳過它們，否則前端會在真角色旁邊再長出一個子角色。
/// 沒名字（被監看）的 spawn 在影子 store，不會在這裡出現——它們照常重送，讓子角色留著。
pub fn has_promoted_background_agent(agents: &Agents, lead_id: AgentId, tool_use_id: &str) -> bool {
    agents
        .values()
        .any(|agent| agent.lead_agent_id == Some(lead_id) && agent.spawn_tool_use_id.as_deref() == Some(tool_use_id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::agent::test_support::agent;
    use crate::core::store::AgentStateStore;

    fn teammate(id: AgentId, lead: AgentId, tmux: Option<bool>) -> AgentState {
        AgentState { lead_agent_id: Some(lead), team_uses_tmux: tmux, ..agent(id) }
    }

    #[test]
    fn inline_teammate_needs_matching_lead_and_no_tmux() {
        assert!(is_inline_teammate_of(&teammate(2, 1, Some(false)), 1));
        assert!(is_inline_teammate_of(&teammate(2, 1, None), 1));
        assert!(!is_inline_teammate_of(&teammate(2, 3, None), 1));
        assert!(!is_inline_teammate_of(&teammate(2, 1, Some(true)), 1));
        assert!(!is_inline_teammate_of(&agent(2), 1));
    }

    #[test]
    fn lists_only_inline_teammates_of_the_lead() {
        let mut store = AgentStateStore::new();
        store.insert(agent(1));
        store.insert(teammate(2, 1, None));
        store.insert(teammate(3, 1, Some(true)));
        store.insert(teammate(4, 9, None));
        store.insert(teammate(5, 1, Some(false)));
        assert_eq!(inline_teammates(store.agents(), 1), vec![2, 5]);
        assert!(inline_teammates(store.agents(), 7).is_empty());
        assert!(has_inline_teammates(store.agents(), 1));
        assert!(!has_inline_teammates(store.agents(), 9 + 100));
    }

    #[test]
    fn tmux_only_team_has_no_inline_teammates() {
        let mut store = AgentStateStore::new();
        store.insert(teammate(2, 1, Some(true)));
        assert!(!has_inline_teammates(store.agents(), 1));
    }

    #[test]
    fn promoted_background_agent_matches_lead_and_spawn_tool() {
        let mut store = AgentStateStore::new();
        store.insert(AgentState { spawn_tool_use_id: Some("toolu_a".into()), ..teammate(2, 1, None) });
        assert!(has_promoted_background_agent(store.agents(), 1, "toolu_a"));
        assert!(!has_promoted_background_agent(store.agents(), 1, "toolu_b"));
        assert!(!has_promoted_background_agent(store.agents(), 3, "toolu_a"));
    }
}
