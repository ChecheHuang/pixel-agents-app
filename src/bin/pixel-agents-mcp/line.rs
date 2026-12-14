//! LINE 遙控的引導設定工具（line_setup_*）：轉給小程式做（src/line/mod.rs 的 handle_control）。
//! 只有小黑工作室「讓 Claude 帶我設定」開的引導對話用得了；小程式用呼叫者的工作資料夾判斷，其他 session 會被拒絕。

use serde_json::{json, Value};

use crate::browser;

const ONLY_GUIDE: &str = "只在小黑工作室的 LINE 設定引導對話裡用。";

fn tool(name: &str, title: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "name": name,
        "title": title,
        "description": format!("{description}{ONLY_GUIDE}"),
        "inputSchema": { "type": "object", "properties": properties, "required": required, "additionalProperties": false },
        "annotations": { "readOnlyHint": name == "line_setup_status", "openWorldHint": true }
    })
}

pub fn definitions() -> Vec<Value> {
    vec![
        tool("line_setup_status", "LINE 遙控設定狀態", "目前設定到哪裡：金鑰存了沒、Dev Tunnels、專案資料夾、是否啟用、Webhook 有沒有打開、是否已綁定。", json!({}), &[]),
        tool(
            "line_setup_capture_secret",
            "存 LINE Channel secret",
            "在 LINE Developers 的 Basic settings 頁面呼叫：小程式自己從頁面找出 Channel secret 存起來，不會回傳內容。不要先用 browser_read 讀這一頁。",
            json!({}),
            &[],
        ),
        tool(
            "line_setup_capture_token",
            "存 LINE Channel access token",
            "在 LINE Developers 的 Messaging API 分頁、Channel access token 已經 Issue 之後呼叫：小程式自己從頁面找出 token、確認有效後存起來，只回 bot 名字。",
            json!({}),
            &[],
        ),
        tool("line_setup_devtunnel_login", "登入 Dev Tunnels", "已登入就說可以跳過；沒登入回傳要打開的網址和要輸入的代碼。", json!({}), &[]),
        tool("line_setup_devtunnel_wait", "等 Dev Tunnels 登入完成", "最多等 40 秒；還沒好會說要再呼叫一次。", json!({}), &[]),
        tool(
            "line_setup_set_project",
            "設定 LINE 專用 Claude 的資料夾",
            "LINE 傳來的訊息會交給在這個資料夾工作的 Claude（先用 list_projects 讓使用者選）。",
            json!({ "path": { "type": "string", "description": "資料夾的完整路徑" } }),
            &["path"],
        ),
        tool("line_setup_enable", "啟用 LINE 遙控", "接上 Dev Tunnels 固定通道、把 webhook 網址設到 LINE；回傳狀態（Webhook 沒打開會提醒）。", json!({}), &[]),
        tool("line_setup_bind_code", "產生 LINE 綁定碼", "回傳 6 位數綁定碼與加 bot 好友的網址；使用者把綁定碼傳給 bot 就完成綁定。", json!({}), &[]),
    ]
}

/// 是 line_setup_* 就交給小程式並回傳結果；不是回 None
pub fn call(name: &str, arguments: &Value) -> Option<Result<String, String>> {
    name.starts_with("line_setup_").then(|| browser::request(name, arguments.clone()))
}
