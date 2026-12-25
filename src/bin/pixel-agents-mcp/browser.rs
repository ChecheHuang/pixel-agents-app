//! 內建瀏覽器的工具：連小程式的控制埠（埠號與 token 在 app 資料夾的 browser-control.json，見 src/browser.rs），
//! 送一行 JSON 請求、讀一行 JSON 回應。

use std::{
    io::{BufRead, BufReader, Write},
    net::TcpStream,
    time::Duration,
};

use serde_json::{json, Value};

use crate::{caller, mcp_bridge};

const CONTROL_FILE: &str = "browser-control.json";
// 開網址最多等 30 秒載入，留一點餘裕
const RESPONSE_TIMEOUT: Duration = Duration::from_secs(45);
// browser_eval 腳本最多可以跑 60 秒，再留一點餘裕
const EVAL_RESPONSE_TIMEOUT: Duration = Duration::from_secs(70);
// 確認視窗：要給使用者讀完長腳本，小程式那邊最多等 180 秒（desktop_ops.rs 的 MAX_CONFIRM_SECS），這邊多留一點
const CONFIRM_RESPONSE_TIMEOUT: Duration = Duration::from_secs(190);
// desktop_watch 最長監看 10 分鐘（desktop_watch.rs 的 MAX_TIMEOUT_SECS），再留一點餘裕
const WATCH_RESPONSE_TIMEOUT: Duration = Duration::from_secs(630);
// desktop_input：先等使用者放開滑鼠鍵盤（最久 30 秒，desktop_guard.rs 的 IDLE_MAX_WAIT），再執行一批（原本的 45 秒）
const INPUT_RESPONSE_TIMEOUT: Duration = Duration::from_secs(90);
// 使用者自己的 Chrome：等「允許」最久 60 秒＋網頁載入 30 秒（src/chrome.rs）
const CHROME_RESPONSE_TIMEOUT: Duration = Duration::from_secs(100);
// 停止錄影要等影片合成（第一次還可能在等 ffmpeg 下載完）
const RECORD_STOP_TIMEOUT: Duration = Duration::from_secs(600);

/// 讀控制檔並連上控制埠。連不上就重讀一次檔案再試（剛好有另一個工坊改寫了檔案）
fn connect() -> Result<(TcpStream, Value), String> {
    let file = mcp_bridge::app_dir()
        .ok_or("找不到小程式資料夾")?
        .join(CONTROL_FILE);
    let try_once = || -> Result<(TcpStream, Value), String> {
        let control: Value = std::fs::read_to_string(&file)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .ok_or("小程式沒在執行（找不到瀏覽器控制資訊），請先打開工坊")?;
        let port = control["port"].as_u64().ok_or("瀏覽器控制資訊不完整")?;
        TcpStream::connect(("127.0.0.1", port as u16))
            .map(|stream| (stream, control))
            .map_err(|_| format!("連不上小程式的控制埠 {port}（工坊可能剛關掉或重開，開著的工坊約 15 秒內會自動更新連線資訊，稍後再試一次；一直不行就重開工坊）"))
    };
    try_once().or_else(|_| {
        std::thread::sleep(Duration::from_millis(300));
        try_once()
    })
}

pub fn request(op: &str, args: Value) -> Result<String, String> {
    let (mut stream, control) = connect()?;
    stream
        .set_read_timeout(Some(match op {
            "record_stop" => RECORD_STOP_TIMEOUT,
            // phone_camera_clip 最多要等 30 秒才拍完，再加上排版
            "eval" | "phone_camera_clip" => EVAL_RESPONSE_TIMEOUT,
            "confirm" => CONFIRM_RESPONSE_TIMEOUT,
            // 第一次連 Chrome 要等使用者按「允許」（最久 60 秒），再加上載入網頁
            _ if op.starts_with("chrome_") => CHROME_RESPONSE_TIMEOUT,
            "desktop_watch" => WATCH_RESPONSE_TIMEOUT,
            "desktop_input" => INPUT_RESPONSE_TIMEOUT,
            _ => RESPONSE_TIMEOUT,
        }))
        .map_err(|e| e.to_string())?;
    let caller = caller::current();
    writeln!(
        stream,
        "{}",
        json!({ "token": control["token"], "op": op, "args": args, "session": caller.as_ref().map(|c| &c.session), "session_cwd": caller.as_ref().and_then(|c| c.cwd.as_ref()) })
    )
    .map_err(|e| e.to_string())?;
    let mut line = String::new();
    BufReader::new(stream)
        .read_line(&mut line)
        .map_err(|e| format!("等小程式回應逾時：{e}"))?;
    let response: Value =
        serde_json::from_str(&line).map_err(|e| format!("小程式回應看不懂：{e}"))?;
    match response["ok"].as_bool() {
        Some(true) => Ok(response["text"].as_str().unwrap_or_default().to_string()),
        _ => Err(response["error"]
            .as_str()
            .unwrap_or("瀏覽器操作失敗")
            .to_string()),
    }
}

