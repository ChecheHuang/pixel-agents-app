//! Claude 執行的 hook／狀態列程式的邏輯（`src/bin/pixel_agents_hook.rs` 只負責讀 stdin、參數與結束碼）：
//! `claude/hooks/claude-hook.ts`、`claude/hooks/claude-statusline.ts`、`claude/hooks/serverRegistry.ts` 的 POST。
//!
//! 全部是同步的（標準函式庫）：這支程式每個 hook 事件、每次狀態列重畫都會啟動一次，不要拉 tokio 進來。
//! 任何失敗都安靜地吞掉並以 0 結束（狀態列模式例外：回傳被包住的指令的結束碼）——Claude 不能因為工坊沒開而報錯或變慢。
//! 除錯：`PIXEL_AGENTS_DEBUG_LOG` 有設（或登記檔的 `debugLog` 有值）時，每個結束點附加一行 `<時間> HOOKSCRIPT ...`。

use std::path::Path;

use base64::Engine;
use serde_json::{Map, Value};

use crate::core::paths::AppPaths;
use crate::core::registry::ServerTarget;

/// 每個 server 的 hook POST 逾時。
pub const HOOK_POST_TIMEOUT_MS: u64 = 2_000;
/// 狀態列的用量 POST 逾時（遠小於狀態列的重畫間隔）。
pub const USAGE_POST_TIMEOUT_MS: u64 = 1_000;
/// 狀態列模式包住使用者指令的參數（跟 Node 版相同）。
pub const STATUSLINE_WRAP_FLAG: &str = "--wrap";

#[derive(Debug, Clone, Copy)]
pub struct ServerPost<'a> {
    /// 例如 `/api/hooks/claude`。
    pub path: &'a str,
    pub body: &'a str,
    pub timeout_ms: u64,
}

/// 對一個 server 送 `POST`（`127.0.0.1:<port>`、`Authorization: Bearer <token>`、`Content-Type: application/json`）。
/// 用 `TcpStream::connect_timeout`＋讀寫逾時，寫最小的 HTTP/1.1 請求、讀到狀態列就好。回傳狀態碼（除錯紀錄用）。
pub fn post_to_server(server: &ServerTarget, post: ServerPost<'_>) -> std::io::Result<u16> {
    let _ = (server, post);
    todo!("hooks 區塊")
}

/// hook 模式：stdin 的 JSON（解析不了就結束）原樣轉送給每個活著的 server（`core::registry::live_servers`），
/// 每個 server 一條執行緒平行送，全部送完（或逾時）才結束。
pub fn run_hook(paths: &AppPaths, stdin: &str) {
    let _ = (paths, stdin);
    todo!("hooks 區塊")
}

pub struct RunStatusline<'a> {
    pub paths: &'a AppPaths,
    pub stdin: &'a str,
    /// `--wrap` 後面解出來的使用者指令（[`wrapped_command`]）。
    pub wrapped: Option<String>,
    pub cwd: &'a Path,
}

/// 狀態列模式：同時（1）把 stdin 交給使用者原本的狀態列指令（Windows `cmd /d /s /c`，其他 `/bin/sh -c`），
/// 它的 stdout／stderr 直接繼承、結束碼原樣回傳（啟動失敗回 1）；（2）把 [`report_of`] 的內容 POST 到每個 server 的
/// `/api/usage/claude`。兩件事平行做，回傳前等 POST 結束（最多 `USAGE_POST_TIMEOUT_MS`）。
pub fn run_statusline(request: RunStatusline<'_>) -> i32 {
    let _ = request;
    todo!("hooks 區塊")
}

/// `--wrap <base64url>` 解出的指令；沒有、解不開或是空白回 None。
pub fn wrapped_command(args: &[String]) -> Option<String> {
    let at = args.iter().position(|arg| arg == STATUSLINE_WRAP_FLAG)?;
    let encoded = args.get(at + 1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(encoded.trim_end_matches('=')).ok()?;
    let decoded = String::from_utf8(bytes).ok()?;
    (!decoded.trim().is_empty()).then_some(decoded)
}

/// 狀態列輸入裡要回報的部分：**只有** `rate_limits`、`session_id`，以及 context 的 `used_percentage` 與
/// `context_window_size`。其他欄位（cwd、model、cost、對話紀錄路徑）絕不能離開這個程序。兩者都沒有就不回報。
pub fn report_of(input: &str) -> Option<Value> {
    let data: Value = serde_json::from_str(input).ok()?;
    let data = data.as_object()?;
    let rate_limits = data.get("rate_limits").filter(|v| v.is_object()).map(|v| ("rate_limits".to_owned(), v.clone()));
    let context = data
        .get("session_id")
        .and_then(Value::as_str)
        .zip(data.get("context_window").and_then(Value::as_object))
        .filter(|(_, window)| window.get("used_percentage").is_some_and(Value::is_number))
        .map(|(session_id, window)| {
            // JSON.stringify 會省略 undefined：context_window_size 不存在就不送，存在（即使是 null）就照送。
            let picked: Map<String, Value> = ["used_percentage", "context_window_size"]
                .into_iter()
                .filter_map(|key| window.get(key).map(|value| (key.to_owned(), value.clone())))
                .collect();
            [("session_id".to_owned(), Value::String(session_id.to_owned())), ("context_window".to_owned(), Value::Object(picked))]
        });
    let body: Map<String, Value> = rate_limits.into_iter().chain(context.into_iter().flatten()).collect();
    (!body.is_empty()).then_some(Value::Object(body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn report_keeps_only_rate_limits_and_context_share() {
        let input = json!({
            "session_id": "s1",
            "cwd": "/secret/project",
            "model": { "id": "claude" },
            "transcript_path": "/secret/t.jsonl",
            "rate_limits": { "five_hour": { "used_percentage": 12 } },
            "context_window": { "used_percentage": 40, "context_window_size": 200000, "extra": 1 }
        });
        assert_eq!(
            report_of(&input.to_string()),
            Some(json!({
                "rate_limits": { "five_hour": { "used_percentage": 12 } },
                "session_id": "s1",
                "context_window": { "used_percentage": 40, "context_window_size": 200000 }
            }))
        );
    }

    #[test]
    fn report_needs_rate_limits_or_a_numeric_context_share() {
        assert_eq!(report_of(r#"{"session_id":"s1","cwd":"/x"}"#), None);
        assert_eq!(report_of(r#"{"session_id":"s1","context_window":{"used_percentage":"40"}}"#), None);
        assert_eq!(report_of("not json"), None);
        assert_eq!(
            report_of(r#"{"session_id":"s1","context_window":{"used_percentage":5}}"#),
            Some(json!({ "session_id": "s1", "context_window": { "used_percentage": 5 } }))
        );
    }

    #[test]
    fn wrapped_command_round_trips_base64url() {
        let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode("echo \"hi\" && date");
        let args = vec!["statusline".to_owned(), STATUSLINE_WRAP_FLAG.to_owned(), encoded];
        assert_eq!(wrapped_command(&args).as_deref(), Some("echo \"hi\" && date"));
        assert_eq!(wrapped_command(&["statusline".to_owned()]), None);
        let blank = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode("   ");
        assert_eq!(wrapped_command(&[STATUSLINE_WRAP_FLAG.to_owned(), blank]), None);
    }
}
