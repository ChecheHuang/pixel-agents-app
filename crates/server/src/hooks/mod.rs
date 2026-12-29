//! 區塊 (c) Claude 的 hook 與狀態列：安裝到 `~/.claude/settings.json`、接收 hook 事件並路由到 agent、
//! 以及 Claude 執行的那支小程式（[`delivery`]＋`src/bin/pixel_agents_hook.rs`）。
//!
//! 取代的 TS 檔（`pixel-agents/server/src/`）：
//! - `hookEventHandler.ts` → [`handler`]；`sessionRouter.ts` → [`router`]（只有 hookEventHandler 用它）
//! - `providers/index.ts` → 本檔的 [`provider_by_id`]
//! - `providers/hook/consentGate.ts`、`consentExecutor.ts` → [`consent`]
//! - `providers/hook/claude/claude.ts` → [`claude`]（`ClaudeProvider`，實作 `core::provider::HookProvider`）
//! - `claude/claudeTeamProvider.ts` → [`claude::team`]
//! - `claude/claudeUsageBridge.ts` → [`claude::usage`]（解析）＋[`install`]（安裝）
//! - `claude/claudeHookEntries.ts`、`claude/commandIdentity.ts` → [`claude::entries`]
//! - `claude/claudeSettingsFile.ts` → [`claude::settings_file`]
//! - `claude/claudeHookInstaller.ts`、`claude/statusLineInstaller.ts`、`claude/bundledScripts.ts` → [`install`]
//! - `claude/statusLineBridge.ts` → [`claude::statusline`]
//! - `claude/conversationTitle.ts` → [`claude::title`]；`claude/liveSessions.ts` → [`claude::live_sessions`]
//! - `claude/sessionEnv.ts` → [`claude::session_env`]；`claude/constants.ts` → [`claude::constants`]；
//!   `claude/consentCopy.ts` → [`claude::consent_copy`]
//! - `claude/hooks/claude-hook.ts`、`claude/hooks/claude-statusline.ts`、`claude/hooks/serverRegistry.ts`（POST 那一半；
//!   讀登記檔在 `core::registry`）→ [`delivery`]＋`src/bin/pixel_agents_hook.rs`
//!
//! ## 其他區塊會呼叫的介面
//!
//! - http 區塊（g）：[`handle_hook_event`]（`POST /api/hooks/:providerId`）、[`provider_by_id`]、啟動時的
//!   [`install::sync_on_startup`]。
//! - client 區塊（d）：[`consent`] 的 `hooks_consent_request`／`apply_consent_choice`、[`install`] 的安裝／移除／狀態。
//! - terminal（a）與 transcript（b）：[`register_session`]／[`unregister_session`]。
//!
//! ## Hook 從 Node 腳本換成 Rust 程式：遷移規則
//!
//! Node 版寫進 `~/.claude/settings.json` 的是 `node "<家目錄>/.pixel-agents/hooks/claude-hook.js"`（12 個事件），
//! 狀態列是 `node "<...>/claude-statusline.js" [--wrap <base64url>]`。Rust 版改成：
//! - hook：`"<家目錄>/.pixel-agents/hooks/pixel-agents-hook(.exe)" hook`
//! - 狀態列：`"<...>/pixel-agents-hook(.exe)" statusline [--wrap <base64url>]`
//!
//! 1. **安裝位置固定在 `~/.pixel-agents/hooks/`**，不指向工坊執行檔旁邊：工坊是免安裝版，使用者會搬動或換版本資料夾，
//!    設定檔裡的路徑必須不跟著工坊的位置變。來源是隨工坊附帶的執行檔（`ServerContext::hook_binary_source`）。
//! 2. **先放好程式，再寫設定**：寫入順序永遠是「程式就位並確認可執行 → 改設定檔」。程式放不上去（磁碟、權限、防毒）
//!    就不改設定檔、回報錯誤；這樣設定檔裡永遠不會出現指向不存在檔案的 hook。
//! 3. **更新程式本身**：Windows 上執行中的 exe 不能覆寫也不能刪，但可以改名。做法：寫到 `pixel-agents-hook.exe.new` →
//!    舊檔改名成 `.old` → 新檔改名就位 → 盡力刪 `.old`（刪不掉就下次啟動再刪）。內容相同（比對大小＋雜湊）就不動。
//!    unix 直接寫暫存檔再 rename（覆蓋執行中的檔案沒問題），權限 0755。
//! 4. **「是我們的」的判斷**沿用 Node 版的規則（`claude::entries`）：只看指令的第一個 token（`node <腳本>` 取腳本）、
//!    必須是絕對路徑、轉小寫後以下列其中一個「以分隔符號開頭」的後綴結尾：
//!    `/.pixel-agents/hooks/claude-hook.js`（Node 版）、`/pixel-agents-hook.js`（更早的舊名）、
//!    `/.pixel-agents/hooks/pixel-agents-hook.exe`、`/.pixel-agents/hooks/pixel-agents-hook`（Rust 版）。
//!    狀態列另有 `/.pixel-agents/hooks/claude-statusline.js`。第一個 token 的解析要同時接受 `node "<腳本>"` 與
//!    `"<exe>" hook` 兩種形式。不符合的一律當成使用者的，永遠不改、不刪、不重排。
//! 5. **升級時自動換掉舊的 Node 指令**：啟動時（[`install::sync_on_startup`]），只要設定檔裡有任何「我們的」hook：
//!    - 使用者同意過且 hook 開著 → 重新安裝：每個事件裡刪掉我們的舊項目、加上新項目（Node 版 installEntries 的邏輯，
//!      本來就是「先刪我們的再加」，所以舊的 Node 指令會被取代）；不在 12 個事件清單裡的事件（UserPromptSubmit、
//!      TaskCreated）也刪掉我們的項目。Node 版「還沒同意但已經裝了 → 視為同意」的規則照搬。
//!    - hook 關著（使用者關掉過；關的當下就已經移除了我們的項目）→ 跟 Node 版一樣不動設定檔，唯一的例外是
//!      「指向不存在檔案」的項目（第一個 token 的檔案不在了）要移除：那種 hook 每個事件都會報錯。
//!      不無條件移除，是因為 VS Code 擴充套件裝的項目長得跟我們一樣（見第 8 點），刪了會弄壞它。
//!    - 狀態列是我們的 Node 指令 → 換成 Rust 指令，**原封不動地保留被包住的使用者指令**（先用 `wrapped_status_line_command`
//!      解出來，再用新格式包回去；解不出來＝被手動改過，就不動它）。
//! 6. **只刪我們清空的 key**：某個事件因為移除我們的項目而變空才刪 key；使用者自己留的空陣列不動。`hooks` 整個變空才刪。
//! 7. **改設定檔的方式**照 `claudeSettingsFile.ts`：讀不懂（JSON 錯誤）就拒絕、不覆寫；第一次修改前備份成
//!    `settings.json.pixel-agents.backup`（檔案只有我們寫的東西時不備份）；寫暫存檔再 rename；讀到寫之間檔案被別人改了
//!    就重試（3 次、間隔 100ms）；保留原本的檔案權限，新檔 0600。
//! 8. **舊的 `claude-hook.js`、`claude-statusline.js` 不刪**：pixel-agents 的 VS Code 擴充套件也會安裝同一個路徑的腳本與
//!    hook。兩邊同時存在時會互相把對方的指令換掉（兩者都會送到所有登記中的 server，功能上不會壞），這是已知的取捨。
//! 9. **使用者關掉 hook**：移除所有形式（Node 與 Rust）的項目；`pixel-agents-hook` 執行檔留著（沒有東西指向它就不會執行）。
//!
//! ## hook 程式（`pixel-agents-hook`）的行為
//!
//! 跟 Node 腳本一樣「盡力而為、永遠安靜地以 0 結束」：讀 stdin 的 JSON → `core::registry::live_servers`
//! → 對每個 server 平行 `POST /api/hooks/claude`（Bearer token，逾時 2 秒）→ 結束。任何失敗都不能讓 Claude 看到錯誤或卡住。
//! 狀態列模式：先執行被包住的使用者指令並把它的輸出原樣印出，再把 stdin 的 JSON POST 到 `/api/usage/claude`。
//! 用標準函式庫的 `TcpStream` 寫最小的 HTTP/1.1 請求（不要拉 tokio／hyper 進來：每個 hook 事件都會啟動一次，啟動時間要短）。
//!
//! ## 要用真的 Claude session 驗證
//!
//! - 從 Node 版升級：設定檔裡舊的 `node ".../claude-hook.js"` 被換成新指令、其他使用者 hook 一個字都沒變、備份檔正確。
//! - Windows 上 Claude 經 Git Bash 執行 `"C:\Users\...\pixel-agents-hook.exe" hook`：引號與反斜線能正確執行。
//! - 每個事件（SessionStart、PreToolUse、Stop、PermissionRequest、SessionEnd、Subagent*）都送到 server、角色反應即時。
//! - 狀態列：原本有自訂狀態列的使用者，換版後自訂內容照樣顯示，用量條有數字；關掉後恢復成原本的指令。
//! - 工坊沒在跑時 hook 立刻結束（不拖慢 Claude）。

