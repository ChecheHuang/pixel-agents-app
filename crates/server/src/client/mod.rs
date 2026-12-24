//! 區塊 (d) 前端訊息：`/ws` 上收到的每一則 client 訊息的處理，以及 `webviewReady` 時送出的完整初始狀態。
//!
//! 取代的 TS 檔（`pixel-agents/server/src/`）：
//! - `clientMessageHandler.ts` → 本檔與子模組
//! - `agentDiagnostics.ts` → [`diagnostics`]
//!
//! 介面：
//! - http 區塊的 `/ws` 處理呼叫 [`ClientConnection`]、[`handle_client_message`]。
//! - 工坊在同一個程序裡直接呼叫（不再繞 `/ws` 或頁面）：[`launch_agent`]、[`resume_conversation`]、[`close_agent`]、
//!   [`save_directory`]、[`remove_directory`]、[`agents_snapshot`]。它們跟 `/ws` 的處理共用同一組 World 上的函式
//!   （`execute::launch_on_world` 等），兩條路不會各改各的。
//!
//! ## 怎麼拆
//!
//! - [`route`]：訊息 → [`route::Command`]（純計算：唯讀拒絕、欄位檢查、搜尋要帶回的欄位、座位外觀的範圍）。
//! - [`burst`]：`webviewReady` 的開場順序（純計算 `initial_burst`）與讀齊狀態的那一個 World 工作。
//! - [`views`]：從狀態組訊息（設定、資料夾、existingAgents、終端機可用性），開場、拒絕、廣播共用。
//! - [`execute`]：薄的一層，照 Command 呼叫其他區塊並把回覆寫進 channel。
//! - [`hooks_flow`]：hook 開關、同意詢問、用量條（安裝／移除與偏好的先後）。
//!
//! ## 順序保證（其他程式依賴的）
//!
//! 1. **同一條連線的訊息嚴格依序處理。** [`handle_client_message`] 會 `await` 到這則訊息的所有工作做完（包括 async 的
//!    hook 安裝、素材重載、`spawn_blocking` 的對話掃描、以及寫進 channel 的回覆）才回來。http 區塊每條連線用一個迴圈
//!    「收一則、await 處理、再收下一則」，就跟 Node 的單執行緒事件迴圈一樣：後一則的效果不會跑到前一則之前。
//!    （Node 其實沒有等 async 的 hook 安裝做完；這裡等，比 Node 更嚴格，不會改變任何外部看到的順序。）
//! 2. **`requestDiagnostics` 是同步回答的屏障。** 它的回覆在 World 執行緒上算、在同一個 World 工作裡寫進 channel。
//!    加上第 1 點，前面每一則訊息的回覆都已經寫進同一條 channel，所以工坊的 MCP 收到 `agentDiagnostics` 時，
//!    前面送的訊息一定都處理完了、回覆也都在它前面。
//! 3. **`closeAgent` 先 `agentClosed`、PTY 真的結束才 `terminalSessionClosed`。** World 工作裡先叫 terminal 區塊的
//!    `dispose`（只是送出結束訊號），再叫 transcript 的 `close_agent`（當下廣播 agentClosed）。PTY 程序真的結束時，
//!    terminal 區塊的結束工作才用 `runtime.exec` 排一個新的 World 工作廣播 terminalSessionClosed——一定排在這個工作之後。
//! 4. **回覆與廣播的先後一致。** 直接回覆（`ClientChannel::send`）與廣播都在 World 執行緒上寫進連線的同一條 channel，
//!    所以「先廣播 directoriesLoaded、再回 directorySaved」這類順序就是程式碼的順序。
//!
//! ## 跟 Node 不同的地方
//!
//! - 欄位型別不對的訊息整則忽略（TS 會照樣轉型使用），見 `core::messages` 的 `ClientMessage` 說明。
//!   `setHooksEnabled`／`setUsageBridgeEnabled` 的 `enabled` 必須是布林（TS 用真值判斷；前端只送布林）。
//! - `settingsLoaded.extensionVersion` 在編譯時讀 `PIXEL_AGENTS_VERSION` 環境變數（Node 是建置時蓋進去的）。
//!
//! ## 要用真的 Claude session 驗證
//!
//! - 開新分頁（有 token／沒 token）各一次：畫面、設定、角色、版面、agent 都跟 Node 版一致；沒 token 的分頁改不了任何東西。
//! - 第一次安裝 hook 的同意對話框：同意、拒絕、「之後再說」再改答案。
//! - 存版面、換角色外觀、拖卡片順序、加資料夾、搜尋與接續對話、加外部素材資料夾後重載。

mod burst;
pub mod diagnostics;
mod execute;
mod hooks_flow;
pub(crate) mod nap;
mod projects;
mod route;
mod views;

use std::path::PathBuf;
use std::sync::Arc;

