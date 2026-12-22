//! 名冊的「最近穿過」：`recentCharacters.ts`。存在 config.json 的 `recentCharacters`。

use serde_json::Value;

use crate::core::messages::ServerMessage;
use crate::core::world::World;

#[derive(Debug, Clone, Copy)]
pub struct MarkUsed<'a> {
    pub recent: &'a [u32],
    pub index: u32,
}

/// 移到最前面（純函式）。
pub fn mark_used(request: MarkUsed<'_>) -> Vec<u32> {
    let _ = request;
    todo!("persistence 區塊")
}

pub fn recent_characters_message(world: &mut World) -> ServerMessage {
    let _ = world;
    todo!("persistence 區塊")
}

/// 啟動成功後記錄；沒有合法選擇就是 None（沒變）。
pub fn record_character_use(world: &mut World, palette: &Value) -> Option<ServerMessage> {
    let _ = (world, palette);
    todo!("persistence 區塊")
}
