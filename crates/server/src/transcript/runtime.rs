//! agent 生命週期：`agentRuntime.ts`＋`agentPersistence.ts` 的 `restoredAgentInit`。
//!
//! TS 的 AgentRuntime 在建構時把 fileWatcher、transcriptParser、hookEventHandler 用 callback 互相接起來；
//! 這裡沒有 callback：hooks 區塊直接呼叫下面的 `on_*`，watcher／parser 直接呼叫 `remove_agent` 等函式。
//! 各函式的行為照 TS 同名方法（`removeAgent`、`removeTeammate`、`closeAgent`……），log 文字也照搬（除錯時好對照）。
//!
//! 計時器：等待／允許計時器用 `core::timers`（locator 是 `core::timers::main_store`）；移除 agent 時要一併取消
//! 它的計時器、監看與「等對話紀錄出現」的工作。

use std::path::PathBuf;

use crate::core::agent::AgentState;
use crate::core::messages::AgentId;
use crate::core::provider::TeamProvider;
use crate::core::schemas::PersistedAgent;
use crate::core::world::World;

// ── hooks 區塊呼叫的生命週期反應（TS 的 SessionLifecycleCallbacks）──

/// hook 收到一個還沒有 agent 的 session。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalSession {
    pub session_id: String,
    pub transcript_path: Option<PathBuf>,
    pub cwd: PathBuf,
}

/// 外部 session（工坊外開的 Claude）：是已追蹤的 lead 的隊友就接成隊友；否則專案有追蹤或開了「看所有 session」才認領。
pub fn on_external_session_detected(world: &mut World, session: ExternalSession) {
    let _ = (world, session);
    todo!("transcript 區塊")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionClear {
    pub agent_id: AgentId,
    pub new_session_id: String,
    pub new_transcript_path: Option<PathBuf>,
}

/// `/clear`：agent 換到新的對話紀錄與 session id（重新登記 hook 路由）。
pub fn on_session_clear(world: &mut World, clear: SessionClear) {
    let _ = (world, clear);
    todo!("transcript 區塊")
}

/// `--resume`：這份對話紀錄可以再被認領（清掉 dismiss 與啟動時記下的修改時間）。
pub fn on_session_resume(world: &mut World, transcript_path: &std::path::Path) {
    let _ = (world, transcript_path);
    todo!("transcript 區塊")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionEnd {
    pub agent_id: AgentId,
    pub reason: String,
}

/// SessionEnd：dismiss 對話紀錄、移除隊友與子 agent；外部 agent 連自己一起移除。
pub fn on_session_end(world: &mut World, end: SessionEnd) {
    let _ = (world, end);
    todo!("transcript 區塊")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeammateDetected {
    pub parent_agent_id: AgentId,
    pub session_id: String,
    pub agent_type: String,
}

/// lead 產生了隊友：掃描隊友的對話紀錄（inline 隊友不登記 hook 路由：它們跟 lead 共用 session id）。
pub fn on_teammate_detected(world: &mut World, detected: TeammateDetected) {
    let _ = (world, detected);
    todo!("transcript 區塊")
}

pub fn on_teammate_removed(world: &mut World, teammate_id: AgentId) {
    let _ = (world, teammate_id);
    todo!("transcript 區塊")
}

// ── 移除 ──

/// 停止監看、取消計時器、從 store 移除並存檔。
pub fn remove_agent(world: &mut World, agent_id: AgentId) {
    let _ = (world, agent_id);
    todo!("transcript 區塊")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoveTeammate {
    pub teammate_id: AgentId,
    /// 只用於 log（'team-config'、'hooks'、'background-complete'、'team-switch'）。
    pub source: &'static str,
}

/// 移除一個隊友；團隊沒人了就拿掉 lead 的 LEAD 標記（teamName 保留）。
pub fn remove_teammate(world: &mut World, request: RemoveTeammate) {
    let _ = (world, request);
    todo!("transcript 區塊")
}

pub fn remove_teammates(world: &mut World, lead_id: AgentId) {
    let _ = (world, lead_id);
    todo!("transcript 區塊")
}

/// 使用者（或程序結束）關掉 agent：先移除隊友與子 agent，dismiss 對話紀錄，再移除自己。
pub fn close_agent(world: &mut World, agent_id: AgentId) {
    let _ = (world, agent_id);
    todo!("transcript 區塊")
}

// ── 掃描與還原 ──

/// 專案資料夾的掃描（新的對話紀錄、/clear 產生的新檔）。
pub fn start_project_scan(world: &mut World, project_dir: &std::path::Path) {
    let _ = (world, project_dir);
    todo!("transcript 區塊")
}

/// 外部 session 的掃描（其他終端機開的 Claude）。重複呼叫不會開第二個。
pub fn start_external_scanning(world: &mut World, project_dir: &std::path::Path) {
    let _ = (world, project_dir);
    todo!("transcript 區塊")
}

/// stale 檢查（對話紀錄被刪掉）、ended 檢查（CLI 程序結束）、暫停的背景 agent 檢查。重複呼叫不會開第二組。
pub fn start_stale_check(world: &mut World) {
    let _ = world;
    todo!("transcript 區塊")
}

/// 從存檔還原外部 agent（只有外部的：server 開的 PTY 跟著上一個 server 一起結束了）。
/// 已結束的 session、背景 agent 的子角色、對話紀錄不存在的都跳過；更新 `next_agent_id`；存檔。
pub fn restore_external_agents(world: &mut World) {
    let _ = world;
    todo!("transcript 區塊")
}

/// 停掉所有掃描、監看、計時器，agent 與存檔保持原樣。
pub fn stop(world: &mut World) {
    let _ = world;
    todo!("transcript 區塊")
}

/// `stop` 再移除所有 agent（工坊關閉：終端機都結束了，下次啟動不該還原它們）。
pub fn dispose(world: &mut World) {
    let _ = world;
    todo!("transcript 區塊")
}

// ── 還原用的純計算 ──

#[derive(Clone, Copy)]
pub struct RestoreAgent<'a> {
    pub persisted: &'a PersistedAgent,
    pub is_external: bool,
    /// 用來讀對話紀錄裡的背景 agent 完成通知（沒有團隊功能的提供者傳 None）。
    pub team: Option<&'a dyn TeamProvider>,
}

/// 存檔 → AgentState（TS 的 `createAgentState({ ...restoredAgentInit(p), isExternal })`）。
/// - sessionId 缺少時用對話紀錄檔名（去掉 `.jsonl`）；directoryName 缺少時用舊欄位 folderName。
/// - 還在跑的背景 agent 才保留：用 [`super::spawns::still_running_spawns`] 過濾掉對話紀錄裡已經完成的
///   （server 沒在跑時寫入的完成通知，存檔沒機會更新）。會讀對話紀錄，所以只在 World 執行緒上呼叫。
/// - 有名字（agentName）的是隊友，絕不還原成 lead。
/// - 舊存檔的 clothesHue／hueShift（角度）轉成 repeat：0 度是 0，其他是 1。
pub fn restored_agent(request: RestoreAgent<'_>) -> AgentState {
    let _ = request;
    todo!("transcript 區塊")
}
