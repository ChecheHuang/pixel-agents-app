//! 用量橋接的解析：`claude/claudeUsageBridge.ts` 的 `normalizeClaudeUsageReport`、`normalizeClaudeContextReport`、
//! `USAGE_BRIDGE_DISCLOSURE`（原文照搬）。實作 `core::provider::UsageReportParser`。安裝／移除在 [`super::super::install`]。

/// worker：`impl crate::core::provider::UsageReportParser for ClaudeUsageParser`。
pub struct ClaudeUsageParser {
    _private: (),
}
