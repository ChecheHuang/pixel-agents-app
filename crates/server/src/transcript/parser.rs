//! 對話紀錄一行 → 狀態變化與廣播：`transcriptParser.ts`（731 行）。
//!
//! 主 store 與影子 store（子 agent）都用同一個解析器，所以收 [`StoreLocator`]（見 `core::timers`）。
//! TS 的模組層級 callback（背景 agent 偵測到／完成、換團隊）改成直接呼叫 [`super::runtime`] 的函式；
//! 對影子 store 的 agent（id ≥ 1_000_000）呼叫時，那些函式在主 store 找不到人，自然什麼都不做（TS 也是靠這個）。
//!
//! 照 TS 搬並把 `__tests__/transcriptParser*.test.ts`、`agentActivityResend.test.ts` 裡用到解析器的案例一起搬
//! （測試用 `World::for_test` 與手動時鐘取代 vi.useFakeTimers）。

use crate::core::messages::AgentId;
use crate::core::timers::StoreLocator;
use crate::core::world::World;

#[derive(Clone, Copy)]
pub struct TranscriptLine<'a> {
    pub agent_id: AgentId,
    /// 一整行（不含換行），已解碼成 UTF-8。
    pub line: &'a str,
    pub locate: StoreLocator,
}

/// 處理一行：工具開始／結束（`TOOL_DONE_DELAY_MS` 後才送 done）、回合結束（`turn_duration`）、等待計時器
/// （hook 沒送過才用，`TEXT_IDLE_DELAY_MS`）、允許計時器、子 agent 進度、背景 agent 的啟動與完成通知、
/// 團隊資訊、context 用量。
pub fn process_transcript_line(world: &mut World, line: TranscriptLine<'_>) {
    let _ = (world, line);
    todo!("transcript 區塊")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackgroundAgentCompleted {
    pub lead_agent_id: AgentId,
    pub tool_use_id: String,
}

/// 一個 spawn 工具結束了：移除它升格成的隊友角色、停止它的影子監看、存檔。
/// hooks 區塊在 Stop hook 清前景工具時也會呼叫；對從沒被監看的工具呼叫是安全的（找不到就什麼都不做）。
pub fn notify_background_agent_completed(world: &mut World, completed: BackgroundAgentCompleted) {
    let _ = (world, completed);
    todo!("transcript 區塊")
}

#[derive(Clone, Copy)]
pub struct EndBackgroundSpawn<'a> {
    pub agent_id: AgentId,
    pub tool_id: &'a str,
    pub locate: StoreLocator,
}

/// lead 的背景 spawn 結束（完成通知，或暫停太久）：從 lead 移除、廣播 subagentClear、通知
/// [`notify_background_agent_completed`]；hook 沒送過的 agent 在 `TOOL_DONE_DELAY_MS` 後送 agentToolDone。
pub fn end_background_spawn(world: &mut World, spawn: EndBackgroundSpawn<'_>) {
    let _ = (world, spawn);
    todo!("transcript 區塊")
}
