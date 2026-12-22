//! Claude 專屬常數：`claude/constants.ts`。worker 照搬：12 個 hook 事件、腳本檔名（Node 版，遷移時辨識用）、
//! `pixel-agents-hook(.exe)` 的新檔名、`SETTINGS_BACKUP_SUFFIX`（`.pixel-agents.backup`）、`SETTINGS_TMP_SUFFIX`、
//! `SETTINGS_FRESH_FILE_MODE`（0600）、`SETTINGS_MUTATE_ATTEMPTS`（3）、`SETTINGS_MUTATE_RETRY_DELAY_MS`（100）、
//! context 視窗（1_000_000／200_000 與小視窗模型的 regex `haiku|claude-[123]|-4-[01]\b`，不分大小寫）、
//! 子 agent 工具（Task、Agent）、對話標題的掃描量（256 KiB）與長度（120）。
//! `CLAUDE_TERMINAL_NAME_PREFIX` 只給 VS Code，不搬。
