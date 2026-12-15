//! 手機相機的工具（phone_camera_snapshot）：轉給小程式做（src/lan.rs 的 camera_snapshot）。
//! 小程式從主視窗右下角正在顯示的手機即時取景擷取一張；沒有取景（手機沒開、使用者在小窗按了停止）就回說明，工具不會偷看。

use serde_json::{json, Value};

use crate::browser;

const TOOL: &str = "phone_camera_snapshot";

pub fn definitions() -> Vec<Value> {
    vec![json!({
        "name": TOOL,
        "title": "看手機相機的畫面",
        "description": "從使用者手機的即時取景擷取一張完整解析度的畫面。手機的畫面會即時顯示在小黑工作室的右下角（使用者看得到你能看到什麼，也能隨時按停止）；\
使用者要先在手機連線頁按「開啟取景」並讓手機畫面亮著，沒有取景時會回說明，不會偷拍。\
回傳存好的圖片路徑，再用 Read 工具打開它就能看到。要看使用者桌上的東西、手寫內容、螢幕或現場環境時用；\
每次只擷取一張，需要再看就再呼叫，不要連續狂拍。看完要告訴使用者你看到了什麼。",
        "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
        "annotations": { "readOnlyHint": true, "openWorldHint": false }
    })]
}

/// 是 phone_camera_snapshot 就交給小程式並回傳結果；不是回 None
pub fn call(name: &str, arguments: &Value) -> Option<Result<String, String>> {
    (name == TOOL).then(|| browser::request(TOOL, arguments.clone()))
}
