//! 狀態列橋接的指令格式：`claude/statusLineBridge.ts`（純函式）。安裝流程在 [`super::super::install`]。
//!
//! Rust 版指令：`"<exe>" statusline` 或 `"<exe>" statusline --wrap <base64url(使用者指令)>`；Node 版
//! `node "<...>/claude-statusline.js" [--wrap <...>]` 也要認得（遷移時解出被包住的指令）。
//! `wrapped_status_line_command` 的三種結果要保留：Some(Some(指令))、Some(None)＝沒包東西、None＝不是我們寫的格式
//! （被手動改過，呼叫端不能動它）。base64url 要能來回轉換成同一字串才算數。

/// 是我們的狀態列指令（Node 或 Rust 形式）。
pub fn is_our_status_line_command(command: &str) -> bool {
    let _ = command;
    todo!("hooks 區塊")
}

/// Rust 形式的指令。
pub fn make_status_line_command(binary: &std::path::Path, wrapped: Option<&str>) -> String {
    let _ = (binary, wrapped);
    todo!("hooks 區塊")
}

/// 見模組說明。
pub fn wrapped_status_line_command(command: &str) -> Option<Option<String>> {
    let _ = command;
    todo!("hooks 區塊")
}
