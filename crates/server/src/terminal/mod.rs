//! 區塊 (a) 終端機：每個由 server 開的 agent 一個 PTY，加上畫面鏡像、`/terminal/<id>` WebSocket 與「開 agent」流程。
//!
//! 取代的 TS 檔（`pixel-agents/server/src/terminal/`）：
//! - `terminalSessions.ts`（介面、TerminalEvents）→ [`sessions`]
//! - `ptySessionManager.ts`（PTY＋headless xterm 鏡像）→ [`sessions`]＋[`mirror`]
//! - `ptyModule.ts`（找 node-pty 模組）→ [`sessions`]（改用 portable-pty，不需要「找模組」；只留「為什麼不能用」的原因字串）
//! - `terminalEnv.ts` → [`env`]
//! - `terminalRoutes.ts` → [`routes`]
//! - `standaloneAgentLauncher.ts` 的 `launchStandaloneAgent` → [`launcher`]
//!
//! 不搬：`ptyHost.ts`、`ptyHostMain.ts`、`ptyHostProtocol.ts`、`remotePtySessions.ts`（只服務開發用的 `--pty-host`：
//! PTY 放在另一個常駐程序，server 重開時 agent 不中斷），以及只為它存在的 `reattachTerminalAgents`、`survivors()`。
//! Rust server 住在工坊程序裡，工坊關掉 agent 就該一起結束。
//!
//! ## Windows／平台注意事項（從 TS 帶過來、在 portable-pty 下是否仍適用）
//!
//! - **ConPTY**：portable-pty 在 Windows 用 ConPTY（`CreatePseudoConsole`），跟 node-pty 預設相同。仍適用的坑：
//!   1. `ClosePseudoConsole` 會等輸出被讀完；讀取端停了（或讀取執行緒卡在送資料）就會死結。讀取執行緒必須
//!      一直讀到 EOF，送資料用不會阻塞的 channel（unbounded 或丟給 World 前先放進佇列），不要在讀取執行緒上等鎖。
//!   2. ConPTY 一開始會送一段自己的初始化序列（清畫面、`ESC[?25h` 等）與視窗標題；鏡像要照樣吃進去，不要過濾。
//!   3. 指令解析：portable-pty 的 `CommandBuilder` 不會套 PATHEXT 找 `claude.cmd`／`.exe`；node-pty 有一個找不到
//!      `.cmd` 的老問題，工坊為此做了 `claude-shim`（`src/main.rs`）。launcher 要用跟 Node 版相同的指令（提供者的
//!      `build_launch_command`），並在 Windows 上自己依 PATH＋PATHEXT 解析成完整路徑（`.cmd` 要經 `cmd.exe /c`）。
//! - **pty-host 程序**：不再需要（見上）。
//! - **結束整棵程序樹**：node-pty 的 `kill()` 在 unix 送 SIGHUP、2 秒後 SIGKILL（`TERMINAL_KILL_GRACE_MS`）；
//!   Windows 上 node-pty 會結束 ConPTY 底下的整個主控台程序群組。portable-pty 的 `Child::kill()` 在 Windows 只
//!   `TerminateProcess` 直接子程序，`claude.cmd` → `node` → MCP server 這些孫程序會留下來。建議：
//!   - Windows：每個 PTY 子程序開好後放進一個 Job Object（`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`），關閉 handle 就收掉
//!     整棵樹；工坊本體已經用 `win32job` 做同樣的事，可以照抄（要加 `windows-sys` 的 `Win32_System_JobObjects` feature）。
//!     注意要在子程序產生孫程序之前加入（spawn 後立刻做；ConPTY 的子程序會繼承 job）。
//!   - unix：子程序是新 session 的 leader（portable-pty 會 `setsid`），對 `-pid`（程序群組）送 SIGHUP，2 秒後 SIGKILL。
//!   - 關閉 server 時要等所有子程序結束，或等到 `TERMINAL_KILL_GRACE_MS + TERMINAL_SHUTDOWN_SLACK_MS` 的保底時間。
//! - **UTF-8 被切在兩次讀取之間**：PTY 讀到的是位元組；送給前端（JSON 字串）前要把不完整的尾巴留到下一次。
//!   Node 的 node-pty 用 `setEncoding('utf8')` 自動處理，這裡要自己做（`std::str::from_utf8` 的 `valid_up_to`）。
//!
//! ## 要用真的 Claude session 驗證的事
//!
//! - 開 agent、重新整理頁面／斷線重連後畫面一字不差（見 [`mirror`] 的清單），包含 CJK、emoji、Claude 的 spinner。
//! - 視窗縮放（resize）後重連，畫面跟沒斷線的分頁一樣。
//! - 關掉 agent（X）後 `claude`、`node` 與它開的 MCP server 全部結束（Windows 工作管理員確認沒有殘留）。
//! - 工坊關閉時所有 agent 的程序都結束；agent 自己結束（`/exit`）時前端收到 terminalSessionClosed、角色消失。
//! - 滑鼠滾輪（SGR mouse）重連後仍能捲動 Claude 的畫面。

pub mod env;
pub mod launcher;
pub mod menu;
pub mod mirror;
pub mod nap;
pub mod process;
pub mod recorder;
pub mod routes;
pub mod serialize;
pub mod sessions;

pub use sessions::{
    CreateTerminal, TerminalAttachment, TerminalError, TerminalExit, TerminalOutput, TerminalReplay, TerminalSession,
    TerminalSessions, TerminalSize,
};
