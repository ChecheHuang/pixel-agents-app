//! 常數：`core/src/constants.ts` 與 `server/src/constants.ts` 合在一起。
//!
//! 時間一律用毫秒的 `u64`、名字照 TS 原樣，比對原始碼時可以直接搜尋。
//! 只留標準模式（standalone）用得到的；VS Code、PTY host、`--allowed-host` 這些工坊不用的部分沒搬。

// ── Hook API（core/src/constants.ts）─────────────────────────

pub const HOOK_API_PREFIX: &str = "/api/hooks";
/// 狀態列送來的帳號用量（`/api/usage/:providerId`），跟 hook 一樣要 Bearer token。
pub const USAGE_API_PREFIX: &str = "/api/usage";
pub const HEALTH_API_PATH: &str = "/api/health";
pub const WS_PATH: &str = "/ws";
/// 每個 agent 一條的終端機 WebSocket：`/terminal/:agentId`。
pub const TERMINAL_WS_PREFIX: &str = "/terminal";
pub const SERVER_JSON_DIR: &str = ".pixel-agents";
pub const SERVER_JSON_NAME: &str = "server.json";
/// hook 與狀態列小程式放的地方（相對家目錄）。
pub const HOOK_SCRIPTS_DIR: &str = ".pixel-agents/hooks";

// ── 顯示截斷 ────────────────────────────────────────────────

pub const BASH_COMMAND_DISPLAY_MAX_LENGTH: usize = 30;
pub const TASK_DESCRIPTION_DISPLAY_MAX_LENGTH: usize = 40;

// ── 對話紀錄監看 ────────────────────────────────────────────

pub const JSONL_POLL_INTERVAL_MS: u64 = 1000;
pub const FILE_WATCHER_POLL_INTERVAL_MS: u64 = 500;
pub const PROJECT_SCAN_INTERVAL_MS: u64 = 1000;

// ── 沒有 hook 時的猜測式狀態判斷 ─────────────────────────────
// hook 有送到（hookDelivered）時這些計時器不會啟動。

/// 晚一點才送 agentToolDone，工具快速切換時畫面才不會閃。
pub const TOOL_DONE_DELAY_MS: u64 = 300;
/// 非豁免工具開始後多久還沒結束，就猜它在等使用者允許。
pub const PERMISSION_TIMER_DELAY_MS: u64 = 7000;
/// 只有文字的回合，安靜多久算結束。
pub const TEXT_IDLE_DELAY_MS: u64 = 5000;
pub const CLEAR_IDLE_THRESHOLD_MS: u64 = 2000;

// ── 外部 session 偵測 ───────────────────────────────────────

pub const EXTERNAL_SCAN_INTERVAL_MS: u64 = 3000;
pub const EXTERNAL_ACTIVE_THRESHOLD_MS: u64 = 120_000;
pub const EXTERNAL_STALE_CHECK_INTERVAL_MS: u64 = 30_000;
/// 外部 agent 的 CLI 程序是否已結束（`~/.claude/sessions/<pid>.json`）的檢查間隔。
pub const EXTERNAL_ENDED_CHECK_INTERVAL_MS: u64 = 5_000;
/// 使用者按 X 關掉後的冷卻期；必須大於 EXTERNAL_ACTIVE_THRESHOLD_MS，
/// 否則冷卻結束時檔案的修改時間還算「活躍」，會被重新認領。
pub const DISMISSED_COOLDOWN_MS: u64 = 180_000;

// ── 背景 agent ──────────────────────────────────────────────

pub const PAUSED_SPAWN_END_MS: u64 = 10 * 60_000;
pub const PAUSED_SPAWN_CHECK_INTERVAL_MS: u64 = 30_000;
pub const PAUSED_SPAWN_WRITE_SLACK_MS: u64 = 5_000;

// ── Context window 用量 ─────────────────────────────────────

/// 對話紀錄從不寫模型的上限，這只是下限，不是真值。
pub const DEFAULT_MAX_CONTEXT_TOKENS: u64 = 200_000;
/// 已知的視窗大小（由小到大）。超過最後一級就進位到它的整數倍。
pub const CONTEXT_WINDOW_TIERS: [u64; 2] = [200_000, 1_000_000];
pub const CONTEXT_SEED_TAIL_BYTES: u64 = 256 * 1024;

// ── 全域 session 掃描 ───────────────────────────────────────

pub const GLOBAL_SCAN_ACTIVE_MIN_SIZE: u64 = 3_072;
pub const GLOBAL_SCAN_ACTIVE_MAX_AGE_MS: u64 = 600_000;

// ── 資料夾建議 ──────────────────────────────────────────────

pub const DIRECTORY_SUGGESTION_HEAD_BYTES: u64 = 8_192;
pub const DIRECTORY_SUGGESTION_FILES_PER_SESSION_DIR: usize = 5;
pub const DIRECTORY_SUGGESTION_LIMIT: usize = 10;

// ── server 登記檔 ───────────────────────────────────────────

/// `~/.pixel-agents/servers/<pid>-<port>.json`：hook 小程式靠它找到 server。
pub const SERVERS_DIR: &str = "servers";
pub const MIN_PORT: u16 = 1;
pub const MAX_PORT: u16 = 65_535;
/// 登記檔格式版本；只加欄位不用升（讀的一方本來就容忍未知欄位）。
pub const SERVER_REGISTRY_PROTOCOL_VERSION: u32 = 1;

