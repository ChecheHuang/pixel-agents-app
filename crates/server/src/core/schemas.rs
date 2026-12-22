//! 寫在磁碟上的資料形狀：`core/src/schemas.ts`。
//!
//! 只搬 server 執行時真的讀寫的：`PersistedAgent`（`~/.pixel-agents/standalone-state.json` 的 agents）與 hook 事件。
//! 版面（OfficeLayout 等）server 不解讀，原樣以 `serde_json::Value` 轉送，所以沒有定義型別。

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::messages::AgentId;

/// 重新載入或重開 server 後還要留著的 agent 資料。
///
/// 舊版欄位（`folderName`、`backgroundAgentToolIds`、`clothesHue`、`hueShift`）只讀不寫：
/// 讀進來時由 transcript 區塊的 `restored_agent_init` 換算，`to_persisted_agent` 永遠不會產生它們。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedAgent {
    pub id: AgentId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    /// VS Code 的終端機名稱；標準模式一律寫空字串（Node 寫的是 `terminalRef?.name ?? ''`）。
    #[serde(default)]
    pub terminal_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_external: Option<bool>,
    pub jsonl_file: String,
    pub project_dir: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub directory_name: Option<String>,
    /// v1.4.x 以前 `directoryName` 的舊名。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_team_lead: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lead_agent_id: Option<AgentId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team_uses_tmux: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_spawns: Option<Vec<PersistedSpawn>>,
    /// v1.5.x 以前的背景 agent（只有 tool id）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background_agent_tool_ids: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<u32>,
    /// 舊版的 repeat（角度）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clothes_hue: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hue_shift: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedSpawn {
    pub tool_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
}

/// 座位與外觀（`saveAgentSeats` 送來、存在 state 檔的 seats）。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PersistedSeat {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub repeat: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub seat_id: Option<String>,
}

/// hook 小程式 POST 來的原始事件。各 CLI 欄位不同，只保證有 `hook_event_name` 與 `session_id`
/// （httpServer.ts 只轉送兩者都有的事件）。
pub type HookEvent = Map<String, Value>;

/// 事件名稱與 session id；缺一個就不是 server 要處理的事件（httpServer.ts：`if (event.session_id && event.hook_event_name)`）。
pub fn hook_event_identity(event: &HookEvent) -> Option<(&str, &str)> {
    let name = event.get("hook_event_name")?.as_str().filter(|s| !s.is_empty())?;
    let session = event.get("session_id")?.as_str().filter(|s| !s.is_empty())?;
    Some((name, session))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn persisted_agent_round_trips_and_omits_absent_fields() {
        let raw = json!({
            "id": 4, "sessionId": "s", "terminalName": "", "jsonlFile": "/p/s.jsonl", "projectDir": "/p",
            "backgroundSpawns": [{ "toolId": "t1" }, { "toolId": "t2", "taskId": "a" }]
        });
        let parsed: PersistedAgent = serde_json::from_value(raw.clone()).expect("可解析");
        assert_eq!(serde_json::to_value(&parsed).expect("可序列化"), raw);
    }

    #[test]
    fn legacy_fields_are_read() {
        let parsed: PersistedAgent = serde_json::from_value(json!({
            "id": 1, "jsonlFile": "/a.jsonl", "projectDir": "/", "folderName": "old", "hueShift": 30,
            "backgroundAgentToolIds": ["x"]
        }))
        .expect("可解析");
        assert_eq!(parsed.folder_name.as_deref(), Some("old"));
        assert_eq!(parsed.hue_shift, Some(30.0));
        assert_eq!(parsed.background_agent_tool_ids, Some(vec!["x".to_string()]));
    }

    #[test]
    fn hook_events_need_both_name_and_session() {
        let ok: HookEvent = serde_json::from_value(json!({ "hook_event_name": "Stop", "session_id": "s" })).expect("物件");
        assert_eq!(hook_event_identity(&ok), Some(("Stop", "s")));
        let empty: HookEvent = serde_json::from_value(json!({ "hook_event_name": "Stop", "session_id": "" })).expect("物件");
        assert_eq!(hook_event_identity(&empty), None);
        let missing: HookEvent = serde_json::from_value(json!({ "session_id": "s" })).expect("物件");
        assert_eq!(hook_event_identity(&missing), None);
    }
}