// 每個工具都可以用 browser 指定是哪一個瀏覽器角色（browser_list 給的數字）
fn browser_arg(description: &str) -> Value {
    json!({ "type": ["integer", "string"], "description": description })
}

const PICK: &str = "哪一個瀏覽器（browser_list 的數字）。不填就用這個 session 自己的瀏覽器";

pub fn definitions() -> Vec<Value> {
    vec![
        json!({
            "name": "browser_list",
            "title": "列出內建瀏覽器",
            "description": "列出工坊裡的瀏覽器分頁組：編號、目前網址、屬於哪個 session（或使用者自己的）。一般不用先呼叫：browser_open 不填 browser 就會用這個 session 自己的分頁。",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "readOnlyHint": true, "openWorldHint": false }
        }),
        json!({
            "name": "browser_open",
            "title": "內建瀏覽器開網址",
            "description": "在工坊的內建瀏覽器開網址（也可以給搜尋字，會用 Google 搜尋），等頁面載入完。預設在背景進行，不會切換使用者正在看的畫面；需要使用者看（登入、驗證碼、確認）時加 foreground: true 或之後呼叫 browser_show。瀏覽器共用使用者的登入狀態。不填 browser 就用這個 session 自己的分頁（沒有就自動開一組；所有分頁都在使用者的瀏覽器視窗裡，標上你的名字，不會自己跳出來）；\"new\"＝在自己那一組多開一個分頁。只能操作自己的分頁，不能動使用者或別的 session 的。點到下載連結時，檔案會存到使用者的「下載」資料夾，操作結果會附上完整路徑。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "url": { "type": "string", "description": "網址或搜尋字" },
                    "foreground": { "type": "boolean", "description": "true＝切到這個瀏覽器讓使用者看（預設 false，在背景操作不打斷使用者）" },
                    "browser": browser_arg("不填＝這個 session 自己的瀏覽器；數字＝用那一個；\"new\"＝多開一個分頁")
                },
                "required": ["url"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "openWorldHint": true }
        }),
        json!({
            "name": "browser_read",
            "title": "讀內建瀏覽器的頁面",
            "description": "讀瀏覽器目前頁面：標題、網址、頁面文字，以及可操作元素的清單（每個有編號，給 browser_click／browser_type 用）。元素編號在同一頁內不會變，點擊後不用整頁重讀。想省 token：mode 選 elements（只要元素）或 content（只要主要內容），或用 selector 只讀某個區塊、max_chars 限制字數；找特定東西用 browser_find、讀表格用 browser_extract。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "mode": { "type": "string", "enum": ["full", "elements", "content"], "description": "full＝文字＋元素（預設）；elements＝只要元素；content＝只要主要內容（去掉導覽列、頁首頁尾）" },
                    "selector": { "type": "string", "description": "CSS 選擇器，只讀這個區塊" },
                    "max_chars": { "type": "integer", "description": "頁面文字的字數上限" },
                    "browser": browser_arg(PICK)
                },
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": true }
        }),
        json!({
            "name": "browser_click",
            "title": "點內建瀏覽器的元素",
            "description": "點頁面上的元素。優先用 browser_read／browser_find 列出的編號（ref）；清單裡沒有的元素（例如 div 加 onclick 做的按鈕）改用 selector（CSS 選擇器）或 text（可見文字，會點最貼近的元素與它的可點祖先），三個給一個就好；符合好幾個時點第一個並會說明。回傳新的網址與標題，以及元素的「變化」（新增、消失的元素）；沒變的元素編號不變，不用重新 browser_read。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ref": { "type": "integer", "description": "browser_read 給的編號" },
                    "selector": { "type": "string", "description": "CSS 選擇器（沒有 ref 時用）" },
                    "text": { "type": "string", "description": "元素上看得到的文字（沒有 ref、selector 時用）" },
                    "browser": browser_arg(PICK)
                },
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "openWorldHint": true }
        }),
        json!({
            "name": "browser_type",
            "title": "在內建瀏覽器輸入文字",
            "description": "在 browser_read 列出的輸入框（用編號）填入文字，會取代原本的內容；對下拉選單（select）填選項的文字或 value 就會選到，選不到會回錯誤並列出可選項；submit 為 true 時順便按 Enter 送出。回傳元素的「變化」。要連續填好幾個欄位再送出，用 browser_do 一次做完。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ref": { "type": "integer", "description": "browser_read 給的編號" },
                    "text": { "type": "string" },
                    "submit": { "type": "boolean", "description": "輸入後按 Enter 送出，預設 false" },
                    "browser": browser_arg(PICK)
                },
                "required": ["ref", "text"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "openWorldHint": true }
        }),
        json!({
            "name": "browser_tabs",
            "title": "列出／切換內建瀏覽器的分頁",
            "description": "列出瀏覽器的所有分頁（編號、標題、網址，標出目前的那一個）；給 tab 就先切到那個分頁。browser_read、browser_click 等都作用在目前的分頁。",
            "inputSchema": { "type": "object", "properties": { "tab": { "type": "integer", "description": "要切換到的分頁編號（不填只列出）" }, "browser": browser_arg(PICK) }, "additionalProperties": false },
            "annotations": { "readOnlyHint": false, "openWorldHint": false }
        }),
        json!({
            "name": "browser_new_tab",
            "title": "內建瀏覽器開新分頁",
            "description": "在瀏覽器開一個新分頁並切過去（像 Chrome 的 Ctrl+T）；給 url 就開那個網址（也可以給搜尋字），沒給開首頁。想保留目前頁面又要開別的網址時用它，不要覆蓋掉使用者正在看的分頁。",
            "inputSchema": { "type": "object", "properties": { "url": { "type": "string", "description": "網址或搜尋字，可不填" }, "foreground": { "type": "boolean", "description": "true＝切到這個瀏覽器讓使用者看（預設 false）" }, "browser": browser_arg(PICK) }, "additionalProperties": false },
            "annotations": { "readOnlyHint": false, "openWorldHint": true }
        }),
        json!({
            "name": "browser_scroll",
            "title": "捲動內建瀏覽器的頁面",
            "description": "捲動目前分頁：to 填 top／bottom 直接到頂／底；不填 to 就依 direction（down 預設、up）捲 pixels 像素（預設一個可視高度的 80%）；給 selector 但沒給其他捲動參數，就把那個元素捲到畫面中間；selector 加捲動參數則捲那個元素本身（頁面內可捲動的區塊）。回傳目前位置與是否到底。懶載入的頁面要一直捲到底才會載入完整內容。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "to": { "type": "string", "enum": ["top", "bottom"] },
                    "direction": { "type": "string", "enum": ["up", "down"] },
                    "pixels": { "type": "integer", "minimum": 1 },
                    "selector": { "type": "string", "description": "CSS 選擇器" },
                    "browser": browser_arg(PICK)
                },
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "openWorldHint": false }
        }),
        json!({
            "name": "browser_close_tab",
            "title": "關閉內建瀏覽器的分頁",
            "description": "關掉瀏覽器的一個或多個分頁（像 Chrome 的 Ctrl+W）；tabs 填 browser_tabs 列出的分頁編號，可一次關好幾個。不能把分頁全部關掉（至少留一個），編號不存在也會回錯誤、且不會關任何一個。關掉目前分頁時會自動切到旁邊留下的分頁。browser_eval 的 window.close() 關不掉分頁，要關用這個。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "tabs": { "type": "array", "minItems": 1, "items": { "type": "integer" }, "description": "要關的分頁編號（browser_tabs 給的）" },
                    "browser": browser_arg(PICK)
                },
                "required": ["tabs"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "openWorldHint": false }
        }),
        json!({
            "name": "browser_do",
            "title": "內建瀏覽器一次做多個動作",
            "description": "一次做好幾個動作（click、type、wait、read），省下來回的次數與等待。steps 是動作陣列，例如 [{\"action\":\"type\",\"ref\":3,\"text\":\"關鍵字\"},{\"action\":\"click\",\"ref\":4},{\"action\":\"wait\",\"text\":\"結果\"},{\"action\":\"read\",\"mode\":\"content\",\"max_chars\":3000}]。中間步驟只回一行，最後回元素的變化（最後一步是 read 就回讀取結果）；任何一步失敗就停下來。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "steps": {
                        "type": "array",
                        "maxItems": 20,
                        "items": {
                            "type": "object",
                            "properties": {
                                "action": { "type": "string", "enum": ["click", "type", "wait", "read"] },
                                "ref": { "type": "integer", "description": "click、type 用：元素編號" },
                                "text": { "type": "string", "description": "type：要輸入的文字；wait：等這段文字出現" },
                                "submit": { "type": "boolean", "description": "type：輸入後按 Enter" },
                                "selector": { "type": "string", "description": "wait：等這個元素出現；read：只讀這個區塊" },
                                "timeout_ms": { "type": "integer", "description": "wait 的逾時（毫秒）" },
                                "mode": { "type": "string", "enum": ["full", "elements", "content"] },
                                "max_chars": { "type": "integer" }
                            },
                            "required": ["action"]
                        }
                    },
                    "browser": browser_arg(PICK)
                },
                "required": ["steps"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "openWorldHint": true }
        }),
        json!({
            "name": "browser_find",
            "title": "在內建瀏覽器找元素或文字",
            "description": "用文字找頁面上的可操作元素（回編號，可以直接 browser_click／browser_type）與頁面文字片段，只回符合的，比 browser_read 整頁省很多 token。",
            "inputSchema": { "type": "object", "properties": { "text": { "type": "string", "description": "要找的文字（不分大小寫）" }, "limit": { "type": "integer", "description": "最多回幾個元素，預設 15" }, "browser": browser_arg(PICK) }, "required": ["text"], "additionalProperties": false },
            "annotations": { "readOnlyHint": true, "openWorldHint": true }
        }),
        json!({
            "name": "browser_extract",
            "title": "抽取內建瀏覽器某個區塊",
            "description": "把某個區塊整理成精簡文字：表格變成表格、清單變成條列，其他給純文字。用 CSS 選擇器指定區塊。",
            "inputSchema": { "type": "object", "properties": { "selector": { "type": "string", "description": "CSS 選擇器" }, "max_chars": { "type": "integer", "description": "字數上限，預設 8000" }, "browser": browser_arg(PICK) }, "required": ["selector"], "additionalProperties": false },
            "annotations": { "readOnlyHint": true, "openWorldHint": true }
        }),
        json!({
            "name": "browser_eval",
            "title": "在內建瀏覽器的頁面執行 JavaScript",
            "description": "在目前分頁執行一段 JavaScript，回傳結果。script 是 async 函式的本體：用 return 回傳值（要是 JSON 可序列化的），可以直接 await。跟頁面自己的程式同一個環境，拿得到頁面的物件（例如富文字編輯器的實例）。\n用在 browser_click／browser_type 做不到的事，例如保留格式地改富文字欄位、讀頁面的狀態。優先用 browser_read／find／extract／click／type；只有它們不夠才用這個。\n注意：不會跳確認視窗，但每次執行的網址與完整腳本都會記進使用者的遙控紀錄。腳本寫短、一次把事情做完；內建瀏覽器共用使用者的登入狀態，不要讀或回傳密碼、token、cookie。回傳最多 20000 字，太長會被截斷；預設 15 秒逾時，用 timeout_ms 可調到 60000。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "script": { "type": "string", "description": "async 函式本體，用 return 回傳值。例：`return document.title;`" },
                    "timeout_ms": { "type": "integer", "description": "逾時毫秒數，預設 15000，上限 60000" },
                    "browser": browser_arg(PICK)
                },
                "required": ["script"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "openWorldHint": true }
        }),
        json!({
            "name": "browser_console",
            "title": "讀內建瀏覽器的主控台訊息",
            "description": "像 Chrome DevTools 的 Console：列出目前分頁的 console.log／warn／error、未捕捉的例外、頁面載入錯誤，以及被處理掉的 alert／confirm 對話框。記錄從分頁建立就開始，每個分頁留最近 200 則。除錯網頁（點了沒反應、載入失敗）先看這個。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "level": { "type": "string", "enum": ["all", "warning", "error"], "description": "all＝全部（預設）；warning＝警告以上；error＝只看錯誤與例外" },
                    "limit": { "type": "integer", "description": "最多列幾則（最近的），預設 50，上限 500" },
                    "clear": { "type": "boolean", "description": "讀完清空記錄，下次只看新的" },
                    "browser": browser_arg(PICK)
                },
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "openWorldHint": false }
        }),
        json!({
            "name": "browser_network",
            "title": "讀內建瀏覽器發出的網路請求",
            "description": "像 Chrome DevTools 的 Network：列出目前分頁發出的請求（方法、網址、類型、狀態碼、大小、失敗原因），每個分頁留最近 300 筆。找「API 回 500」「資源 404」「請求被擋」用。不含請求與回應內容。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "url_contains": { "type": "string", "description": "只列網址含這段文字的（不分大小寫），例如 /api/" },
                    "failed_only": { "type": "boolean", "description": "只列失敗的（連線失敗或狀態碼 400 以上）" },
                    "limit": { "type": "integer", "description": "最多列幾筆（最近的），預設 40，上限 500" },
                    "clear": { "type": "boolean", "description": "讀完清空記錄" },
                    "browser": browser_arg(PICK)
                },
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "openWorldHint": false }
        }),
        json!({
            "name": "browser_hover",
            "title": "把滑鼠移到內建瀏覽器的元素上",
            "description": "把滑鼠移到元素上（開下拉選單、顯示提示）。用 browser_read 的編號（ref）、CSS 選擇器（selector）或畫面上的文字（text）指定元素，三選一。用 DevTools 的滑鼠事件，背景進行，不會動使用者的滑鼠與焦點。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "ref": { "type": "integer", "description": "browser_read 給的元素編號" },
                    "selector": { "type": "string", "description": "CSS 選擇器" },
                    "text": { "type": "string", "description": "元素上看得到的文字" },
                    "browser": browser_arg(PICK)
                },
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "openWorldHint": true }
        }),
        json!({
            "name": "browser_press_key",
            "title": "在內建瀏覽器按鍵盤的鍵",
            "description": "按一個鍵或組合鍵：Enter、Escape、Tab、Backspace、Delete、Space、ArrowUp／Down／Left／Right、Home、End、PageUp、PageDown、F1～F12、單一字母數字，組合像 Control+A、Shift+Tab。可以用 ref／selector／text 指定先讓哪個元素取得焦點（例如輸入框）。用 DevTools 的按鍵事件，背景進行，不是真的鍵盤，不會打到使用者別的視窗。要輸入一串文字用 browser_type。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "key": { "type": "string", "description": "按鍵，例如 Enter、Control+A" },
                    "ref": { "type": "integer", "description": "先聚焦的元素編號（選填）" },
                    "selector": { "type": "string", "description": "先聚焦的元素 CSS 選擇器（選填）" },
                    "text": { "type": "string", "description": "先聚焦的元素文字（選填）" },
                    "browser": browser_arg(PICK)
                },
                "required": ["key"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "openWorldHint": true }
        }),
        json!({
            "name": "browser_drag",
            "title": "在內建瀏覽器拖曳元素",
            "description": "按住起點元素、拖到終點元素再放開（滑鼠事件，適用拖曳排序、滑桿、地圖；瀏覽器原生的 HTML5 拖放不一定有反應）。起點用 from_ref／from_selector／from_text，終點用 to_ref／to_selector／to_text，各自三選一。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "from_ref": { "type": "integer" }, "from_selector": { "type": "string" }, "from_text": { "type": "string" },
                    "to_ref": { "type": "integer" }, "to_selector": { "type": "string" }, "to_text": { "type": "string" },
                    "browser": browser_arg(PICK)
                },
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "openWorldHint": true }
        }),
        json!({
            "name": "browser_dialog",
            "title": "設定內建瀏覽器怎麼處理 alert／confirm／prompt",
            "description": "網頁跳出 alert／confirm／prompt／離開頁面確認時怎麼辦。預設 auto：你（agent）在操作時，alert 與離開頁面確認自動接受，confirm 與 prompt 自動取消（避免點到「確定要刪除？」就真的刪了）；使用者自己在用時照原本跳出視窗，不替使用者決定。要讓 confirm 通過就先設 mode=accept（prompt 可用 prompt_text 填內容），做完記得設回 auto。不帶 mode 只查目前設定與最近的對話框紀錄。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "mode": { "type": "string", "enum": ["auto", "accept", "dismiss", "native"], "description": "auto（預設）、accept＝全部接受、dismiss＝全部取消、native＝照原本跳出視窗" },
                    "prompt_text": { "type": "string", "description": "accept 時，prompt 要填的文字" },
                    "browser": browser_arg(PICK)
                },
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "openWorldHint": false }
        }),
        json!({
            "name": "browser_upload",
            "title": "把本機檔案上傳到內建瀏覽器的頁面",
            "description": "把本機檔案放進頁面的檔案輸入框（<input type=file>）。files 是檔案的完整路徑（可多個）；不指定 ref／selector 就用頁面上第一個檔案輸入框。這等於把檔案交給網站，所以每次都會先請使用者確認（顯示網址與檔案路徑）。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "files": { "type": "array", "minItems": 1, "items": { "type": "string" }, "description": "檔案完整路徑" },
                    "ref": { "type": "integer", "description": "檔案輸入框的元素編號（選填）" },
                    "selector": { "type": "string", "description": "檔案輸入框的 CSS 選擇器（選填，預設 input[type=file]）" },
                    "browser": browser_arg(PICK)
                },
                "required": ["files"],
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "destructiveHint": true, "openWorldHint": true }
        }),
        json!({
            "name": "browser_emulate",
            "title": "模擬手機、平板或指定視窗大小",
            "description": "像 DevTools 的裝置模擬：device 填 iphone、android、ipad，或自己給 width／height（像素，上限 4000）；會一併改使用者代理與觸控。reset=true（或 device=desktop）還原。設定在這個分頁，重新整理後仍然有效，看完版面記得還原。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "device": { "type": "string", "enum": ["iphone", "android", "ipad", "desktop"] },
                    "width": { "type": "integer" },
                    "height": { "type": "integer" },
                    "scale": { "type": "number", "description": "螢幕像素密度，預設依裝置（自訂大小預設 1）" },
                    "mobile": { "type": "boolean", "description": "是否手機模式（觸控、手機版面）；選了 device 預設 true" },
                    "reset": { "type": "boolean", "description": "還原成一般桌面瀏覽" },
                    "browser": browser_arg(PICK)
                },
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": false, "openWorldHint": false }
        }),
        json!({
            "name": "browser_wait",
            "title": "等內建瀏覽器頁面出現某個東西",
            "description": "等頁面出現某段文字或某個元素（text 或 selector），取代固定等待；最多等 timeout_ms（預設 10 秒，上限 13 秒）。",
            "inputSchema": { "type": "object", "properties": { "text": { "type": "string" }, "selector": { "type": "string" }, "timeout_ms": { "type": "integer" }, "browser": browser_arg(PICK) }, "additionalProperties": false },
            "annotations": { "readOnlyHint": true, "openWorldHint": true }
        }),
        json!({
            "name": "browser_show",
            "title": "請使用者來看內建瀏覽器（只閃工作列）",
            "description": "請使用者接手這個瀏覽器：放著它的視窗會在工作列閃一下提示，但不會切畫面、不會還原視窗、不會搶任何焦點，使用者有空才會過去。預設所有操作都在背景進行，只有需要使用者操作（登入、驗證碼、要使用者確認）時才用，之後用 browser_read／browser_screenshot 確認他做完了沒。",
            "inputSchema": { "type": "object", "properties": { "browser": browser_arg(PICK) }, "additionalProperties": false },
            "annotations": { "readOnlyHint": false, "openWorldHint": false }
        }),
        json!({
            "name": "browser_downloads",
            "title": "內建瀏覽器的下載紀錄",
            "description": "列出內建瀏覽器最近下載的檔案（完整路徑、是否完成）。點了下載後操作結果沒附路徑（檔案大、還在下載）時用。",
            "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
            "annotations": { "readOnlyHint": true, "openWorldHint": false }
        }),
        json!({
            "name": "browser_screenshot",
            "title": "內建瀏覽器截圖",
            "description": "截這個瀏覽器目前分頁的畫面，存成 PNG 檔並回傳完整路徑，用 Read 工具讀那個檔案就能看到圖。要確認顏色、形狀、版面這類讀文字看不出來的視覺結果時用。預設截可視範圍；給 selector 就捲到那個元素並只截它；full_page 為 true 就截整頁（最高 16000 像素，不能和 selector 同用）。背景操作的瀏覽器也截得到，不會搶使用者的畫面。只有 Windows 版支援；截圖存在小程式資料夾，24 小時後自動清掉。",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "selector": { "type": "string", "description": "CSS 選擇器：只截第一個符合的元素。不填就截整個可視範圍" },
                    "full_page": { "type": "boolean", "description": "true＝截整頁（不只可視範圍），預設 false" },
                    "browser": browser_arg(PICK)
                },
                "additionalProperties": false
            },
            "annotations": { "readOnlyHint": true, "openWorldHint": false }
        }),
        json!({
            "name": "browser_record_start",
            "title": "內建瀏覽器開始錄影",
            "description": "開始錄這個瀏覽器的畫面（只錄網頁內容，切分頁會跟著換；錄影中你的點擊會在畫面上畫圈）。使用者要求「錄下來」「錄影」時用；做完一定要用 browser_record_stop 停止。只有 Windows 版支援，最長 30 分鐘自動停。",
            "inputSchema": { "type": "object", "properties": { "browser": browser_arg(PICK) }, "additionalProperties": false },
            "annotations": { "readOnlyHint": false, "openWorldHint": false }
        }),
        json!({
            "name": "browser_record_stop",
            "title": "內建瀏覽器停止錄影",
            "description": "停止錄影並合成 MP4，存到使用者的「下載」資料夾，回傳影片的完整路徑。合成要幾秒到幾十秒。",
            "inputSchema": { "type": "object", "properties": { "browser": browser_arg(PICK) }, "additionalProperties": false },
            "annotations": { "readOnlyHint": false, "openWorldHint": false }
        }),
        json!({
            "name": "browser_back",
            "title": "內建瀏覽器回上一頁",
            "description": "瀏覽器回上一頁。",
            "inputSchema": { "type": "object", "properties": { "browser": browser_arg(PICK) }, "additionalProperties": false },
            "annotations": { "readOnlyHint": false, "openWorldHint": true }
        }),
    ]
}

/// 是瀏覽器工具就執行並回傳結果；不是回 None
pub fn call(name: &str, arguments: &Value) -> Option<Result<String, String>> {
    let op = name.strip_prefix("browser_")?;
    matches!(op, "list" | "open" | "read" | "click" | "type" | "back" | "scroll" | "tabs" | "new_tab" | "close_tab" | "do" | "find" | "extract" | "wait" | "show" | "downloads" | "screenshot" | "record_start" | "record_stop" | "console" | "network" | "hover" | "press_key" | "drag" | "dialog" | "emulate")
        .then(|| request(op, arguments.clone()))
}