// ── WebSocket 關閉碼（應用程式範圍 4000-4999）──────────────

/// `/terminal/:agentId` 的 `?token=` 不對。
pub const WS_CLOSE_UNAUTHORIZED: u16 = 4001;
/// Origin 不是這個 server 自己：WebSocket 不受 CORS 限制，這是擋住隨便一個網頁連進來的唯一關卡。
pub const WS_CLOSE_FORBIDDEN_ORIGIN: u16 = 4003;
/// 這個 agent 在本 server 沒有 PTY（沒開過或已結束）。路由只會接上，不會開新的。
pub const WS_CLOSE_NO_SESSION: u16 = 4004;

pub const HOOK_EVENT_BUFFER_MS: u64 = 5_000;
/// SessionEnd(reason=clear/resume) 之後等 SessionStart 的寬限期；
/// CLI 在中間當掉時才不會留下一個永遠 pendingClear 的殭屍 agent。
pub const SESSION_END_GRACE_MS: u64 = 2000;
pub const MAX_HOOK_BODY_SIZE: usize = 65_536;

// ── 終端機 ──────────────────────────────────────────────────

/// 本機名稱：只有用這些 Host 連進來、又帶對 token 的連線才有權限。
pub const LOOPBACK_HOSTNAMES: [&str; 3] = ["127.0.0.1", "localhost", "::1"];
/// 畫面鏡像保留的捲動行數；跟瀏覽器的 TERMINAL_SCROLLBACK_LINES 一樣，重接時才還原得一樣深。
pub const TERMINAL_MIRROR_SCROLLBACK_LINES: usize = 5_000;
/// 選滑鼠編碼的 DEC 私有模式。xterm 的 serialize 外掛會還原滑鼠追蹤但不還原編碼，所以還原時另外補上。
pub const TERMINAL_MOUSE_ENCODING_SGR: &str = "\x1b[?1006h";
pub const TERMINAL_MOUSE_ENCODING_SGR_PIXELS: &str = "\x1b[?1016h";
pub const TERMINAL_DEFAULT_COLS: u16 = 80;
pub const TERMINAL_DEFAULT_ROWS: u16 = 24;
pub const TERMINAL_TERM_NAME: &str = "xterm-256color";
/// 環境裡沒有任何語系設定時補的 LANG（launchd 啟動的程式沒有；沒有的話 macOS 的 pbcopy 會把 UTF-8 當 Mac Roman）。
pub const TERMINAL_DEFAULT_LANG: &str = "en_US.UTF-8";
/// 先溫和結束，等這麼久還沒結束才強制結束。
pub const TERMINAL_KILL_GRACE_MS: u64 = 2_000;
/// 關閉時在強制結束之後再多等多久讓結束事件到齊。
pub const TERMINAL_SHUTDOWN_SLACK_MS: u64 = 1_000;
/// 沒帶 token 的 /ws 連線收到的 terminalAvailability 原因。
pub const TERMINAL_REQUIRES_TOKEN_REASON: &str =
    "Open the URL the CLI printed (with its ?token=), at localhost or a name passed with --allowed-host, to launch agents from this browser.";
pub const DIRECTORY_WRITE_FAILED_REASON: &str =
    "Couldn't save the change: writing ~/.pixel-agents/config.json failed (see the host's log).";
/// 伺服器 token 檔（0600，跟 server.json 放一起）；工坊本體與 pixel-agents-mcp 都讀它。
pub const STANDALONE_TOKEN_FILE_NAME: &str = "standalone-token";

// ── ~/.pixel-agents 的檔案 ──────────────────────────────────

pub const PIXEL_AGENTS_DIR: &str = ".pixel-agents";
pub const LAYOUT_FILE_NAME: &str = "layout.json";
pub const JSON_FILE_POLL_INTERVAL_MS: u64 = 2000;
pub const LAYOUT_REVISION_KEY: &str = "layoutRevision";
pub const CONFIG_FILE_NAME: &str = "config.json";
pub const USAGE_LIMITS_FILE_NAME: &str = "usage-limits.json";
pub const USAGE_UNCHANGED_REFRESH_MS: u64 = 60_000;
pub const CHARACTER_PROFILES_FILE_NAME: &str = "characters.json";
pub const WARDROBE_ITEMS_FILE_NAME: &str = "wardrobe-items.json";
/// agent 的 repeat 上限（防止遠端或手改的資料存進超出範圍的值）。
pub const MAX_CHARACTER_REPEAT: u32 = 1_000;

// ── 最近對話（側欄）─────────────────────────────────────────

pub const CONVERSATIONS_FILE_NAME: &str = "conversations.json";
pub const CONVERSATION_LOOKS_MAX: usize = 500;
pub const CONVERSATIONS_PER_DIRECTORY: usize = 5;
pub const CONVERSATIONS_LIMIT_MAX: usize = 2_000;
pub const CONVERSATIONS_LIMIT_ENTRIES_MAX: usize = 200;
pub const CONVERSATION_QUERY_MAX_CHARS: usize = 200;
pub const NEW_CONVERSATION_TITLE: &str = "New conversation";

pub const MAX_CARD_ORDER_LENGTH: usize = 1_000;
