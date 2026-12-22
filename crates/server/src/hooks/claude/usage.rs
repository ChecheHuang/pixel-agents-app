//! 用量橋接的解析：`claude/claudeUsageBridge.ts` 的 `normalizeClaudeUsageReport`、`normalizeClaudeContextReport`、
//! `USAGE_BRIDGE_DISCLOSURE`（原文照搬）。實作 `core::provider::UsageReportParser`。安裝／移除在 [`super::super::install`]。
//!
//! Claude Code 只對 claude.ai Pro/Max 訂閱、而且在 session 第一個回應之後，才在狀態列輸入放 `rate_limits`；
//! 兩個視窗可以各自不存在。同一份輸入也有這個 session 的 `context_window`（`used_percentage` 只算輸入 token，
//! session 剛開始時是 null）。

use serde_json::Value;

use super::constants::SETTINGS_BACKUP_SUFFIX;
use crate::core::messages::UsageWindow;
use crate::core::provider::{ReportedContext, ReportedUsage, UsageReportParser};

/// 百分比的上下限。
const PERCENT_MIN: f64 = 0.0;
const PERCENT_MAX: f64 = 100.0;

/// 安裝前給使用者看的說明（設定 → 用量條）。
pub fn usage_bridge_disclosure() -> String {
    [
        format!(
            "為了在左上角顯示每週與 5 小時的剩餘用量，Pixel Agents 會在 ~/.claude/settings.json 把你的狀態列包一層。\
             狀態列照常運作、外觀不變（沒有狀態列時，Claude Code 會隱藏部分底部提示）。會先備份一次，存成 settings.json{SETTINGS_BACKUP_SUFFIX}。"
        ),
        "只會傳送你的用量百分比、重置時間，以及每個工作階段的 context 百分比，而且只傳給這台電腦上的 Pixel Agents server。".to_owned(),
        "隨時可以在「設定 → 用量條」關閉。".to_owned(),
    ]
    .join("\n\n")
}

/// 有限的數字（JS 的 `typeof x === 'number' && Number.isFinite(x)`）。
fn finite(value: Option<&Value>) -> Option<f64> {
    value.and_then(Value::as_f64).filter(|n| n.is_finite())
}

/// 一個視窗；不存在或形狀不對回 None。
fn window_of(raw: Option<&Value>) -> Option<UsageWindow> {
    let raw = raw?.as_object()?;
    let used = finite(raw.get("used_percentage"))?;
    let resets_at = finite(raw.get("resets_at")).filter(|n| *n > 0.0)?;
    // resets_at 是 Unix 秒數（整數）；core 的型別是 u64，帶小數的話截掉小數（TS 原樣保留，實際不會出現）。
    Some(UsageWindow { used_percentage: used.clamp(PERCENT_MIN, PERCENT_MAX), resets_at: resets_at as u64 })
}

/// 回報裡的用量；一個有效的視窗都沒有回 None。
pub fn normalize_usage_report(raw: &Value) -> Option<ReportedUsage> {
    let limits = raw.get("rate_limits")?.as_object()?;
    let five_hour = window_of(limits.get("five_hour"));
    let seven_day = window_of(limits.get("seven_day"));
    (five_hour.is_some() || seven_day.is_some()).then_some(ReportedUsage { five_hour, seven_day })
}

/// 回報者自己的 context；沒有就回 None。
pub fn normalize_context_report(raw: &Value) -> Option<ReportedContext> {
    let session_id = raw.get("session_id")?.as_str().filter(|s| !s.is_empty())?;
    let window = raw.get("context_window")?.as_object()?;
    let used = finite(window.get("used_percentage"))?;
    let size = finite(window.get("context_window_size")).filter(|n| *n > 0.0)?;
    Some(ReportedContext {
        session_id: session_id.to_owned(),
        used_percentage: used.clamp(PERCENT_MIN, PERCENT_MAX),
        // token 數是整數；u64 是 core 的型別。
        window_tokens: size as u64,
    })
}

