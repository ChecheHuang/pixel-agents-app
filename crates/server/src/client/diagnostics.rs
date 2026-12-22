//! 「診斷」面板的資料：`agentDiagnostics.ts`。agent 清單 → `AgentDiagnosticsEntry` 陣列（照 TS 的欄位與順序）。
//! 會 stat 每個 agent 的資料夾與對話紀錄（小量同步 I/O）：在 World 執行緒上呼叫（`runtime.call`）。

use crate::core::messages::AgentDiagnosticsEntry;
use crate::core::store::Agents;

pub fn build_agent_diagnostics(agents: &Agents) -> Vec<AgentDiagnosticsEntry> {
    let _ = agents;
    todo!("client 區塊")
}
