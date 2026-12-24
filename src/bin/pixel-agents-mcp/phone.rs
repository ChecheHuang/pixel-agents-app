//! 手機相機的工具：轉給小程式做（src/lan.rs 的 camera_snapshot、camera_clip）。
//! - phone_camera_snapshot：從主視窗右下角正在顯示的手機即時取景擷取一張
//! - phone_camera_clip：取景中的一段（剛剛過去或從現在起幾秒）排成連拍拼圖
//!
//! 沒有取景（手機沒開、使用者在小窗按了停止）就回說明，工具不會偷看。

use serde_json::{json, Value};

use crate::browser;

const SNAPSHOT: &str = "phone_camera_snapshot";
const CLIP: &str = "phone_camera_clip";

pub fn definitions() -> Vec<Value> {
    vec![
        json!({
            "name": SNAPSHOT,
            "title": "看手機相機的畫面",
            "description": "從使用者手機的即時取景擷取一張完整解析度的畫面。手機的畫面會即時顯示在工坊的右下角（使用者看得到你能看到什麼，也能隨時按停止）；\
使用者要先在手機連線頁按「開啟取景」並讓手機畫面亮著，沒有取景時會回說明，不會偷拍。\
回傳存好的圖片路徑，再用 Read 工具打開它就能看到。要看使用者桌上的東西、手寫內容、螢幕或現場環境時用；\
每次只擷取一張，需要再看就再呼叫，不要連續狂拍（要看會動的東西用 phone_camera_clip）。看完要告訴使用者你看到了什麼。",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "readOnlyHint": true, "openWorldHint": false }
        }),
        json!({
            "name": CLIP,
            "title": "看手機相機的一段畫面（連拍拼圖）",
            "description": "把使用者手機即時取景的一小段時間排成一張連拍拼圖（PNG），每格標秒數與時刻，用 Read 打開就能看出先後變化。\
跟 phone_camera_snapshot 的差別：snapshot 只有呼叫當下的一張（解析度高，適合看靜止的東西、讀小字）；\
只要問題跟時間有關就用這個——按下去有沒有反應、什麼時候變的、動畫或載入過程、燈號閃爍、一閃而過的訊息、使用者說「剛剛」「你看」的那一下。\
取景中工坊一直留著最近 30 秒，所以事情已經發生了也來得及：\
使用者說「剛剛閃了一下」用 when=\"past\"；要請使用者現在做動作給你看，先請他準備好，再用 when=\"next\"（會等這幾秒過完才回傳）。\
先看整段找出是哪幾格，再用 start_at（填那一格右上角的時刻）配短的 seconds（例如 1）細看，原始畫面最密每秒 10 格。\
使用者要先在手機連線頁按「開啟取景」，沒有取景時會回說明；使用者看得到你拿走了哪一段。看完要告訴使用者你看到了什麼。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "when": { "type": "string", "enum": ["past", "next"], "default": "past", "description": "past＝剛剛過去的幾秒；next＝從現在起的幾秒" },
                    "seconds": { "type": "number", "minimum": 0.2, "maximum": 30, "description": "這段有幾秒" },
                    "frames": { "type": "integer", "minimum": 2, "maximum": 24, "default": 12, "description": "大約幾格，平均分布在這段時間。越少每格越大；要讀字就少一點" },
                    "start_at": { "type": "string", "description": "細看用：從這個時刻開始的 seconds 秒，填上一張拼圖某一格右上角的時刻，例如 14:03:22.4。有填就不用 when" }
                },
                "required": ["seconds"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": false }
        }),
    ]
}

/// 是手機相機的工具就交給小程式並回傳結果；不是回 None
pub fn call(name: &str, arguments: &Value) -> Option<Result<String, String>> {
    [SNAPSHOT, CLIP].contains(&name).then(|| browser::request(name, arguments.clone()))
}
