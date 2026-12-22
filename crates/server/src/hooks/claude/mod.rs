//! Claude Code 提供者：`providers/hook/claude/claude.ts`（`claudeProvider`）與它用到的 Claude 專屬模組。
//!
//! [`ClaudeProvider`] 實作 `core::provider::HookProvider`：hook 事件正規化（`normalizeHookEvent`）、工具狀態文字
//! （`formatToolStatus`，`BASH_COMMAND_DISPLAY_MAX_LENGTH` 等截斷規則）、模型的 context 視窗、session 資料夾
//! （`~/.claude/projects/<normalize_project_path(cwd)>`）、啟動指令（`claude --session-id <id>`／`--resume <id>`，
//! `--dangerously-skip-permissions`）、對話標題、還在跑的 session、團隊（[`team`]）、用量解析（[`usage`]）。
//! 安裝相關的方法不在 trait 上，見 [`super::install`]。
//!
//! 照 TS 搬並把 `__tests__/claude*.test.ts`（provider、team、usage、title、liveSessions、sessionEnv、commandIdentity、
//! hookEntries、settingsFile、statusLine*）一起搬。

pub mod consent_copy;
pub mod constants;
pub mod entries;
pub mod live_sessions;
pub mod session_env;
pub mod settings_file;
pub mod statusline;
pub mod team;
pub mod title;
pub mod usage;

use std::sync::Arc;

use crate::core::paths::AppPaths;

/// 提供者 id（網址 `/api/hooks/claude`、config.json 的 key）。
pub const CLAUDE_PROVIDER_ID: &str = "claude";

/// Claude Code 提供者。持有家目錄（`~/.claude/...` 的位置），不讀環境變數。
pub struct ClaudeProvider {
    _private: (),
}

impl ClaudeProvider {
    pub fn new(paths: Arc<AppPaths>) -> Self {
        let _ = paths;
        todo!("hooks 區塊")
    }
}

// worker：`impl crate::core::provider::HookProvider for ClaudeProvider { ... }`
