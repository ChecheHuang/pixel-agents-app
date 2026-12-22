//! 「診斷」面板的資料：`agentDiagnostics.ts`。agent 清單 → `AgentDiagnosticsEntry` 陣列（照 TS 的欄位與順序）。
//! 會 stat 每個 agent 的資料夾與對話紀錄（小量同步 I/O）：在 World 執行緒上呼叫（`runtime.call`）。
//!
//! 注意（照 TS）：`jsonlExists` 與 `fileSize` 來自同一次 stat（Debug View 的「有資料但 0 行」判斷靠這個），
//! `projectDirExists` 是另外一次存在檢查；`lastDataAt` 是 0 代表「從來沒有」，照樣送。

use std::path::Path;

use crate::core::agent::AgentState;
use crate::core::messages::AgentDiagnosticsEntry;
use crate::core::store::Agents;

pub fn build_agent_diagnostics(agents: &Agents) -> Vec<AgentDiagnosticsEntry> {
    agents.values().map(|agent| diagnostic_entry(agent, FileFacts::probe(agent))).collect()
}

/// 檔案系統上看到的事實（stat 的結果）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FileFacts {
    /// 對話紀錄的大小；None＝stat 失敗（不存在）。
    jsonl_size: Option<u64>,
    project_dir_exists: bool,
}

impl FileFacts {
    fn probe(agent: &AgentState) -> Self {
        // stat 失敗就是「不存在」，跟 TS 的空 catch 一樣；沒有別的錯誤要回報。
        let jsonl_size = std::fs::metadata(&agent.jsonl_file).ok().map(|meta| meta.len());
        Self { jsonl_size, project_dir_exists: Path::new(&agent.project_dir).exists() }
    }
}

fn diagnostic_entry(agent: &AgentState, facts: FileFacts) -> AgentDiagnosticsEntry {
    AgentDiagnosticsEntry {
        id: agent.id,
        project_dir: agent.project_dir.clone(),
        project_dir_exists: facts.project_dir_exists,
        jsonl_file: agent.jsonl_file.clone(),
        jsonl_exists: facts.jsonl_size.is_some(),
        file_size: facts.jsonl_size.unwrap_or(0),
        file_offset: agent.file_offset,
        last_data_at: agent.last_data_at,
        lines_processed: agent.lines_processed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::agent::test_support::agent;
    use crate::core::store::AgentStateStore;
    use serde_json::json;

    #[test]
    fn emits_the_exact_nine_field_shape_for_an_agent_with_an_existing_jsonl_file() {
        let dir = tempfile::tempdir().expect("暫存資料夾");
        let jsonl = dir.path().join("session.jsonl");
        std::fs::write(&jsonl, "x".repeat(123)).expect("寫得進去");
        let mut store = AgentStateStore::new();
        store.insert(AgentState {
            project_dir: dir.path().to_string_lossy().into_owned(),
            jsonl_file: jsonl.to_string_lossy().into_owned(),
            file_offset: 100,
            last_data_at: 1_700_000_000_000,
            lines_processed: 7,
            ..agent(3)
        });
        let entries = build_agent_diagnostics(store.agents());
        let value = serde_json::to_value(&entries).expect("可序列化");
        assert_eq!(
            value,
            json!([{
                "id": 3,
                "projectDir": dir.path().to_string_lossy(),
                "projectDirExists": true,
                "jsonlFile": jsonl.to_string_lossy(),
                "jsonlExists": true,
                "fileSize": 123,
                "fileOffset": 100,
                "lastDataAt": 1_700_000_000_000u64,
                "linesProcessed": 7
            }])
        );
    }

    #[test]
    fn reports_a_missing_file_as_absent_with_size_zero_and_keeps_last_data_at_zero() {
        let dir = tempfile::tempdir().expect("暫存資料夾");
        let missing_dir = dir.path().join("gone");
        let mut store = AgentStateStore::new();
        store.insert(AgentState {
            project_dir: missing_dir.to_string_lossy().into_owned(),
            jsonl_file: missing_dir.join("x.jsonl").to_string_lossy().into_owned(),
            ..agent(1)
        });
        let entry = &build_agent_diagnostics(store.agents())[0];
        assert!(!entry.jsonl_exists && !entry.project_dir_exists);
        assert_eq!(entry.file_size, 0);
        assert_eq!(entry.last_data_at, 0);
    }

    #[test]
    fn returns_one_entry_per_agent_in_store_order() {
        let mut store = AgentStateStore::new();
        [4, 1, 9].into_iter().for_each(|id| store.insert(agent(id)));
        let ids: Vec<_> = build_agent_diagnostics(store.agents()).iter().map(|e| e.id).collect();
        assert_eq!(ids, vec![4, 1, 9]);
    }

    #[test]
    fn entry_is_a_pure_function_of_the_agent_and_the_facts() {
        let facts = FileFacts { jsonl_size: Some(0), project_dir_exists: false };
        let entry = diagnostic_entry(&agent(2), facts);
        // 檔案存在但是空的：存在、大小 0（Debug View 用來分辨「還沒寫」與「找不到」）。
        assert!(entry.jsonl_exists);
        assert_eq!(entry.file_size, 0);
    }
}
