//! Agent Teams：`claude/claudeTeamProvider.ts`（`claudeTeamProvider`），實作 `core::provider::TeamProvider`。
//! 會讀 `~/.claude/teams/<team>/config.json` 與 lead 對話紀錄旁的 sidecar（`<sessionId>/subagents/*.meta.json`）。
//! 讀檔的方法只在 World 執行緒或 spawn_blocking 裡呼叫。

/// worker：`impl crate::core::provider::TeamProvider for ClaudeTeamProvider`。
pub struct ClaudeTeamProvider {
    _private: (),
}