pub mod claude;
pub mod consent;
pub mod delivery;
pub mod handler;
pub mod image_paths;
pub mod install;
pub mod iso_time;
pub mod plugin;
pub mod router;


use std::collections::HashMap;
use std::sync::{Arc, OnceLock};

use crate::core::messages::AgentId;
use crate::core::paths::AppPaths;
use crate::core::provider::HookProvider;
use crate::core::schemas::HookEvent;
use crate::core::world::{TimerId, World};

/// hooks 區塊在 World 裡的狀態（session → agent 路由、還沒認領的 session 的暫存事件、SessionEnd 的寬限計時器）。
/// `new()` 必須能在測試的 World 裡直接建立。
pub struct HookState {
    router: router::SessionRouter,
    /// 暫存事件的過期清理；暫存是空的時候是 None（不排計時器）。
    prune_timer: Option<TimerId>,
    /// SessionEnd(clear/resume) 的寬限計時器，每個 agent 最多一個。
    grace_timers: HashMap<AgentId, TimerId>,
    /// 協定版本不符的警告只印一次。
    warned_protocol: bool,
    lifecycle: handler::LifecycleSink,
}

impl HookState {
    pub fn new() -> Self {
        Self {
            router: router::SessionRouter::default(),
            prune_timer: None,
            grace_timers: HashMap::new(),
            warned_protocol: false,
            lifecycle: handler::transcript_sink(),
        }
    }

