//! 「這個 hook 是不是我們的」與我們寫的項目長什麼樣：`claude/claudeHookEntries.ts`＋`claude/commandIdentity.ts`。
//! 規則與新增的 Rust 程式後綴見 [`super::super`] 的遷移規則第 4 點；`hooksHoldOnlyOurs`（備份判斷用）要以「寫入者」
//! （`make_hook_entry`）為準比對，不要另寫一份描述。
//!
//! 全部是純函式，先搬這裡並把 `commandIdentity.test.ts`、`claudeHookEntries.test.ts` 的案例全部搬過來（這些案例
//! 釘住了「不會刪到別人的 hook」的保證），再加上 Rust 指令形式（`"<exe>" hook`）的案例。

use serde_json::Value;

/// 指令要執行的檔案（第一個 token；`node <腳本>` 取腳本），正規化成 `/` 分隔；不是絕對路徑回 None。
pub fn first_command_token(command: &str) -> Option<String> {
    let _ = command;
    todo!("hooks 區塊")
}

/// 指令執行的檔案是否以其中一個後綴（小寫、以 `/` 開頭）結尾，不分大小寫。
pub fn command_runs_script(command: &str, suffixes: &[&str]) -> bool {
    let _ = (command, suffixes);
    todo!("hooks 區塊")
}

/// hook 指令是我們的（Node 版、舊名、Rust 版任一種）。
pub fn is_our_hook_command(command: &str) -> bool {
    let _ = command;
    todo!("hooks 區塊")
}

/// 我們寫入每個事件的項目：`{ matcher: "", hooks: [{ type: "command", command: "\"<exe>\" hook", timeout: 5 }] }`。
pub fn make_hook_entry(binary: &std::path::Path) -> Value {
    let _ = binary;
    todo!("hooks 區塊")
}

/// `hooks` 的內容是否完全是我們的安裝器寫的（備份判斷）。`command` 與 `timeout` 不比（會隨版本變）。
pub fn hooks_hold_only_ours(hooks: &Value) -> bool {
    let _ = hooks;
    todo!("hooks 區塊")
}
