//! 對話標題（側欄的對話清單）：`claude/conversationTitle.ts`。讀對話紀錄開頭最多 256 KiB，找第一則使用者訊息或
//! summary，截到 120 字。同步讀檔（persistence 區塊在 spawn_blocking 裡批次呼叫）。

use std::path::Path;

pub fn conversation_title(transcript: &Path) -> Option<String> {
    let _ = transcript;
    todo!("hooks 區塊")
}
