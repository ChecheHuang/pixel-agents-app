//! 工坊要的摘要狀態（working／waiting-for-permission／question／idle）：純函式，**還沒接到任何地方**。
//!
//! 目前「在等你」有三個地方各自判斷（見 `docs/takeover-inventory.md` §1 最後一段）：server 的 agentStatus／
//! agentToolPermission 廣播（本區塊照 TS 搬，規則不變）、工坊 `src/agent-status.js` 的 `statusOf`、MCP 的
//! `office.rs`。這個函式忠實搬 `agent-status.js` 的 `statusOf`（約 245–260 行），讓工坊之後改成在同一個程序裡
//! 問 server 時有現成的一份，不再發明新的規則。
//!
//! 輸入是工坊看得到的東西（每個工具的狀態文字、是否結束、是否標成等允許；有沒有權限泡泡；角色是否在動），
//! 而不是 `AgentState`：server 不保留已結束的工具，可是「過期的權限泡泡」規則正要看「有工具、但全部結束了」。
//! 接上時要由呼叫端（前端狀態或 server 另外記的工具歷史）組出 [`StatusInputs`]。
//!
//! 2026-12-22 評估後**先不接**：工坊頁面與 MCP 都是用記憶體裡已有的資料算（頁面讀 pixel-agents 的狀態、MCP 疊 `/ws` 訊息），
//! 沒有重複讀檔；server 要算就得另外記工具歷史（它不保留已結束的工具）。等前端原生化、通知改成 server 事件時再接。

/// 這些工具狀態代表 agent 在問使用者問題（`agent-status.js` 的 `QUESTION_STATUSES`）。
/// 是 fork 輸出的繁體中文狀態文字，跟 `format_tool_status` 的翻譯一起改。
pub const QUESTION_STATUSES: [&str; 2] = ["等你回答", "使用 ExitPlanMode"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolView {
    pub status: String,
    pub is_done: bool,
    /// 前端的 `permissionWait`：這個工具被標成在等允許。
    pub is_permission_wait: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusInputs {
    pub tools: Vec<ToolView>,
    /// 角色頭上是權限泡泡（`bubbleType === 'permission'`）。
    pub has_permission_bubble: bool,
    /// 角色在動（`isActive`）。
    pub is_active: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkshopStatus {
    Working,
    WaitingForPermission,
    Question,
    Idle,
}

/// `statusOf`：問題優先於權限；權限泡泡只有在還有沒結束的工具（或根本沒有工具）時才算——工具都結束了還掛著的
/// 泡泡是過期的（hook 沒送清除），不算在等你。都不是就看角色在不在動。
pub fn workshop_status(inputs: &StatusInputs) -> WorkshopStatus {
    let unfinished: Vec<&ToolView> = inputs.tools.iter().filter(|tool| !tool.is_done).collect();
    if unfinished.iter().any(|tool| QUESTION_STATUSES.contains(&tool.status.as_str())) {
        return WorkshopStatus::Question;
    }
    if unfinished.iter().any(|tool| tool.is_permission_wait) {
        return WorkshopStatus::WaitingForPermission;
    }
    let is_stale_bubble = !inputs.tools.is_empty() && unfinished.is_empty();
    if inputs.has_permission_bubble && !is_stale_bubble {
        return WorkshopStatus::WaitingForPermission;
    }
    if inputs.is_active {
        WorkshopStatus::Working
    } else {
        WorkshopStatus::Idle
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(status: &str) -> ToolView {
        ToolView { status: status.into(), is_done: false, is_permission_wait: false }
    }

    fn inputs(tools: Vec<ToolView>) -> StatusInputs {
        StatusInputs { tools, has_permission_bubble: false, is_active: false }
    }

    #[test]
    fn unfinished_question_tool_wins_over_permission() {
        let tools = vec![ToolView { is_permission_wait: true, ..tool("執行指令") }, tool("等你回答")];
        assert_eq!(workshop_status(&StatusInputs { has_permission_bubble: true, ..inputs(tools) }), WorkshopStatus::Question);
        assert_eq!(workshop_status(&inputs(vec![tool("使用 ExitPlanMode")])), WorkshopStatus::Question);
    }

    #[test]
    fn finished_question_tool_does_not_count() {
        let done = ToolView { is_done: true, ..tool("等你回答") };
        assert_eq!(workshop_status(&StatusInputs { is_active: true, ..inputs(vec![done]) }), WorkshopStatus::Working);
    }

    #[test]
    fn unfinished_permission_wait_tool_is_waiting() {
        let waiting = ToolView { is_permission_wait: true, ..tool("執行指令") };
        assert_eq!(workshop_status(&inputs(vec![waiting])), WorkshopStatus::WaitingForPermission);
    }

    #[test]
    fn permission_bubble_counts_with_no_tools_or_an_unfinished_one() {
        let bubble = |tools| StatusInputs { has_permission_bubble: true, ..inputs(tools) };
        assert_eq!(workshop_status(&bubble(vec![])), WorkshopStatus::WaitingForPermission);
        assert_eq!(workshop_status(&bubble(vec![tool("讀檔")])), WorkshopStatus::WaitingForPermission);
    }

    #[test]
    fn stale_permission_bubble_does_not_count() {
        let done = ToolView { is_done: true, ..tool("執行指令") };
        let stale = StatusInputs { has_permission_bubble: true, ..inputs(vec![done]) };
        assert_eq!(workshop_status(&stale), WorkshopStatus::Idle);
        assert_eq!(workshop_status(&StatusInputs { is_active: true, ..stale }), WorkshopStatus::Working);
    }

    #[test]
    fn falls_back_to_activity() {
        assert_eq!(workshop_status(&StatusInputs { is_active: true, ..inputs(vec![tool("讀檔")]) }), WorkshopStatus::Working);
        assert_eq!(workshop_status(&inputs(vec![])), WorkshopStatus::Idle);
    }
}
