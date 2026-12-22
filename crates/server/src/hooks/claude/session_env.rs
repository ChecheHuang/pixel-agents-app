//! 從 Claude session 繼承來、不能傳給新 agent 的環境變數：`claude/sessionEnv.ts`。

pub fn is_inherited_claude_session_env(name: &str) -> bool {
    let _ = name;
    todo!("hooks 區塊")
}
