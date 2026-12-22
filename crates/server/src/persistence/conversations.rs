//! 側欄的對話清單、搜尋與接續：`conversations.ts`。對話外觀（角色、重複次數）存在
//! `~/.pixel-agents/conversations.json`（`AppPaths::conversations_file`）。
//! 清單與搜尋會掃對話紀錄：在 `spawn_blocking` 裡呼叫；標題用 hooks 區塊的 `claude::title::conversation_title`。

use std::collections::HashMap;
use std::path::PathBuf;

use serde_json::{Map, Value};

use crate::core::messages::{AgentId, AgentLook, DirectoryConversations, FoundConversation};
use crate::core::paths::AppPaths;
use crate::core::provider::HookProvider;
use crate::core::store::Agents;

/// agent 關閉時記下它的外觀，接續時穿回同一套。
#[derive(Debug, Clone, Copy)]
pub struct RecordLooks<'a> {
    pub paths: &'a AppPaths,
    pub agents: &'a Agents,
}

pub fn record_conversation_looks(request: RecordLooks<'_>) {
    let _ = request;
    todo!("persistence 區塊")
}

pub fn conversation_look(paths: &AppPaths, session_id: &str) -> Option<AgentLook> {
    let _ = (paths, session_id);
    todo!("persistence 區塊")
}

/// 角色重新編號時，存著的外觀跟著換。
pub fn remap_conversation_looks(paths: &AppPaths, remap: &dyn Fn(u32) -> Option<u32>) {
    let _ = (paths, remap);
    todo!("persistence 區塊")
}

/// 已經有 agent 在跑的 session（清單上標示「進行中」、接續時直接切過去）。
pub fn live_sessions(agents: &Agents) -> HashMap<String, AgentId> {
    let _ = agents;
    todo!("persistence 區塊")
}

/// 驗證過的接續請求。
#[derive(Debug, Clone, PartialEq)]
pub struct ResumeRequest {
    pub session_id: String,
    pub directory_path: String,
    pub transcript: PathBuf,
}

#[derive(Clone, Copy)]
pub struct ResumeInput<'a> {
    pub paths: &'a AppPaths,
    pub provider: &'a dyn HookProvider,
    pub message: &'a Map<String, Value>,
}

/// `resumeConversation` 訊息 → 請求；找不到對話紀錄或欄位不對回 Err（要回覆給前端的原因）。
pub fn resume_request(input: ResumeInput<'_>) -> Result<ResumeRequest, String> {
    let _ = input;
    todo!("persistence 區塊")
}

#[derive(Clone, Copy)]
pub struct ListConversations<'a> {
    pub paths: &'a AppPaths,
    pub provider: &'a dyn HookProvider,
    pub directories: &'a [crate::core::messages::Directory],
    /// 每個資料夾要幾筆（`conversationLimitsFrom`）。
    pub limits: &'a HashMap<String, usize>,
}

pub fn list_conversations(request: ListConversations<'_>) -> Vec<DirectoryConversations> {
    let _ = request;
    todo!("persistence 區塊")
}

pub fn conversation_limits_from(raw: &Value) -> HashMap<String, usize> {
    let _ = raw;
    todo!("persistence 區塊")
}

#[derive(Debug, Clone, PartialEq)]
pub struct ConversationQuery {
    pub query: String,
    pub request_id: Value,
}

pub fn conversation_query_from(message: &Map<String, Value>) -> Option<ConversationQuery> {
    let _ = message;
    todo!("persistence 區塊")
}

#[derive(Clone, Copy)]
pub struct SearchConversations<'a> {
    pub paths: &'a AppPaths,
    pub provider: &'a dyn HookProvider,
    pub directories: &'a [crate::core::messages::Directory],
    pub query: &'a ConversationQuery,
}

pub fn search_conversations(request: SearchConversations<'_>) -> Vec<FoundConversation> {
    let _ = request;
    todo!("persistence 區塊")
}