    /// 換掉生命週期反應的接收端（測試用；TS 的 setLifecycleCallbacks）。
    pub fn set_lifecycle_sink(&mut self, sink: handler::LifecycleSink) {
        self.lifecycle = sink;
    }

    /// 這個 session 目前對應的 agent。
    pub fn agent_for_session(&self, session_id: &str) -> Option<AgentId> {
        self.router.resolve(session_id)
    }
}

impl Default for HookState {
    fn default() -> Self {
        Self::new()
    }
}

/// 依 id 找提供者（TS 的 `hookProviderById`；目前只有 `claude`）。家目錄取自環境（`AppPaths::from_env`）；
/// 已經有 World 的地方請直接用 `world.provider`。建立一次後重複使用。
pub fn provider_by_id(id: &str) -> Option<Arc<dyn HookProvider>> {
    static CLAUDE: OnceLock<Option<Arc<dyn HookProvider>>> = OnceLock::new();
    if id != claude::CLAUDE_PROVIDER_ID {
        return None;
    }
    CLAUDE
        .get_or_init(|| AppPaths::from_env().map(|paths| Arc::new(claude::ClaudeProvider::new(Arc::new(paths))) as Arc<dyn HookProvider>))
        .clone()
}

#[derive(Debug, Clone, PartialEq)]
pub struct IncomingHookEvent {
    pub provider_id: String,
    /// 已經驗證過有 `hook_event_name` 與 `session_id`（`core::schemas::hook_event_identity`）。
    pub event: HookEvent,
}

/// `POST /api/hooks/:providerId` 的事件：還沒有 agent 的 session 先暫存（`HOOK_EVENT_BUFFER_MS`），
/// 有 agent 就依事件更新狀態並廣播；生命週期反應呼叫 transcript 區塊的 `on_*`。
pub fn handle_hook_event(world: &mut World, incoming: IncomingHookEvent) {
    handler::handle_event(world, incoming);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionAgent {
    pub session_id: String,
    pub agent_id: AgentId,
}

/// 登記 session → agent，並立刻處理這個 session 暫存的事件。
pub fn register_session(world: &mut World, session: SessionAgent) {
    let flushed = world.hooks.router.register(session);
    handler::stop_prune_timer_if_idle(world);
    flushed.into_iter().for_each(|buffered| {
        handle_hook_event(world, IncomingHookEvent { provider_id: buffered.provider_id, event: buffered.event });
    });
}

pub fn unregister_session(world: &mut World, session_id: &str) {
    world.hooks.router.unregister(session_id);
}

/// 取消所有暫存與計時器（server 關閉）。
pub fn dispose(world: &mut World) {
    handler::stop_prune_timer(world);
    let grace: Vec<TimerId> = world.hooks.grace_timers.drain().map(|(_, timer)| timer).collect();
    grace.into_iter().for_each(|timer| world.scheduler.cancel(timer));
    world.hooks.router.clear();
}