use serde::Serialize;
use serde_json::{Map, Value};

use crate::core::context::ServerContext;
use crate::core::messages::{AgentId, ServerMessage};
use crate::core::store::{Access, ClientChannel, SubscriberId};
use crate::core::world::{World, WorldStopped};
use crate::persistence::directories::{self, DirectoryEdit, DirectoryMessage};

use execute::{LaunchChoice, LaunchInputs, ResumeInputs};

/// 一條 `/ws` 連線。http 區塊在連線建立時（訂閱廣播之後）建立，斷線時 `unsubscribe`。
#[derive(Debug, Clone)]
pub struct ClientConnection {
    pub channel: ClientChannel,
    pub access: Access,
    /// 在主 store 廣播器上的訂閱（斷線時取消）。
    pub subscriber: SubscriberId,
}

/// 處理一則訊息（已經是 JSON）。不是物件、沒有 `type`、不認得的都安靜地忽略；錯誤只記 log，不斷線。
/// 回來時這則訊息的效果與回覆都已經完成（見模組說明的「順序保證」）：呼叫端要一則一則 await。
pub async fn handle_client_message(ctx: &Arc<ServerContext>, connection: &ClientConnection, message: Value) {
    let command = route::route(message, connection.access);
    if let Err(stopped) = execute::execute(ctx, connection, command).await {
        // 只會在伺服器關閉途中發生：沒有人可以回覆了。
        eprintln!("[Pixel Agents] {stopped}");
    }
}

// ── 程序內呼叫（工坊直接用，不經過 /ws）──────────────────────

/// 要開哪一種 agent。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchKind {
    Claude,
    /// 普通終端機。terminal 區塊的 launcher 目前只會開 Claude（沒有「換指令」的選項），所以先回 [`LaunchError::UnsupportedKind`]。
    Shell,
}

#[derive(Debug, Clone)]
pub struct LaunchRequest {
    /// 在哪個資料夾開；None＝主機資料夾。
    pub directory_path: Option<PathBuf>,
    pub kind: LaunchKind,
    /// 名冊選的角色（範圍不對就由 server 自己挑）。
    pub palette: Option<u32>,
}

#[derive(Debug, thiserror::Error)]
pub enum LaunchError {
    #[error("這個 server 還不能開 {0:?} 類型的 agent")]
    UnsupportedKind(LaunchKind),
    /// 終端機不能用、資料夾不存在之類（細節 terminal 區塊已經記 log）。
    #[error("開 agent 失敗")]
    NotLaunched,
    #[error(transparent)]
    Stopped(#[from] WorldStopped),
}

/// 開一個 agent，回傳它的 id。跟 `/ws` 的 `launchAgent` 走同一個函式（名冊記錄、權限設定都一樣）。
pub async fn launch_agent(ctx: &Arc<ServerContext>, request: LaunchRequest) -> Result<AgentId, LaunchError> {
    if request.kind != LaunchKind::Claude {
        return Err(LaunchError::UnsupportedKind(request.kind));
    }
    let choice = LaunchChoice {
        directory_path: request.directory_path,
        palette: request.palette.map_or(Value::Null, Value::from),
    };
    let inputs = LaunchInputs::from_context(ctx, choice);
    ctx.runtime.call(move |world| execute::launch_on_world(world, &inputs)).await?.ok_or(LaunchError::NotLaunched)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResumeRequest {
    pub session_id: String,
    /// 對話所在的資料夾（`conversationsLoaded` 裡的 `path`）。
    pub directory_path: String,
}

/// 接續一段對話，回傳新 agent 的 id。這個 session 已經在辦公室裡、或請求不合法（不是 UUID、找不到對話紀錄）時回 None
/// （原因已記 log；跟 `/ws` 一樣不回覆錯誤）。
pub async fn resume_conversation(ctx: &Arc<ServerContext>, request: ResumeRequest) -> Result<Option<AgentId>, WorldStopped> {
    let message = Map::from_iter([
        ("type".to_owned(), Value::from("resumeConversation")),
        ("sessionId".to_owned(), Value::from(request.session_id)),
        ("directoryPath".to_owned(), Value::from(request.directory_path)),
    ]);
    let inputs = ResumeInputs::from_context(ctx, message);
    ctx.runtime.call(move |world| execute::resume_on_world(world, &inputs)).await
}

/// 關掉一個 agent（我們開的或外部的）。回傳有沒有這個 agent。順序保證同 `/ws` 的 closeAgent。
pub async fn close_agent(ctx: &Arc<ServerContext>, id: AgentId) -> Result<bool, WorldStopped> {
    let terminals = Arc::clone(&ctx.terminals);
    ctx.runtime.call(move |world| execute::close_on_world(world, &terminals, id)).await
}

/// 存一個使用者資料夾（新增或改名）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveDirectoryRequest {
    pub path: String,
    /// 顯示名稱；None＝用資料夾名。
    pub name: Option<String>,
    /// 改既有的那一筆時，原本的路徑（`saveDirectory` 的 `previousPath`）。
    pub previous_path: Option<String>,
}

impl SaveDirectoryRequest {
    /// 組成跟 `/ws` 一樣的訊息物件，交給同一個驗證（persistence 區塊的 `handle_directory_message`）。
    fn to_message(&self) -> Map<String, Value> {
        [("path", Some(&self.path)), ("name", self.name.as_ref()), ("previousPath", self.previous_path.as_ref())]
            .into_iter()
            .filter_map(|(key, value)| value.map(|v| (key.to_owned(), Value::from(v.as_str()))))
            .collect()
    }
}

/// 存資料夾：成功時每個辦公室都收到新的清單；回傳給發訊者的回覆（`directorySaved` 或 `directoryRejected`）。
pub async fn save_directory(ctx: &Arc<ServerContext>, request: SaveDirectoryRequest) -> Result<Option<ServerMessage>, WorldStopped> {
    let message = request.to_message();
    let host = ctx.host_directory.clone();
    ctx.runtime.call(move |world| edit_directory_in_process(world, DirectoryCall { host, edit: DirectoryEdit::Save(&message) })).await
}

/// 移除資料夾（不存在也照樣廣播一次清單，跟 `/ws` 一樣）。
pub async fn remove_directory(ctx: &Arc<ServerContext>, path: String) -> Result<(), WorldStopped> {
    let message = Map::from_iter([("path".to_owned(), Value::from(path))]);
    let host = ctx.host_directory.clone();
    ctx.runtime
        .call(move |world| edit_directory_in_process(world, DirectoryCall { host, edit: DirectoryEdit::Remove(&message) }))
        .await
        .map(drop)
}

struct DirectoryCall<'a> {
    host: PathBuf,
    edit: DirectoryEdit<'a>,
}

