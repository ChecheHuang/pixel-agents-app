//! 使用者自己的 Chrome 的工具（chrome_*）：跟 browser_*（工坊內建瀏覽器）分開。連線與操作都在工坊那邊（src/chrome.rs），
//! 這裡只定義工具、經控制埠轉過去。只會操作這個工具自己開的分頁，不碰使用者原本開著的分頁。

use serde_json::{json, Value};

use crate::browser;

const TAB: &str = "哪一個分頁（chrome_list 的數字）。不填就用目前的";

pub fn definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "chrome_list",
            "title": "看我的 Chrome 的連線與分頁",
            "description": "看工坊有沒有連上使用者自己的 Chrome（登入狀態、擴充功能都在），以及我開過的分頁。連不上時回傳怎麼打開（要在 Chrome 開遠端除錯）。使用者明說要用他自己的 Chrome（查他登入後才看得到的東西：訂單、Gmail、Drive…）才用 chrome_*；一般查網頁用 browser_*（工坊內建瀏覽器）。第一次連線 Chrome 會跳出「允許」提示，要請使用者按允許。",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "readOnlyHint": true, "openWorldHint": false }
        }),
        json!({
            "name": "chrome_open",
            "title": "用我的 Chrome 開網址",
            "description": "在使用者的 Chrome 開網址（也可以給搜尋字，會用 Google 搜尋），等頁面載入完。會在使用者原本的 Chrome 視窗開一個背景分頁，不會切走使用者正在看的畫面；之後的 chrome_read、chrome_click 都在這個分頁操作。不填 tab 就用目前的分頁，沒有就開新的。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "網址或搜尋字" },
                    "tab": { "type": "integer", "description": TAB },
                    "new": { "type": "boolean", "description": "true＝另開一個分頁（預設 false，沿用目前的分頁）" }
                },
                "required": ["url"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "openWorldHint": true }
        }),
        json!({
            "name": "chrome_read",
            "title": "讀我的 Chrome 的頁面",
            "description": "讀 Chrome 分頁目前的頁面：標題、網址、頁面文字，以及可操作元素的清單（每個有編號，給 chrome_click／chrome_type 用）。元素編號在同一頁內不會變。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "mode": { "type": "string", "enum": ["full", "elements", "content"], "description": "full＝文字＋元素（預設）；elements＝只要元素；content＝只要主要內容（去掉導覽列、頁首頁尾）" },
                    "selector": { "type": "string", "description": "CSS 選擇器，只讀這個區塊" },
                    "max_chars": { "type": "integer", "description": "頁面文字的字數上限" },
                    "tab": { "type": "integer", "description": TAB }
                },
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": true }
        }),
        json!({
            "name": "chrome_click",
            "title": "點我的 Chrome 的元素",
            "description": "點頁面上的元素（送真實的滑鼠事件）。優先用 chrome_read 列出的編號（ref）；清單裡沒有的元素改用 selector（CSS 選擇器）或 text（元素上看得到的文字）。點完回傳頁面的變化（新網址、新增與消失的元素）。送出訂單、付款、刪除這類不能復原的動作，先跟使用者確認再點。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ref": { "type": "integer", "description": "chrome_read 給的編號" },
                    "selector": { "type": "string", "description": "CSS 選擇器（沒有 ref 時用）" },
                    "text": { "type": "string", "description": "元素上看得到的文字（沒有 ref、selector 時用）" },
                    "tab": { "type": "integer", "description": TAB }
                },
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "openWorldHint": true }
        }),
        json!({
            "name": "chrome_type",
            "title": "在我的 Chrome 輸入文字",
            "description": "在 chrome_read 列出的輸入框（用編號）填入文字，會取代原本的內容；對下拉選單填選項的文字或 value 就會選到。不會替使用者輸入密碼或驗證碼：遇到登入頁請使用者自己處理。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ref": { "type": "integer", "description": "chrome_read 給的編號" },
                    "text": { "type": "string" },
                    "submit": { "type": "boolean", "description": "輸入後按 Enter 送出，預設 false" },
                    "tab": { "type": "integer", "description": TAB }
                },
                "required": ["ref", "text"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "openWorldHint": true }
        }),
        json!({
            "name": "chrome_screenshot",
            "title": "截我的 Chrome 的畫面",
            "description": "截 Chrome 分頁的畫面，存成 PNG 檔並回傳完整路徑，再用 Read 讀那個檔案就能看到。預設截可視範圍；selector 只截那個元素；full_page 截整頁。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "selector": { "type": "string", "description": "CSS 選擇器，只截這個元素" },
                    "full_page": { "type": "boolean", "description": "true＝整頁（不能跟 selector 一起用）" },
                    "tab": { "type": "integer", "description": TAB }
                },
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": true }
        }),
        json!({
            "name": "chrome_close_tab",
            "title": "關掉我開的 Chrome 分頁",
            "description": "關掉我用 chrome_open 開的分頁（只能關自己開的，不會動使用者原本的分頁）。做完事情後把自己開的分頁關掉，不要留一堆在使用者的 Chrome 裡。",
            "inputSchema": {
                "type": "object",
                "properties": { "tab": { "type": "integer", "description": TAB } },
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": false, "openWorldHint": false }
        }),
    ]
}

pub fn call(name: &str, arguments: &Value) -> Option<Result<String, String>> {
    matches!(name, "chrome_list" | "chrome_open" | "chrome_read" | "chrome_click" | "chrome_type" | "chrome_screenshot" | "chrome_close_tab").then(|| browser::request(name, arguments.clone()))
}
