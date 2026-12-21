//! 圖片面板的工具（show_images）：轉給小程式做（src/desktop_ops.rs 的 show_images），
//! 在工坊畫面中間叫出一個圖片面板，使用者用 ← → 切換。只是把使用者電腦上的圖顯示給使用者，不用確認。

use serde_json::{json, Value};

use crate::browser;

const TOOL: &str = "show_images";

pub fn definitions() -> Vec<Value> {
    vec![json!({
        "name": TOOL,
        "title": "在工坊顯示圖片給使用者看",
        "description": "在工坊畫面中間叫出圖片面板，讓使用者直接看圖並用上一張／下一張切換（也能縮放）。\
要給使用者看截圖、產出的圖、前後對照時用，比只回報檔案路徑方便；同一批相關的圖一次傳進來，不要一張一張叫。\
這是給使用者看的，不會把圖傳回給你（你要看圖仍用 Read）。面板不會搶走使用者的鍵盤焦點；\
使用者正開著面板時，新的一批圖會先以提示讓使用者決定要不要換。",
        "inputSchema": {
            "type": "object",
            "properties": {
                "paths": { "type": "array", "minItems": 1, "maxItems": 20, "items": { "type": "string" }, "description": "圖片檔的完整路徑（png、jpg、gif、webp、bmp）" },
                "labels": { "type": "array", "items": { "type": "string", "maxLength": 40 }, "description": "每張圖的短標題，順序對應 paths，例如「操作前」「操作後」（可少給）" },
                "index": { "type": "integer", "minimum": 0, "description": "先顯示第幾張（從 0 開始），預設第一張" }
            },
            "required": ["paths"],
            "additionalProperties": false
        },
        "annotations": { "readOnlyHint": true, "openWorldHint": false }
    })]
}

/// 是 show_images 就交給小程式並回傳結果；不是回 None
pub fn call(name: &str, arguments: &Value) -> Option<Result<String, String>> {
    (name == TOOL).then(|| browser::request(TOOL, arguments.clone()))
}
