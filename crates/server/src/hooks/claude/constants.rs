//! Claude 專屬常數：`claude/constants.ts`。
//! `CLAUDE_TERMINAL_NAME_PREFIX` 只給 VS Code 認終端機，不搬。

/// Node 版 hook 腳本的檔名（遷移時辨識用；Rust 版不再寫它）。
pub const CLAUDE_HOOK_SCRIPT_NAME: &str = "claude-hook.js";
/// Node 版狀態列腳本的檔名（遷移時辨識用）。
pub const CLAUDE_STATUSLINE_SCRIPT_NAME: &str = "claude-statusline.js";
/// 改名成 claude-hook.js 之前的舊名，仍然算我們的（很舊的安裝也要能移除）。
pub const LEGACY_HOOK_SCRIPT_NAME: &str = "pixel-agents-hook.js";

/// Rust 版 hook 程式在 `~/.pixel-agents/hooks/` 底下的檔名。Windows 一定要有 `.exe`：
/// Claude 經 Git Bash／cmd 執行時才找得到、也才算可執行檔。
pub const HOOK_BINARY_NAME: &str = if cfg!(windows) { "pixel-agents-hook.exe" } else { "pixel-agents-hook" };
/// 兩個平台的檔名都要認得（設定檔可能是另一個平台寫的，或從別台機器同步過來）。
pub const HOOK_BINARY_NAMES: [&str; 2] = ["pixel-agents-hook.exe", "pixel-agents-hook"];
/// hook 程式的子指令：hook 事件。
pub const HOOK_SUBCOMMAND: &str = "hook";
/// hook 程式的子指令：狀態列。
pub const STATUSLINE_SUBCOMMAND: &str = "statusline";

/// 寫進 `~/.claude/settings.json` 的 hook 事件。這份清單就是整個「資料收集範圍」：每個事件 Claude 都會 POST
/// 給本機 server，所以用不到的事件不該裝。刻意不裝 UserPromptSubmit 與 TaskCreated（正規化後都是 None，
/// 裝了只是把使用者的提示文字送過來再丟掉）；舊安裝帶著的會在下次安裝時清掉。
pub const CLAUDE_HOOK_EVENTS: [&str; 12] = [
    "SessionStart",
    "SessionEnd",
    "Stop",
    "PermissionRequest",
    "Notification",
    "PreToolUse",
    "PostToolUse",
    "PostToolUseFailure",
    "SubagentStart",
    "SubagentStop",
    "TeammateIdle",
    "TaskCompleted",
];

/// 第一次修改前的備份檔後綴。用品牌名而不是通用的 `.backup`：別的工具留下的 `.backup` 不能讓我們以為已經備份過。
pub const SETTINGS_BACKUP_SUFFIX: &str = ".pixel-agents.backup";
/// 「寫暫存檔再 rename」的暫存檔後綴。
pub const SETTINGS_TMP_SUFFIX: &str = ".pixel-agents-tmp";
/// 我們自己建立的 settings.json 的權限（檔案裡有使用者的權限規則，所以用嚴格的）。既有檔案保留原本的權限。
pub const SETTINGS_FRESH_FILE_MODE: u32 = 0o600;
/// 讀改寫的嘗試次數：Claude Code 也會寫同一個檔案、不跟我們協調，所以寫入前重讀，被改了就重來。
pub const SETTINGS_MUTATE_ATTEMPTS: u32 = 3;
/// 兩次嘗試之間的間隔（讓另一個寫入者寫完）。
pub const SETTINGS_MUTATE_RETRY_DELAY_MS: u64 = 100;

/// 目前的 Claude 模型（Opus／Sonnet／Fable 5、Opus 4.8）的 context 視窗。
pub const CLAUDE_LARGE_CONTEXT_WINDOW: u64 = 1_000_000;
/// Haiku 與從沒拿到大視窗的舊模型。
pub const CLAUDE_SMALL_CONTEXT_WINDOW: u64 = 200_000;
/// 跑小視窗的模型 id（不分大小寫）。其他一律當大視窗：把大模型猜成小的會讓量表永遠是紅的，反過來只是少讀一點。
pub const CLAUDE_SMALL_CONTEXT_MODEL_PATTERN: &str = r"(?i)haiku|claude-[123]|-4-[01](?-u:\b)";

/// 會產生子 agent 的工具（提供者的 subagentToolNames）。
pub const CLAUDE_SUBAGENT_TOOLS: [&str; 2] = ["Task", "Agent"];

/// 找對話標題時，從對話紀錄頭尾各讀多少位元組。
pub const CONVERSATION_TITLE_SCAN_BYTES: u64 = 256 * 1024;
/// 標題超過這個長度就截斷並加刪節號（以 UTF-16 單位計，跟 JS 的 length 一樣）。
pub const CONVERSATION_TITLE_MAX_CHARS: usize = 120;
