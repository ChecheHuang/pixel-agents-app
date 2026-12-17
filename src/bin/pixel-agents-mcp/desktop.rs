//! 桌面視窗清單與截圖的工具：只讀不動手。視窗標題與畫面內容可能很私密，所以每次都先請使用者確認，同意了才轉給小程式做（src/desktop_capture.rs）。

use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{json, Value};

use crate::{browser, mcp_bridge, tools};

const WINDOWS_TOOL: &str = "desktop_windows";
const SCREENSHOT_TOOL: &str = "desktop_screenshot";
const INPUT_TOOL: &str = "desktop_input";
const WATCH_TOOL: &str = "desktop_watch";
const DEFAULT_CONFIRM_SECS: u64 = 40;
// 確認視窗要讓使用者讀完整批步驟
const INPUT_CONFIRM_SECS: u64 = 120;

pub fn definitions() -> Vec<Value> {
    vec![
        json!({
            "name": WINDOWS_TOOL,
            "title": "列出使用者電腦上的視窗",
            "description": "列出使用者 Windows 桌面上可見的視窗：編號、標題、大小與位置、是否最小化（由上層到下層）。\
每次都會先請使用者在工坊確認。要看畫面用 desktop_screenshot；這個工具只給清單，不動任何視窗。",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "readOnlyHint": true, "openWorldHint": false }
        }),
        json!({
            "name": SCREENSHOT_TOOL,
            "title": "截取使用者電腦的畫面",
            "description": "截取使用者 Windows 電腦的畫面，存成 PNG 並回傳路徑，再用 Read 工具打開就能看到。\
用 window（desktop_windows 的編號，最可靠）或 title（標題的一段文字，不分大小寫，只能剛好符合一個視窗）指定一個視窗，連被別的視窗擋住的部分也抓得到；兩個都不給就抓整個桌面（所有螢幕）。\
最小化的視窗抓不到；UAC 的安全桌面（變暗的確認視窗）系統不讓擷取，要請使用者自己處理。\
每次都會先請使用者在工坊確認；這個工具只看不動手，不能點擊或輸入。畫面太大會縮小，回傳會說明比例。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "window": { "type": "integer", "description": "視窗編號（desktop_windows 給的）" },
                    "title": { "type": "string", "description": "視窗標題的一段文字；要剛好符合一個視窗，符合好幾個會回清單請你改用 window 編號" }
                },
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": false }
        }),
        json!({
            "name": INPUT_TOOL,
            "title": "操作使用者的電腦（點擊、打字、按鍵）",
            "description": "替使用者操作 Windows 桌面：一次交一批 steps，工坊會把整批步驟列給使用者確認，同意才照順序執行（每批都要確認；有任何一步失敗就停，前面的已經做了）。\
步驟：{action:'focus', window 或 title}＝把視窗帶到前景（最小化的會還原）；{action:'click', x, y, button?:'left|right|middle', double?:true}＝點擊，x、y 是最近一次 desktop_screenshot 圖上看到的像素座標，工具自動換算縮放與視窗位置；\
{action:'type', text}＝打字（中文也可以）；{action:'key', key}＝按鍵或組合鍵，像 Enter、Tab、Control+C、Alt+F4、F2；{action:'wait', ms}＝等一下（最多 10000）。\
流程：desktop_screenshot 看畫面 → desktop_input 操作 → 再 desktop_screenshot 確認結果，不要憑感覺連點。\
限制：UAC 的安全桌面碰不到，要請使用者自己按；對方是系統管理員權限的程式時，工坊也得以系統管理員執行才送得進去。\
危險操作（刷機的「執行」、格式化、刪除、付款）不要放進同一批，單獨一批並在步驟前說清楚後果。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "steps": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": 30,
                        "items": {
                            "type": "object",
                            "properties": {
                                "action": { "type": "string", "enum": ["focus", "click", "type", "key", "wait"] },
                                "window": { "type": "integer" },
                                "title": { "type": "string" },
                                "x": { "type": "number" },
                                "y": { "type": "number" },
                                "button": { "type": "string", "enum": ["left", "right", "middle"] },
                                "double": { "type": "boolean" },
                                "text": { "type": "string", "maxLength": 2000 },
                                "key": { "type": "string" },
                                "ms": { "type": "integer", "minimum": 0, "maximum": 10000 }
                            },
                            "required": ["action"],
                            "additionalProperties": false
                        }
                    }
                },
                "required": ["steps"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false }
        }),
        json!({
            "name": WATCH_TOOL,
            "title": "等螢幕出現某段文字或畫面變化",
            "description": "監看一個視窗（window／title 指定，都不給是整個桌面），每隔幾秒看一次，等到條件成立就回傳那一刻的截圖路徑；逾時也會回傳最後一張。\
用來取代「請使用者說『好了』」：例如等刷機工具出現「下载完成」、等安裝完成、等程式重開。\
until_text＝畫面上出現這段文字（Windows 內建 OCR，不分大小寫、忽略空白，電腦要裝對應語言的 OCR）；until_change＝畫面跟剛開始比有變化（change_percent 是變化面積的百分比，預設 1）。兩個可以一起給，任一成立就結束。\
timeout_secs 預設 120、最多 600；interval_ms 預設 2000、最少 1000。監看期間這次呼叫會一直等著，使用者只需要在開始前確認一次。視窗暫時最小化不會中斷。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "window": { "type": "integer", "description": "視窗編號（desktop_windows 給的）" },
                    "title": { "type": "string", "description": "視窗標題的一段文字" },
                    "until_text": { "type": "string", "description": "等畫面上出現這段文字（OCR）" },
                    "until_change": { "type": "boolean", "description": "等畫面跟剛開始比有變化" },
                    "change_percent": { "type": "number", "minimum": 0.1, "maximum": 100 },
                    "timeout_secs": { "type": "integer", "minimum": 1, "maximum": 600 },
                    "interval_ms": { "type": "integer", "minimum": 1000, "maximum": 10000 }
                },
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": false }
        }),
    ]
}

