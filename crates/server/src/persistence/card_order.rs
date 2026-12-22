//! 卡片順序：`cardOrder.ts`。

use serde_json::Value;

use crate::core::messages::ServerMessage;
use crate::core::world::World;

pub fn parse_card_order(raw: &Value) -> Option<Vec<u32>> {
    let _ = raw;
    todo!("persistence 區塊")
}

pub fn card_order_message(world: &World) -> ServerMessage {
    let _ = world;
    todo!("persistence 區塊")
}

/// 存（只留還存在的 agent）並回傳要廣播的訊息；不是順序陣列就是 None。
pub fn save_card_order(world: &mut World, raw: &Value) -> Option<ServerMessage> {
    let _ = (world, raw);
    todo!("persistence 區塊")
}
