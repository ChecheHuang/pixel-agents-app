//! 桌面工具：視窗清單、截圖、點擊打字、監看。除了截圖，每次先在工坊右上角跳 toast 說明要做什麼，倒數（使用者在 toast 上設定，預設 5 秒）內使用者沒按「拒絕」才轉給小程式做（src/desktop_capture.rs 等）。截圖直接做，截完在右上角顯示縮圖。

use serde_json::{json, Value};

use crate::{browser, tools};

const WINDOWS_TOOL: &str = "desktop_windows";
const SCREENSHOT_TOOL: &str = "desktop_screenshot";
const INPUT_TOOL: &str = "desktop_input";
const WATCH_TOOL: &str = "desktop_watch";
const READ_TOOL: &str = "desktop_read";
const HELP_TOOL: &str = "desktop_help";

/// 工具說明刻意寫短：每個 session 的每次請求都會帶著這些定義，長說明很貴。
/// 完整用法放在 desktop_help（要用到才呼叫一次）
const HELP_TEXT: &str = "\
【桌面工具用法】
省 token 順序：desktop_read（文字，幾百 token）→ desktop_screenshot 的 region／max_side（小圖）→ 整張截圖（一張幾千 token，最後才用）。
desktop_read：window 或 title 指定一個視窗，回元件名稱或 OCR 文字加座標；source 可選 auto（預設）、ui、ocr；ocr_language 如 zh-Hans-CN。座標是視窗內原尺寸像素，之後 desktop_input 的 x、y 直接用。UI 只列有名字的元件，文字框、文件本文的內容讀不到，要讀這些用 source: ocr。
desktop_screenshot：存成 PNG 回路徑，用 Read 看。預設長邊縮到 1280；region{x,y,width,height}（原尺寸像素）只截一塊並放大，zoom 指定倍數；max_side（320 到 2560）要大圖時才調高。
desktop_input：steps 一次交一批（最多 30 步），使用者在右上角倒數內可拒絕（秒數由使用者設定，預設 5 秒）；有步驟失敗就停，前面的已經做了。
  focus {window|title}＝把視窗帶到前景（最小化的會還原）
  click {x,y,button?:left|right|middle,double?,expect_name?}＝點擊；x、y 是最近一次截圖或 desktop_read 的座標，工具會換算縮放、裁切與視窗位置；expect_name＝預期該位置的元件名稱（UI Automation），不符或讀不到就不點，危險按鈕務必加
  click_text {text,ocr_language?,button?,double?}＝用 OCR 找畫面上的文字再點中心；找不到或有好幾處都不點（簡體字用 ocr_language: zh-Hans-CN）
  type {text}＝逐字打字（最多 2000 字；全形標點【】（）「」可能被輸入法吃掉，要打這些用 paste）
  paste {text}＝經剪貼簿貼上（最多 20000 字，貼完還原使用者的剪貼簿）
  key {key}＝按鍵或組合鍵，像 Enter、Tab、Control+C、Alt+F4
  wait {ms}＝等一下（最多 10000）
  scroll {dy,x?,y?}＝滾輪，dy 正數往下、負數往上（一格約三行）；x、y 是要捲的位置，不給就在游標現在的位置
  drag {x,y,to_x,to_y}＝按住左鍵從起點拖到終點
  window {op,window?|title?,left?,top?,width?,height?}＝op 是 maximize、minimize、restore、close、move（要 left、top）、resize（要 width、height）；沒指定視窗就用目前操作的；close 會另外請使用者按允許
  做完附什麼由 report 決定：text（預設）附視窗裡的元件或文字與座標；none 只回畫面變化；image 附結果截圖（真的要看畫面才用）。
  回報若寫「畫面幾乎沒有變化」，代表這批可能沒生效：先 desktop_read 或看圖再決定，不要直接重送（危險按鈕會被點兩次）。
  前後截圖路徑只供事後稽核，不必讀。