/// worker：`impl crate::core::provider::UsageReportParser for ClaudeUsageParser`。
pub struct ClaudeUsageParser {
    disclosure: String,
}

impl ClaudeUsageParser {
    pub fn new() -> Self {
        Self { disclosure: usage_bridge_disclosure() }
    }
}

impl Default for ClaudeUsageParser {
    fn default() -> Self {
        Self::new()
    }
}

impl UsageReportParser for ClaudeUsageParser {
    fn disclosure(&self) -> &str {
        &self.disclosure
    }

    fn normalize_report(&self, raw: &Value) -> Option<ReportedUsage> {
        normalize_usage_report(raw)
    }

    fn normalize_context(&self, raw: &Value) -> Option<ReportedContext> {
        normalize_context_report(raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn report(five_hour: Option<f64>, seven_day: Option<f64>) -> Value {
        let mut limits = serde_json::Map::new();
        if let Some(used) = five_hour {
            limits.insert("five_hour".into(), json!({ "used_percentage": used, "resets_at": 1_900_000_000u64 }));
        }
        if let Some(used) = seven_day {
            limits.insert("seven_day".into(), json!({ "used_percentage": used, "resets_at": 1_900_500_000u64 }));
        }
        json!({ "rate_limits": limits })
    }

    #[test]
    fn reads_both_windows() {
        assert_eq!(
            normalize_usage_report(&report(Some(42.0), Some(18.0))),
            Some(ReportedUsage {
                five_hour: Some(UsageWindow { used_percentage: 42.0, resets_at: 1_900_000_000 }),
                seven_day: Some(UsageWindow { used_percentage: 18.0, resets_at: 1_900_500_000 }),
            })
        );
    }

    #[test]
    fn keeps_a_window_on_its_own_and_clamps() {
        assert_eq!(
            normalize_usage_report(&report(None, Some(140.0))),
            Some(ReportedUsage { five_hour: None, seven_day: Some(UsageWindow { used_percentage: 100.0, resets_at: 1_900_500_000 }) })
        );
        assert_eq!(normalize_usage_report(&report(Some(-3.0), None)).and_then(|r| r.five_hour).map(|w| w.used_percentage), Some(0.0));
    }

    #[test]
    fn rejects_malformed_reports() {
        for raw in [
            Value::Null,
            json!({ "cwd": "/x" }),
            json!({ "rate_limits": {} }),
            json!({ "rate_limits": { "five_hour": { "used_percentage": "4", "resets_at": 1 } } }),
            json!({ "rate_limits": { "five_hour": { "used_percentage": 4 } } }),
            json!({ "rate_limits": { "five_hour": { "used_percentage": 4, "resets_at": 0 } } }),
        ] {
            assert_eq!(normalize_usage_report(&raw), None, "{raw}");
        }
    }

    #[test]
    fn reads_the_sessions_context_share() {
        assert_eq!(
            normalize_context_report(&json!({ "session_id": "sess-1", "context_window": { "used_percentage": 8, "context_window_size": 1_000_000 } })),
            Some(ReportedContext { session_id: "sess-1".into(), used_percentage: 8.0, window_tokens: 1_000_000 })
        );
        for raw in [
            json!({ "session_id": null, "context_window": { "used_percentage": 8, "context_window_size": 200_000 } }),
            json!({ "session_id": "", "context_window": { "used_percentage": 8, "context_window_size": 200_000 } }),
            json!({ "session_id": "sess-1", "context_window": { "used_percentage": null, "context_window_size": 1 } }),
            json!({ "session_id": "sess-1", "context_window": { "used_percentage": 8 } }),
            json!({ "session_id": "sess-1" }),
        ] {
            assert_eq!(normalize_context_report(&raw), None, "{raw}");
        }
    }

    #[test]
    fn disclosure_is_the_chinese_copy() {
        let text = usage_bridge_disclosure();
        assert_eq!(text.split("\n\n").count(), 3);
        assert!(text.contains("存成 settings.json.pixel-agents.backup。"));
        assert!(text.ends_with("隨時可以在「設定 → 用量條」關閉。"));
    }
}