/// 要請使用者確認的內容：誰要做什麼、範圍多大、最久等多久
fn confirm_text(name: &str, arguments: &Value) -> Result<(String, String, u64), String> {
    let who = tools::caller_label();
    let target_of = |arguments: &Value| match (arguments.get("window").and_then(Value::as_i64), arguments.get("title").and_then(Value::as_str).filter(|title| !title.trim().is_empty())) {
        (Some(handle), _) => format!("視窗編號 {handle}"),
        (None, Some(title)) => format!("標題含「{title}」的視窗"),
        (None, None) => "整個桌面（所有螢幕）".to_string(),
    };
    match name {
        WINDOWS_TOOL => Ok((format!("{who} 想看你電腦上開了哪些視窗"), "只列出視窗的標題、大小與位置，不會看畫面內容。".to_string(), DEFAULT_CONFIRM_SECS)),
        SCREENSHOT_TOOL => Ok((format!("{who} 想截取你電腦的畫面"), format!("範圍：{}\n只截一張圖給這個 agent 看，不會點擊或輸入。", target_of(arguments)), DEFAULT_CONFIRM_SECS)),
        WATCH_TOOL => {
            let text = arguments.get("until_text").and_then(Value::as_str).map(|text| format!("等出現文字「{text}」"));
            let change = arguments.get("until_change").and_then(Value::as_bool).filter(|is_on| *is_on).map(|_| "等畫面變化".to_string());
            let wanted = text.into_iter().chain(change).collect::<Vec<_>>().join("、");
            let secs = arguments.get("timeout_secs").and_then(Value::as_u64).unwrap_or(120).clamp(1, 600);
            Ok((format!("{who} 想監看你電腦的畫面"), format!("範圍：{}\n條件：{wanted}\n最久 {secs} 秒，期間每隔幾秒看一次，只在符合條件或逾時時給 agent 一張截圖。", target_of(arguments)), DEFAULT_CONFIRM_SECS))
        }
        _ => {
            // desktop_input：請小程式把每一步翻成白話（點擊位置現在是哪個視窗），使用者才看得懂會點到哪
            let mut preview_args = arguments.clone();
            preview_args["dry_run"] = json!(true);
            let steps = browser::request(INPUT_TOOL, preview_args)?;
            Ok((format!("{who} 想操作你的電腦（會動到滑鼠鍵盤）"), format!("將依序執行：\n{steps}"), INPUT_CONFIRM_SECS))
        }
    }
}

// 使用者按了「這個 session 內不再問」：只管只讀的三個工具；desktop_input 會動到電腦，永遠每批都問。
// 記在這個 MCP 程序裡（每個 agent 的 session 各有一個），agent 結束就失效
static IS_READ_ONLY_GRANTED: AtomicBool = AtomicBool::new(false);
const READ_ONLY_GRANT_LABEL: &str = "允許，這個 session 內截圖、列視窗、監看不再問（點擊與打字仍會問）";

/// 只讀工具不用問：設定裡永久不問，或這個 session 已經按過「記住」
fn is_read_only_allowed() -> bool {
    IS_READ_ONLY_GRANTED.load(Ordering::Relaxed) || mcp_bridge::read_desktop_confirm().skip_read_only
}

/// 請使用者確認；只讀工具有「記住」按鈕，記住之後直接放行
fn ask(name: &str, title: &str, detail: &str, timeout_secs: u64) -> Result<(), String> {
    if name == INPUT_TOOL {
        return tools::ask_user_permission_within(title, detail, timeout_secs);
    }
    if is_read_only_allowed() {
        return Ok(());
    }
    if tools::ask_user_permission_with_grant(title, detail, Some(READ_ONLY_GRANT_LABEL), timeout_secs)? == tools::Allowed::ForSession {
        IS_READ_ONLY_GRANTED.store(true, Ordering::Relaxed);
    }
    Ok(())
}

/// 是桌面工具就先請使用者確認、再執行並回傳結果；不是回 None
pub fn call(name: &str, arguments: &Value) -> Option<Result<String, String>> {
    matches!(name, WINDOWS_TOOL | SCREENSHOT_TOOL | INPUT_TOOL | WATCH_TOOL).then(|| {
        // 已經記住的只讀工具不必先算確認文字（desktop_input 的預覽要問小程式，其他是純字串）
        if name == INPUT_TOOL || !is_read_only_allowed() {
            let (title, detail, timeout_secs) = confirm_text(name, arguments)?;
            ask(name, &title, &detail, timeout_secs)?;
        }
        browser::request(name, arguments.clone())
    })
}