使用者正在用電腦時：desktop_input 會先等他放開滑鼠鍵盤約 3 秒才動手，最久等 30 秒；等不到就不執行並回錯誤，這時先問使用者方不方便，不要連續重送。
安全：使用者按 Esc 兩下或自己動了滑鼠就中止這批；同時只能有一批；點擊前會確認座標底下是目標視窗，不是就停下。
限制：UAC 安全桌面碰不到；對方是系統管理員權限的程式時工坊也要用系統管理員執行；不能啟動程式（用 Bash）。刷機的「執行」、格式化、刪除、付款這類危險操作單獨一批、先說清楚後果。
desktop_watch：until_text（OCR 等文字出現）或 until_change（等畫面變化），逾時回傳最後一張圖；ocr_language 指定語言，逾時會列出這台電腦裝了哪些 OCR 語言。";

pub fn definitions() -> Vec<Value> {
    vec![
        json!({
            "name": HELP_TOOL,
            "title": "桌面工具的完整用法",
            "description": "桌面工具（desktop_*）的完整用法：desktop_input 的動作清單、座標規則、安全機制、省 token 的順序。第一次用 desktop_input 前呼叫一次。",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "readOnlyHint": true, "openWorldHint": false }
        }),
        json!({
            "name": WINDOWS_TOOL,
            "title": "列出使用者電腦上的視窗",
            "description": "列出桌面上可見的視窗（編號、標題、位置、大小）。工坊會先在右上角提醒，使用者在倒數內可拒絕（秒數由使用者設定，預設 5 秒）。",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "readOnlyHint": true, "openWorldHint": false }
        }),
        json!({
            "name": READ_TOOL,
            "title": "用文字讀一個視窗",
            "description": "用文字讀一個視窗：元件名稱與位置，沒有的話用 OCR 讀字與位置。不傳圖，比截圖省很多 token；座標可直接給 desktop_input。要看畫面長相才用 desktop_screenshot。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "window": { "type": "integer", "description": "視窗編號" },
                    "title": { "type": "string", "description": "標題片段，要剛好符合一個" },
                    "source": { "type": "string", "enum": ["auto", "ui", "ocr"] },
                    "ocr_language": { "type": "string", "description": "如 zh-Hans-CN" }
                },
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": false }
        }),
        json!({
            "name": SCREENSHOT_TOOL,
            "title": "截取使用者電腦的畫面",
            "description": "截圖存成 PNG 回路徑（用 Read 看）。圖很貴（一張幾千 token），能用 desktop_read 就先用。預設長邊縮到 1280；小字用 region 放大一塊，要大圖才調高 max_side。不給 window、title 就是整個桌面。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "window": { "type": "integer", "description": "視窗編號" },
                    "title": { "type": "string", "description": "標題片段，要剛好符合一個" },
                    "region": {
                        "type": "object",
                        "description": "只截一塊並放大（原尺寸像素）",
                        "properties": { "x": { "type": "number" }, "y": { "type": "number" }, "width": { "type": "number" }, "height": { "type": "number" } },
                        "required": ["x", "y", "width", "height"],
                        "additionalProperties": false
                    },
                    "zoom": { "type": "number", "minimum": 1, "maximum": 8, "description": "region 的放大倍數，不給自動" },
                    "max_side": { "type": "integer", "minimum": 320, "maximum": 2560, "description": "圖的長邊上限，預設 1280" }
                },
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": false }
        }),
        json!({
            "name": INPUT_TOOL,
            "title": "操作使用者的電腦（點擊、打字、按鍵等）",
            "description": "操作桌面：一次交一批 steps（focus、click、click_text、type、paste、key、wait、scroll、drag、window）。使用者在右上角倒數內可拒絕（秒數由使用者設定，預設 5 秒），按 Esc 兩下或動滑鼠會中止。動作清單與規則先呼叫 desktop_help。危險按鈕單獨一批並加 expect_name；做完預設附視窗文字與座標（report 可改 none、image）。",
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
                                "action": { "type": "string", "enum": ["focus", "click", "click_text", "type", "paste", "key", "wait", "scroll", "drag", "window"] },
                                "window": { "type": "integer" },
                                "title": { "type": "string" },
                                "x": { "type": "number" },
                                "y": { "type": "number" },
                                "button": { "type": "string", "enum": ["left", "right", "middle"] },
                                "double": { "type": "boolean" },
                                "text": { "type": "string", "maxLength": 20000 },
                                "key": { "type": "string" },
                                "ms": { "type": "integer", "minimum": 0, "maximum": 10000 },
                                "expect_name": { "type": "string" },
                                "ocr_language": { "type": "string" },
                                "dy": { "type": "integer", "minimum": -50, "maximum": 50 },
                                "to_x": { "type": "number" },
                                "to_y": { "type": "number" },
                                "op": { "type": "string", "enum": ["maximize", "minimize", "restore", "close", "move", "resize"] },
                                "left": { "type": "integer" },
                                "top": { "type": "integer" },
                                "width": { "type": "integer", "minimum": 1 },
                                "height": { "type": "integer", "minimum": 1 }
                            },
                            "required": ["action"],
                            "additionalProperties": false
                        }
                    },
                    "report": { "type": "string", "enum": ["text", "none", "image"], "description": "做完附什麼：text（預設）、none、image（貴）" }
                },
                "required": ["steps"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "idempotentHint": false, "openWorldHint": false }
        }),
        json!({
            "name": WATCH_TOOL,
            "title": "等螢幕出現某段文字或畫面變化",
            "description": "監看視窗（不給就是整個桌面），等 until_text（OCR 文字）出現或 until_change（畫面變化），成立或逾時才回傳，使用者只需在開始前確認一次。逾時會附 OCR 讀到的文字與可用語言。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "window": { "type": "integer" },
                    "title": { "type": "string" },
                    "until_text": { "type": "string" },
                    "ocr_language": { "type": "string", "description": "如 zh-Hans-CN（簡體）、zh-Hant-TW、en-US" },
                    "until_change": { "type": "boolean" },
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

/// toast 的內容：誰要做什麼、範圍多大
fn confirm_text(name: &str, arguments: &Value) -> Result<(String, String), String> {
    let who = tools::caller_label();
    let target_of = |arguments: &Value| match (arguments.get("window").and_then(Value::as_i64), arguments.get("title").and_then(Value::as_str).filter(|title| !title.trim().is_empty())) {
        (Some(handle), _) => format!("視窗編號 {handle}"),
        (None, Some(title)) => format!("標題含「{title}」的視窗"),
        (None, None) => "整個桌面（所有螢幕）".to_string(),
    };
    match name {
        WINDOWS_TOOL => Ok((format!("{who} 要看你電腦上開了哪些視窗"), "只列出視窗的標題、大小與位置，不會看畫面內容。".to_string())),
        READ_TOOL => Ok((format!("{who} 要讀你電腦上一個視窗的內容"), format!("範圍：{}\n用文字讀出元件名稱與畫面上的字（不傳圖），不會點擊或輸入。", target_of(arguments)))),
        WATCH_TOOL => {
            let text = arguments.get("until_text").and_then(Value::as_str).map(|text| format!("等出現文字「{text}」"));
            let change = arguments.get("until_change").and_then(Value::as_bool).filter(|is_on| *is_on).map(|_| "等畫面變化".to_string());
            let wanted = text.into_iter().chain(change).collect::<Vec<_>>().join("、");
            let secs = arguments.get("timeout_secs").and_then(Value::as_u64).unwrap_or(120).clamp(1, 600);
            Ok((format!("{who} 要監看你電腦的畫面"), format!("範圍：{}\n條件：{wanted}\n最久 {secs} 秒，期間每隔幾秒看一次，只在符合條件或逾時時給 agent 一張截圖。", target_of(arguments))))
        }
        _ => {
            // desktop_input：請小程式把每一步翻成白話（點擊位置現在是哪個視窗），使用者才看得懂會點到哪
            let mut preview_args = arguments.clone();
            preview_args["dry_run"] = json!(true);
            let steps = browser::request(INPUT_TOOL, preview_args)?;
            Ok((format!("{who} 要操作你的電腦（會動到滑鼠鍵盤）"), format!("將依序執行：\n{steps}")))
        }
    }
}

const DISABLED: &str = "使用者在工坊右上角關閉了「電腦操作」，沒有執行。請不要重試，先問使用者要不要打開。";

/// 是桌面工具就先在工坊右上角跳 toast 說明要做什麼，倒數（使用者設定的秒數）內使用者沒按「拒絕」才執行並回傳結果（截圖例外，直接做）；不是回 None
pub fn call(name: &str, arguments: &Value) -> Option<Result<String, String>> {
    if name == HELP_TOOL {
        return Some(Ok(HELP_TEXT.to_string()));
    }
    matches!(name, WINDOWS_TOOL | READ_TOOL | SCREENSHOT_TOOL | INPUT_TOOL | WATCH_TOOL).then(|| {
        if !crate::mcp_bridge::read_desktop_confirm().is_desktop_enabled {
            return Err(DISABLED.to_string());
        }
        // 截圖只讀，而且截完會在右上角顯示縮圖讓使用者看到 agent 看了什麼（desktop_ops.rs 的 show_preview），不先倒數；
        // 「電腦操作」總開關仍然有效（上面已檢查）
        if name == SCREENSHOT_TOOL {
            return browser::request(name, arguments.clone());
        }
        let (title, detail) = confirm_text(name, arguments)?;
        tools::notify_with_veto(&title, &detail, crate::mcp_bridge::read_desktop_confirm().veto_secs)?;
        // 關閉視窗可能丟掉沒存檔的資料：倒數 toast 不夠，要使用者明確按允許
        if name == INPUT_TOOL && closes_a_window(arguments) {
            tools::ask_user_permission(&title, &format!("{detail}\n\n這批操作包含「關閉視窗」，可能丟掉沒存檔的資料，請確認。"))?;
        }
        let result = browser::request(name, arguments.clone())?;
        if name == INPUT_TOOL {
            log_result(&title, &detail, &result);
        }
        Ok(result)
    })
}

/// 步驟裡有沒有 window close（純計算）
fn closes_a_window(arguments: &Value) -> bool {
    arguments.get("steps").and_then(Value::as_array).is_some_and(|steps| {
        steps.iter().any(|step| step.get("action").and_then(Value::as_str) == Some("window") && step.get("op").and_then(Value::as_str) == Some("close"))
    })
}

/// 結果文字裡的前後截圖路徑（純計算）：「操作前截圖：路徑」與「操作後截圖：」（image 模式是「存在：」）各一行，各是一個 { label, path }
fn shot_paths(result: &str) -> Vec<Value> {
    [(&["操作前截圖："][..], "操作前"), (&["操作後截圖：", "存在："][..], "操作後")]
        .iter()
        .filter_map(|(marks, label)| {
            let path = marks.iter().find_map(|mark| result.split_once(mark)?.1.lines().next())?.trim();
            (!path.is_empty()).then(|| json!({ "label": label, "path": path }))
        })
        .collect()
}

/// 操作做完把前後截圖記進工坊的遙控紀錄，使用者事後在收件匣看得到 agent 實際做了什麼；記不進去不影響結果
fn log_result(title: &str, detail: &str, result: &str) {
    let images = shot_paths(result);
    if images.is_empty() {
        return;
    }
    let _ = browser::request("desktop_log", json!({ "title": format!("{title}（已完成）"), "detail": detail, "answer": "allow", "place": "toast", "images": images }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_steps_are_detected() {
        assert!(closes_a_window(&json!({ "steps": [{ "action": "wait", "ms": 1 }, { "action": "window", "op": "close" }] })));
        assert!(!closes_a_window(&json!({ "steps": [{ "action": "window", "op": "maximize" }] })));
        assert!(!closes_a_window(&json!({})));
    }

    #[test]
    fn before_and_after_shots_are_read_from_the_result() {
        let result = "已照順序做完 1 個步驟。畫面變化約 3.0%。已擷取整個桌面，存在：C:\\a\\after.png\n用 Read 工具打開。\n操作前截圖：C:\\a\\before.png";
        assert_eq!(shot_paths(result), vec![json!({ "label": "操作前", "path": "C:\\a\\before.png" }), json!({ "label": "操作後", "path": "C:\\a\\after.png" })]);
        let text_mode = "已照順序做完 1 個步驟。畫面變化約 3.0%。\n操作前截圖：C:\\a\\before.png\n操作後截圖：C:\\a\\after.png\n（前後截圖只供事後稽核，不必讀）";
        assert_eq!(shot_paths(text_mode), vec![json!({ "label": "操作前", "path": "C:\\a\\before.png" }), json!({ "label": "操作後", "path": "C:\\a\\after.png" })]);
        assert!(shot_paths("沒有路徑").is_empty());
    }
}
