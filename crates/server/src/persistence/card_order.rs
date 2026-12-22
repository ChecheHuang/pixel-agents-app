//! 卡片順序：`cardOrder.ts`。由 server 保存，桌面與手機的辦公室才會看到同樣的順序；存在 state 檔（StateAdapter）。

use serde_json::Value;

use crate::core::constants::MAX_CARD_ORDER_LENGTH;
use crate::core::messages::{AgentId, ServerMessage};
use crate::core::world::World;

/// JS 的 `Number.MAX_SAFE_INTEGER`（`Number.isSafeInteger` 的上限）。
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

/// 不可信任的卡片順序：非負安全整數、各一次、最多 MAX_CARD_ORDER_LENGTH 個；根本不是陣列就是 None。
pub fn parse_card_order(raw: &Value) -> Option<Vec<u32>> {
    let list = raw.as_array()?;
    let ids = list.iter().filter_map(safe_agent_id).fold(Vec::new(), |mut out: Vec<AgentId>, id| {
        if !out.contains(&id) {
            out.push(id);
        }
        out
    });
    Some(ids.into_iter().take(MAX_CARD_ORDER_LENGTH).collect())
}

/// `Number.isSafeInteger(v) && v >= 0`；超出 AgentId 範圍的（不可能是現存的 agent）一併略過。
fn safe_agent_id(value: &Value) -> Option<AgentId> {
    let n = value.as_f64()?;
    let is_safe = n.fract() == 0.0 && (0.0..=MAX_SAFE_INTEGER).contains(&n);
    if !is_safe {
        return None;
    }
    // 上面確認過是非負整數；超過 u32 的交給 try_from 擋掉。
    AgentId::try_from(n as u64).ok()
}

pub fn card_order_message(world: &World) -> ServerMessage {
    let order = world.store.adapter().map(|adapter| adapter.load_card_order()).unwrap_or_default();
    ServerMessage::CardOrderLoaded { order }
}

/// 存（只留還存在的 agent）並回傳要廣播的訊息；不是順序陣列就是 None。
pub fn save_card_order(world: &mut World, raw: &Value) -> Option<ServerMessage> {
    let order = parse_card_order(raw)?;
    let adapter = world.store.adapter()?;
    let existing: Vec<AgentId> = order.into_iter().filter(|id| world.store.has(*id)).collect();
    adapter.save_card_order(&existing);
    Some(card_order_message(world))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::agent::test_support::agent;
    use crate::core::world::test_support::test_world;
    use crate::persistence::state_adapter::FileStateAdapter;
    use serde_json::json;
    use std::sync::Arc;

    #[test]
    fn card_order_parsing_matches_the_node_rules() {
        assert_eq!(parse_card_order(&json!("x")), None);
        assert_eq!(parse_card_order(&json!([1, 1, 2.5, -1, 0, 4.0, "3"])), Some(vec![1, 0, 4]));
        let long: Vec<u32> = (0..1_500).collect();
        assert_eq!(parse_card_order(&json!(long)).map(|o| o.len()), Some(MAX_CARD_ORDER_LENGTH));
    }

    #[test]
    fn saving_keeps_only_existing_agents_and_answers_with_the_stored_order() {
        let home = tempfile::tempdir().expect("暫存資料夾");
        let mut world = test_world();
        world.store.set_adapter(Arc::new(FileStateAdapter::new(Arc::new(crate::core::paths::AppPaths::new(
            home.path().to_path_buf(),
        )))));
        world.store.insert(agent(3));
        world.store.insert(agent(1));
        assert_eq!(card_order_message(&world), ServerMessage::CardOrderLoaded { order: vec![] });
        let saved = save_card_order(&mut world, &json!([1, 9, 3]));
        assert_eq!(saved, Some(ServerMessage::CardOrderLoaded { order: vec![1, 3] }));
        assert_eq!(save_card_order(&mut world, &json!({ "not": "a list" })), None);
    }

    #[test]
    fn without_an_adapter_nothing_is_saved() {
        let mut world = test_world();
        assert_eq!(save_card_order(&mut world, &json!([1])), None);
        assert_eq!(card_order_message(&world), ServerMessage::CardOrderLoaded { order: vec![] });
    }
}
