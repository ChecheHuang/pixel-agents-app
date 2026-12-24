//! 把 agent 目前的狀態重送給剛連上的前端：`server/src/agentActivityResend.ts`。
//!
//! 順序有意義（前端依序處理）：
//! 1. 團隊資訊（前端要先知道團隊，才知道工具訊息該給誰）
//! 2. 一般工具
//! 3. 背景工具（帶 runInBackground／isTeammateSpawn；已升格成角色的跳過，否則會多一個幽靈子角色）
//! 4. waiting 或 active（兩個工具之間沒有進行中的工具可以表示在忙；剛還原的 agent 是休息狀態）
//! 5. context 用量

use super::messages::{AgentActivityStatus, ServerMessage};
use super::store::Agents;
use super::team::has_promoted_background_agent;

/// 依上面的順序產生要送的訊息。純計算：呼叫端自己決定送去哪條連線。
pub fn agent_activity_messages(agents: &Agents) -> Vec<ServerMessage> {
    agents
        .iter()
        .flat_map(|(id, agent)| {
            // 衍生團隊（有名字的背景 spawn）有名字與 lead 連結但沒有 teamName，所以任一個團隊欄位就送。
            let team_info = (agent.team_name.is_some() || agent.agent_name.is_some() || agent.is_team_lead == Some(true))
                .then(|| ServerMessage::AgentTeamInfo {
                    id,
                    team_name: agent.team_name.clone(),
                    agent_name: agent.agent_name.clone(),
                    is_team_lead: agent.is_team_lead,
                    lead_agent_id: agent.lead_agent_id,
                    team_uses_tmux: agent.team_uses_tmux,
                });
            // 進行中的允許等待：不帶的話前端會把泡泡清掉。
            let permission_active = agent.permission_sent.then_some(true);

            let regular_tools = agent
                .active_tool_statuses
                .iter()
                .filter(|(tool_id, _)| !agent.background_spawns.contains_key(*tool_id))
                .map(|(tool_id, status)| ServerMessage::AgentToolStart {
                    id,
                    tool_id: tool_id.clone(),
                    status: status.clone(),
                    tool_name: Some(agent.active_tool_names.get(tool_id).cloned().unwrap_or_default()),
                    permission_active,
                    run_in_background: None,
                    is_teammate_spawn: None,
                });

            let background_tools = agent
                .background_spawns
                .keys()
                .filter(|tool_id| !has_promoted_background_agent(agents, id, tool_id))
                .filter_map(|tool_id| {
                    let status = agent.active_tool_statuses.get(tool_id)?;
                    Some(ServerMessage::AgentToolStart {
                        id,
                        tool_id: tool_id.clone(),
                        status: status.clone(),
                        tool_name: agent.active_tool_names.get(tool_id).cloned(),
                        permission_active,
                        run_in_background: Some(true),
                        is_teammate_spawn: agent.teammate_spawn_flag(tool_id),
                    })
                });

            // 等額度重置：回合結束時也會標成 waiting，但那不是「做完了」
            let limited = agent.usage_limit.map(|limit| ServerMessage::AgentUsageLimited { id, resets_at: limit.resets_at });
            let status = if limited.is_some() {
                Some(ServerMessage::AgentStatus { id, status: AgentActivityStatus::Idle, awaiting_input: None })
            } else if agent.is_waiting {
                Some(ServerMessage::AgentStatus { id, status: AgentActivityStatus::Waiting, awaiting_input: None })
            } else if agent.turn_active {
                Some(ServerMessage::AgentStatus { id, status: AgentActivityStatus::Active, awaiting_input: None })
            } else {
                None
            };

            let context = (agent.context_tokens > 0 || agent.context_reported).then(|| ServerMessage::AgentContextUsage {
                id,
                context_tokens: agent.context_tokens,
                max_context_tokens: agent.max_context_tokens,
            });

            team_info.into_iter().chain(regular_tools).chain(background_tools).chain(status).chain(limited).chain(context).collect::<Vec<_>>()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::agent::{test_support::agent, AgentState, BackgroundSpawn, UsageLimitHit};
    use crate::core::store::AgentStateStore;
    use serde_json::{json, Value};

    fn values(store: &AgentStateStore) -> Vec<Value> {
        agent_activity_messages(store.agents())
            .iter()
            .map(|m| serde_json::to_value(m).expect("可序列化"))
            .collect()
    }

    fn with_tool(mut a: AgentState, tool_id: &str, name: &str) -> AgentState {
        a.active_tool_ids.insert(tool_id.into());
        a.active_tool_statuses.insert(tool_id.into(), "Running".into());
        a.active_tool_names.insert(tool_id.into(), name.into());
        a
    }

    #[test]
    fn a_limited_agent_is_resent_as_limited_not_done() {
        let mut store = AgentStateStore::new();
        store.insert(AgentState { is_waiting: true, usage_limit: Some(UsageLimitHit { resets_at: Some(5) }), ..agent(1) });
        assert_eq!(
            values(&store),
            vec![json!({ "type": "agentStatus", "id": 1, "status": "idle" }), json!({ "type": "agentUsageLimited", "id": 1, "resetsAt": 5 })]
        );
    }

    #[test]
    fn sends_team_info_tools_waiting_and_context_in_order() {
        let mut store = AgentStateStore::new();
        let a = AgentState { team_name: Some("test-team".into()), is_waiting: true, context_tokens: 50_000, ..agent(1) };
        store.insert(with_tool(a, "tool-1", "Bash"));
        let types: Vec<Value> = values(&store).iter().map(|m| m["type"].clone()).collect();
        assert_eq!(types, vec![json!("agentTeamInfo"), json!("agentToolStart"), json!("agentStatus"), json!("agentContextUsage")]);
    }

    #[test]
    fn regular_tools_carry_basic_fields_only() {
        let mut store = AgentStateStore::new();
        store.insert(with_tool(agent(1), "tool-1", "Bash"));
        assert_eq!(
            values(&store),
            vec![json!({ "type": "agentToolStart", "id": 1, "toolId": "tool-1", "status": "Running", "toolName": "Bash" })]
        );
    }

    #[test]
    fn active_between_tools_but_nothing_for_an_agent_at_rest() {
        let mut store = AgentStateStore::new();
        store.insert(AgentState { turn_active: true, ..agent(1) });
        store.insert(agent(2));
        assert_eq!(values(&store), vec![json!({ "type": "agentStatus", "id": 1, "status": "active" })]);
    }

    #[test]
    fn carries_a_live_permission_wait() {
        let mut store = AgentStateStore::new();
        store.insert(with_tool(AgentState { permission_sent: true, ..agent(1) }, "tool-1", "Bash"));
        store.insert(with_tool(agent(2), "tool-2", "Bash"));
        let sent = values(&store);
        assert_eq!(sent[0]["permissionActive"], json!(true));
        assert_eq!(sent[1].get("permissionActive"), None);
    }

    #[test]
    fn background_tools_carry_flags_and_skip_promoted_spawns() {
        let mut store = AgentStateStore::new();
        let mut lead = agent(1);
        for (tool, name) in [("bg-unnamed", "Agent"), ("bg-named", "Agent"), ("bg-promoted", "Agent")] {
            lead = with_tool(lead, tool, name);
            lead.background_spawns.insert(tool.into(), BackgroundSpawn::default());
        }
        lead.teammate_spawn_tool_ids.insert("bg-named".into());
        store.insert(lead);
        store.insert(AgentState { lead_agent_id: Some(1), spawn_tool_use_id: Some("bg-promoted".into()), ..agent(2) });
        let sent = values(&store);
        let lead_tools: Vec<&Value> = sent.iter().filter(|m| m["id"] == json!(1)).collect();
        assert_eq!(lead_tools.len(), 2);
        assert_eq!(
            *lead_tools[0],
            json!({ "type": "agentToolStart", "id": 1, "toolId": "bg-unnamed", "status": "Running", "toolName": "Agent", "runInBackground": true })
        );
        assert_eq!(lead_tools[1]["isTeammateSpawn"], json!(true));
        assert!(!sent.iter().any(|m| m["toolId"] == json!("bg-promoted")));
    }

    #[test]
    fn team_info_for_any_team_field_and_none_without() {
        let mut store = AgentStateStore::new();
        store.insert(AgentState { agent_name: Some("bob".into()), lead_agent_id: Some(9), ..agent(1) });
        store.insert(AgentState { is_team_lead: Some(true), ..agent(2) });
        store.insert(agent(3));
        let sent = values(&store);
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0], json!({ "type": "agentTeamInfo", "id": 1, "agentName": "bob", "leadAgentId": 9 }));
        assert_eq!(sent[1], json!({ "type": "agentTeamInfo", "id": 2, "isTeamLead": true }));
    }

    #[test]
    fn context_only_with_tokens_or_a_reported_zero() {
        let mut store = AgentStateStore::new();
        store.insert(agent(1));
        store.insert(AgentState { context_reported: true, ..agent(2) });
        store.insert(AgentState { context_tokens: 10, ..agent(3) });
        let ids: Vec<Value> = values(&store).iter().map(|m| m["id"].clone()).collect();
        assert_eq!(ids, vec![json!(2), json!(3)]);
    }

    #[test]
    fn empty_store_sends_nothing() {
        assert!(values(&AgentStateStore::new()).is_empty());
    }
}
