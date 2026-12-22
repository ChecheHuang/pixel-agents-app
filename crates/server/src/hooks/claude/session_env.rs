//! 從 Claude session 繼承來、不能傳給新 agent 的環境變數：`claude/sessionEnv.ts`。
//!
//! 一個一個點名（加上兩組整組都屬於某個 session 的前綴），不是整個 `CLAUDE_CODE_*`：那個前綴大多是使用者
//! 刻意匯出的設定（`CLAUDE_CODE_USE_BEDROCK`、`CLAUDE_CODE_OAUTH_TOKEN`……），新 agent 要保留。

const SESSION_MARKERS: [&str; 6] =
    ["CLAUDECODE", "CLAUDE_PID", "CLAUDE_EFFORT", "CLAUDE_CODE_ENTRYPOINT", "CLAUDE_CODE_EXECPATH", "CLAUDE_CODE_CHILD_SESSION"];

const SESSION_MARKER_PREFIXES: [&str; 2] = ["CLAUDE_CODE_SESSION_", "CLAUDE_CODE_MESSAGING_"];

pub fn is_inherited_claude_session_env(name: &str) -> bool {
    SESSION_MARKERS.contains(&name) || SESSION_MARKER_PREFIXES.iter().any(|prefix| name.starts_with(prefix))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_markers_are_dropped_but_user_configuration_is_kept() {
        for name in ["CLAUDECODE", "CLAUDE_PID", "CLAUDE_CODE_ENTRYPOINT", "CLAUDE_CODE_SESSION_ID", "CLAUDE_CODE_MESSAGING_SOCKET"] {
            assert!(is_inherited_claude_session_env(name), "{name}");
        }
        for name in ["CLAUDE_CODE_USE_BEDROCK", "CLAUDE_CODE_OAUTH_TOKEN", "PATH", "CLAUDE"] {
            assert!(!is_inherited_claude_session_env(name), "{name}");
        }
    }
}