/// 跟 `/ws` 同一個處理與順序（先廣播清單），只是「給發訊者」的回覆改成回傳值。
fn edit_directory_in_process(world: &mut World, call: DirectoryCall<'_>) -> Option<ServerMessage> {
    let host_directories = views::shown_host_directories(world, &call.host);
    let reply = directories::handle_directory_message(DirectoryMessage { paths: &world.paths, edit: call.edit, host_directories: &host_directories });
    if let Some(broadcast) = reply.broadcast {
        world.store.broadcast(broadcast);
    }
    reply.to_sender
}

/// 一個 agent 目前的樣子（給工坊的面板與 MCP 用；不送素材，很便宜）。
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentSnapshot {
    pub id: AgentId,
    pub session_id: String,
    pub project_dir: String,
    pub jsonl_file: String,
    pub directory_name: Option<String>,
    pub is_external: bool,
    /// 有沒有我們開的終端機（外部 agent 沒有）。
    pub has_terminal: bool,
    pub palette: Option<u32>,
    pub repeat: Option<u32>,
    /// 在等使用者（回合結束）。
    pub is_waiting: bool,
    /// 正在跑的工具名稱（依開始順序）。
    pub active_tools: Vec<String>,
    pub context_tokens: u64,
    pub max_context_tokens: u64,
    pub agent_name: Option<String>,
    pub team_name: Option<String>,
    pub lead_agent_id: Option<AgentId>,
}

/// 目前所有 agent（依加入順序）。一次 World 工作讀完，不觸發開場的素材。
pub async fn agents_snapshot(ctx: &Arc<ServerContext>) -> Result<Vec<AgentSnapshot>, WorldStopped> {
    let terminals = Arc::clone(&ctx.terminals);
    ctx.runtime.call(move |world| snapshot_agents(world.store.agents(), |id| terminals.has(id))).await
}

fn snapshot_agents(agents: &crate::core::store::Agents, has_terminal: impl Fn(AgentId) -> bool) -> Vec<AgentSnapshot> {
    agents
        .iter()
        .map(|(id, agent)| AgentSnapshot {
            id,
            session_id: agent.session_id.clone(),
            project_dir: agent.project_dir.clone(),
            jsonl_file: agent.jsonl_file.clone(),
            directory_name: agent.directory_name.clone(),
            is_external: agent.is_external,
            has_terminal: has_terminal(id),
            palette: agent.palette,
            repeat: agent.repeat,
            is_waiting: agent.is_waiting,
            active_tools: agent.active_tool_names.values().cloned().collect(),
            context_tokens: agent.context_tokens,
            max_context_tokens: agent.max_context_tokens,
            agent_name: agent.agent_name.clone(),
            team_name: agent.team_name.clone(),
            lead_agent_id: agent.lead_agent_id,
        })
        .collect()
}

#[cfg(test)]
mod tests;
