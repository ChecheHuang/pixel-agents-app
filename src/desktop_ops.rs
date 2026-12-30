//! Claude Desktop 指揮 session 時，MCP（pixel-agents-mcp）要小程式幫忙的事，都走瀏覽器控制埠（見 browser.rs）：
//! - confirm：開新 agent、對 agent 送字這類會動手的操作，先在工坊跳確認，使用者按「允許」才做；
//!   設定開了「也發系統通知」時同時發一則帶按鈕的通知（Windows），按哪一邊都是答同一個請求
//! - desktop_log：在 Claude Desktop 對話裡核准的操作，也記進工坊的遙控紀錄
//! - projects：目前「+」選單裡的專案資料夾（開新 agent 要選哪一個）
//! - name_agent：新開的 agent 取名
//! - phone_camera_snapshot：從主畫面正在顯示的手機即時取景擷取一張，存成圖片（沒有取景就回說明）
//! - phone_camera_clip：取景中的一段（剛剛過去或從現在起幾秒）排成連拍拼圖
//! - desktop_windows／desktop_screenshot：桌面視窗清單與截圖（desktop_capture.rs，只讀）
//! - desktop_input：帶到前景、點擊、打字、按鍵（desktop_input.rs）；desktop_watch：等畫面變化或文字出現（desktop_watch.rs）
//! - link_agents：agent 之間送了訊息或交接，記一筆讓卡片顯示來源與去向（頁面的名字只存在頁面裡）
//!
//! 另外是設定面板的「Desktop 確認位置」與卡片右鍵「交接給…」用的 tauri 指令。

use serde_json::{json, Value};
use std::{
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};
use tauri::AppHandle;

use crate::browser::run_in_main;
use crate::mcp_bridge::{self, DesktopConfirm};
use crate::office::{self, Status};
use crate::{handoff, terminal};

/// 確認視窗預設等使用者多久；比 MCP 那邊等回應的 45 秒短，逾時視為拒絕。
/// 要讀長腳本的請求可以用 timeoutSecs 要求更久（上限 MAX_CONFIRM_SECS，MCP 那邊要等得更久才對得上）
const DEFAULT_CONFIRM_SECS: u64 = 40;
const MAX_CONFIRM_SECS: u64 = 180;
const MAX_VETO_SECS: u64 = 30;
const SAVED_MARKS: [&str; 2] = ["存在：", "操作後截圖："];
const INPUT_BANNER: &str = "agent 正在操作你的電腦…按 Esc 兩下可以中止";
const WAIT_IDLE_BANNER: &str = "agent 想操作你的電腦，等你放開滑鼠鍵盤幾秒後才會動手…";
const WATCH_BANNER: &str = "agent 正在監看你的畫面…按 Esc 兩下可以中止";
const MAX_LOG_IMAGES: usize = 4;
// 縮圖 toast 最多送這麼大的圖進頁面（截圖已經縮到最長邊 MAX_SIDE_PX 以內，通常遠小於這個）
const MAX_PREVIEW_BYTES: usize = 6 * 1024 * 1024;
const MAX_PREVIEW_FILE_BYTES: u64 = 15 * 1024 * 1024;
const QUERY_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_GALLERY_IMAGES: usize = 20;
const MAX_LABEL_CHARS: usize = 40;
// 一次交代好幾個 agent 時，每一段的預覽加起來會比較長
const MAX_TEXT_CHARS: usize = 3000;
// 詳細內容（例如 browser_eval 的完整腳本）要讓使用者看完整份，上限跟腳本長度上限一致再留一點給標頭
const MAX_DETAIL_CHARS: usize = 52_000;
const NOTICE_BODY_CHARS: usize = 120;

static NEXT_CONFIRM: AtomicU64 = AtomicU64::new(1);

fn text_arg<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key).and_then(Value::as_str).ok_or_else(|| format!("缺少 {key}"))
}

fn clipped(text: &str, max: usize) -> String {
    text.chars().take(max).collect()
}

fn confirm(app: &AppHandle, args: &Value) -> Result<String, String> {
    let title = clipped(text_arg(args, "title")?, MAX_TEXT_CHARS);
    let detail = clipped(text_arg(args, "detail")?, MAX_DETAIL_CHARS);
    let timeout_secs = args.get("timeoutSecs").and_then(Value::as_u64).unwrap_or(DEFAULT_CONFIRM_SECS).clamp(DEFAULT_CONFIRM_SECS, MAX_CONFIRM_SECS);
    // 「本 session 內同網域都允許」的按鈕文字；沒給就不顯示這個按鈕
    let grant_label = args.get("grantLabel").and_then(Value::as_str).map(|label| clipped(label, 200));
    let id = NEXT_CONFIRM.fetch_add(1, Ordering::Relaxed);
    if mcp_bridge::read_desktop_confirm().notify {
        let body = clipped(&detail, NOTICE_BODY_CHARS);
        crate::notify::notify_confirm(app, &crate::notify::ConfirmNotice { id, title: &title, body: &body });
    }
    // vetoSecs 有值＝不跳確認視窗，改跳 toast 倒數，沒按「拒絕」就算允許
    let veto_ms = args.get("vetoSecs").and_then(Value::as_u64).map(|secs| secs.clamp(1, MAX_VETO_SECS) * 1000);
    let request = json!({ "id": id, "title": title, "detail": detail, "grantLabel": grant_label, "timeoutMs": (timeout_secs - 2) * 1000, "vetoMs": veto_ms });
    let body = format!("return await window.__paDesktop.confirm({request});");
    let answer = run_in_main(app, &body, Duration::from_secs(timeout_secs))?;
    Ok(answer_of(&answer).to_string())
}

/// 頁面回 true＝允許這一次、"session"＝允許並記住（本 session 同網域）、其他＝拒絕（run_in 回的是 JSON，字串會帶引號）
fn answer_of(page_answer: &str) -> &'static str {
    match page_answer.trim_matches('"') {
        "true" => "allow",
        "session" => "allow_session",
        _ => "deny",
    }
}

fn is_dry_run(args: &Value) -> bool {
    args.get("dry_run").and_then(Value::as_bool).unwrap_or(false)
}

/// 執行桌面操作的期間，工坊右上角顯示「正在操作你的電腦，按 Esc 兩下中止」，做完就拿掉
fn with_banner<T>(app: &AppHandle, text: &str, task: impl FnOnce() -> T) -> T {
    let _ = run_in_main(app, &format!("return window.__paDesktop?.banner({}) ?? false;", json!(text)), QUERY_TIMEOUT);
    let result = task();
    let _ = run_in_main(app, "return window.__paDesktop?.banner(null) ?? false;", QUERY_TIMEOUT);
    result
}

/// 遙控紀錄附的截圖（[{ label, path }]，最多 MAX_LOG_IMAGES 張，欄位不是字串的略過）（純計算）
fn log_images(args: &Value) -> Vec<Value> {
    args.get("images")
        .and_then(Value::as_array)
        .map(|images| {
            images
                .iter()
                .filter_map(|image| Some(json!({ "label": image.get("label")?.as_str()?, "path": image.get("path")?.as_str()? })))
                .take(MAX_LOG_IMAGES)
                .collect()
        })
        .unwrap_or_default()
}

/// 截圖回報文字裡的檔案路徑（純計算）：「…存在：路徑」或「操作後截圖：路徑」，後面接換行或句末
fn saved_path(result: &str) -> Option<&str> {
    SAVED_MARKS.iter().find_map(|mark| {
        let path = result.split_once(mark)?.1.lines().next()?.trim();
        path.to_ascii_lowercase().ends_with(".png").then_some(path)
    })
}

/// 截好的圖在右上角跳 toast 給使用者看縮圖。純顯示：讀不到、太大、頁面沒回應都直接略過，不影響截圖本身
fn show_preview(app: &AppHandle, result: &str) {
    use base64::Engine;
    let Some(path) = saved_path(result) else { return };
    let Ok(bytes) = std::fs::read(path) else { return };
    if bytes.len() > MAX_PREVIEW_BYTES {
        return;
    }
    let data_url = format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes));
    let preview = json!({ "title": "桌面截圖", "path": path, "dataUrl": data_url });
    let _ = run_in_main(app, &format!("return window.__paDesktop?.preview({preview}) ?? false;"), QUERY_TIMEOUT);
}

pub fn handle(app: &AppHandle, op: &str, args: &Value) -> Result<String, String> {
    match op {
        "confirm" => confirm(app, args),
        "desktop_log" => {
            let entry = json!({
                "title": clipped(text_arg(args, "title")?, MAX_TEXT_CHARS),
                "detail": clipped(text_arg(args, "detail")?, MAX_TEXT_CHARS),
                "isAllowed": text_arg(args, "answer")? == "allow",
                "place": args.get("place").and_then(Value::as_str).filter(|place| *place == "toast").unwrap_or("desktop"),
                "images": log_images(args),
            });
            run_in_main(app, &format!("return window.__paDesktop.log({entry});"), QUERY_TIMEOUT).map(|_| "ok".to_string())
        }
        "projects" => run_in_main(app, "return window.__paDesktop.projects();", QUERY_TIMEOUT),
        "show_images" => show_images(app, args),
        "phone_camera_snapshot" => crate::lan::camera_snapshot(app),
        "phone_camera_clip" => crate::lan::camera_clip(app, args),
        // 桌面視窗清單與截圖（只讀）：視窗清單 MCP 那邊已經請使用者確認過；截圖不先倒數，截完在右上角顯示縮圖
        "desktop_windows" => crate::desktop_capture::windows_list(),
        "desktop_screenshot" => crate::desktop_capture::screenshot(args).inspect(|result| show_preview(app, result)),
        // 用文字讀視窗（元件或 OCR），不傳圖，給 agent 省 token
        "desktop_read" => crate::desktop_read::run(args),
        // 動手與長時間監看：MCP 那邊已經把整批步驟或監看條件給使用者看過 toast
        // dry_run 只是算說明給 toast 用，不動任何東西，不用顯示「執行中」
        "desktop_input" if is_dry_run(args) => crate::desktop_input::run(args),
        "desktop_input" => {
            // 使用者正在用電腦就先等他放開滑鼠鍵盤，免得動手時打斷他；等太久就放棄（錯誤會回給 agent）
            if !crate::desktop_guard::is_idle() {
                with_banner(app, WAIT_IDLE_BANNER, crate::desktop_guard::wait_for_user_idle)?;
            }
            let result = with_banner(app, INPUT_BANNER, || crate::desktop_input::run(args));
            // 不管成功失敗都記：做到一半失敗也已經送過輸入了
            crate::desktop_guard::mark_batch_finished();
            result.inspect(|result| show_preview(app, result))
        }
        "desktop_watch" => with_banner(app, WATCH_BANNER, || crate::desktop_watch::run(args)).inspect(|result| show_preview(app, result)),
        // 誰把東西送給了誰：卡片徽章顯示「→ 去向」「← 來源」；from 缺或 null＝不是小程式裡的 agent（Claude Desktop）
        "link_agents" => {
            let to = args.get("to").and_then(Value::as_u64).ok_or("缺少 to")?;
            let from = args.get("from").and_then(Value::as_u64).map_or_else(|| "null".to_string(), |id| id.to_string());
            run_in_main(app, &format!("return window.__paLinks?.add({{ from: {from}, to: {to} }}) ?? false;"), QUERY_TIMEOUT).map(|_| "ok".to_string())
        }
        "name_agent" => {
            let agent_id = args.get("agentId").and_then(Value::as_u64).ok_or("缺少 agentId")?;
            let name = text_arg(args, "name")?;
            let body = format!("return window.__paDesktop.nameAgent({{ agentId: {agent_id}, name: {} }});", json!(name));
            run_in_main(app, &body, QUERY_TIMEOUT).map(|_| "ok".to_string())
        }
        _ => Err(format!("不認得的動作：{op}")),
    }
}

/// 終端機裡 Ctrl+點圖片路徑的快速預覽：回傳 data URL。只讀圖片副檔名的檔案，不管在哪個資料夾（截圖存在小程式資料夾，不在專案裡）
#[tauri::command]
pub async fn image_preview(path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || read_image_data_url(std::path::Path::new(&path))).await.map_err(|e| e.to_string())?
}

/// agent 的工具提到的圖片檔（server 的 `agentImages` 訊息）裡，哪些是「剛做出來的」：檔案在、是圖片、大小能預覽、
/// 而且最近 `within_secs` 秒內改過。回路徑與修改時間（毫秒），順序照傳進來的。頁面用它決定要不要跳縮圖（agent-images.js）。
#[tauri::command]
pub async fn recent_images(paths: Vec<String>, within_secs: u64) -> Result<Vec<Value>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let now = std::time::SystemTime::now();
        paths
            .iter()
            .filter_map(|path| {
                let file = std::path::Path::new(path);
                image_mime(file)?;
                let facts = std::fs::metadata(file).ok().filter(|facts| facts.is_file() && facts.len() <= MAX_PREVIEW_FILE_BYTES)?;
                let modified = facts.modified().ok()?;
                is_recent(RecentCheck { modified, now, within_secs }).then(|| json!({ "path": path, "modifiedMs": unix_ms(modified) }))
            })
            .collect()
    })
    .await
    .map_err(|e| e.to_string())
}

struct RecentCheck {
    modified: std::time::SystemTime,
    now: std::time::SystemTime,
    within_secs: u64,
}

/// 修改時間在 now 之前 within_secs 秒內（純計算）。時鐘往回調過、修改時間比現在晚的也算剛改。
fn is_recent(RecentCheck { modified, now, within_secs }: RecentCheck) -> bool {
    now.duration_since(modified).map_or(true, |age| age.as_secs() <= within_secs)
}

fn unix_ms(time: std::time::SystemTime) -> u64 {
    time.duration_since(std::time::UNIX_EPOCH).map_or(0, |since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
}

/// 圖片副檔名對應的 MIME（純計算）；不是圖片回 None
fn image_mime(path: &std::path::Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "bmp" => Some("image/bmp"),
        _ => None,
    }
}

fn read_image_data_url(path: &std::path::Path) -> Result<String, String> {
    use base64::Engine;
    let mime = image_mime(path).ok_or("不是圖片檔（只預覽 png、jpg、gif、webp、bmp）")?;
    let size = std::fs::metadata(path).map_err(|e| format!("讀不到檔案：{e}"))?.len();
    if size > MAX_PREVIEW_FILE_BYTES {
        return Err(format!("圖片太大（{} MB），不預覽", size / 1024 / 1024));
    }
    let bytes = std::fs::read(path).map_err(|e| format!("讀不到檔案：{e}"))?;
    Ok(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

/// agent 叫出圖片面板（image-gallery.js）：paths 是圖片檔路徑，labels 是對應的標題（可少給），index 是先看哪一張。
/// 只是把使用者自己電腦上的圖顯示給使用者看，不用確認；圖本身由頁面切到時才讀（image_preview）
fn show_images(app: &AppHandle, args: &Value) -> Result<String, String> {
    let request = gallery_request(args)?;
    let count = request["items"].as_array().map_or(0, Vec::len);
    run_in_main(app, &format!("return window.__paGallery?.show({request}) ?? false;"), QUERY_TIMEOUT)?;
    Ok(format!("已在工坊顯示圖片面板（{count} 張），使用者可以用 ← → 切換。"))
}

/// show_images 的參數 → 交給頁面的 { items: [{ path, label? }], index }（純計算）。
/// 路徑要是存在的圖片檔，不然直接回錯誤讓 agent 看得到原因，不要讓使用者看到一個空面板
fn gallery_request(args: &Value) -> Result<Value, String> {
    let paths: Vec<&str> = args.get("paths").and_then(Value::as_array).map(|paths| paths.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    if paths.is_empty() {
        return Err("缺少 paths（圖片檔的完整路徑，至少一張）".to_string());
    }
    if paths.len() > MAX_GALLERY_IMAGES {
        return Err(format!("一次最多 {MAX_GALLERY_IMAGES} 張，請分批"));
    }
    let labels = args.get("labels").and_then(Value::as_array);
    let items = paths
        .iter()
        .enumerate()
        .map(|(at, path)| {
            let file = std::path::Path::new(path);
            image_mime(file).ok_or_else(|| format!("不是圖片檔（只顯示 png、jpg、gif、webp、bmp）：{path}"))?;
            if !file.is_file() {
                return Err(format!("找不到檔案：{path}"));
            }
            let label = labels.and_then(|labels| labels.get(at)).and_then(Value::as_str).map(|label| clipped(label, MAX_LABEL_CHARS));
            Ok(json!({ "path": path, "label": label }))
        })
        .collect::<Result<Vec<_>, String>>()?;
    let index = args.get("index").and_then(Value::as_u64).map_or(0, |index| (index as usize).min(items.len() - 1));
    Ok(json!({ "items": items, "index": index }))
}

/// 設定面板：Claude Desktop 的確認要出現在哪裡
#[tauri::command]
pub fn desktop_confirm_settings() -> Value {
    let settings = mcp_bridge::read_desktop_confirm();
    json!({ "notify": settings.notify, "inDesktop": settings.in_desktop, "sendToast": settings.is_send_toast, "vetoSecs": settings.veto_secs, "desktopEnabled": settings.is_desktop_enabled })
}

#[tauri::command]
pub fn set_desktop_confirm_settings(notify: bool, in_desktop: bool, send_toast: bool, veto_secs: u64, desktop_enabled: bool) -> Result<(), String> {
    mcp_bridge::write_desktop_confirm(DesktopConfirm { notify, in_desktop, is_send_toast: send_toast, veto_secs, is_desktop_enabled: desktop_enabled })
}

fn agent_status(agent_id: u64) -> Result<(Status, bool), String> {
    let office = office::open_session()?.finish();
    let agent = office.agents.get(&agent_id).ok_or_else(|| format!("找不到 agent {agent_id}"))?;
    Ok((agent.status(), agent.has_terminal))
}

/// 交出成果的內容：對話紀錄的最後一則回覆，拿不到才用終端機最後幾行
fn latest_result_of(agent_id: u64) -> Result<String, String> {
    let office = office::open_session()?.finish();
    let agent = office.agents.get(&agent_id).ok_or_else(|| format!("找不到 agent {agent_id}"))?;
    crate::transcript::latest_result(agent, &office, handoff::HANDOFF_LINES)
}

/// 卡片右鍵「交接給…」第一步：組出要送給接手者的整段話（跟 MCP 的 handoff_agent 同一份 handoff::compose），給使用者先看
#[tauri::command]
pub async fn agent_handoff_preview(from: u64, from_name: String, note: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (_, has_terminal) = agent_status(from)?;
        if !has_terminal {
            return Err("交出成果的 agent 不是小程式開的，讀不到它的終端機".to_string());
        }
        let output = latest_result_of(from)?;
        terminal::sanitize_input(&handoff::compose(handoff::Handoff { from_name: &from_name, from_id: from, output: &output, note: &note }))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 傳訊息框只傳一句話（不附回覆）時要送的內容：套上「來自誰」的信封（跟 MCP 的 send_to_agent 同一份 handoff::envelope）
#[tauri::command]
pub async fn agent_message_preview(from: u64, from_name: String, body: String) -> Result<String, String> {
    let body = body.trim();
    if body.is_empty() {
        return Err("還沒打要說的話".to_string());
    }
    terminal::sanitize_input(&handoff::envelope(handoff::Message { sender: handoff::Sender::Agent { name: &from_name, id: from }, body }))
}

/// 第二步：使用者看過、按了「交接」才送。送之前確認接手者不在權限或提問選單（打字會變成選選項）
#[tauri::command]
pub async fn agent_handoff_send(to: u64, text: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || send_to_free_agent(to, &text)).await.map_err(|e| e.to_string())?
}

/// 打字給 agent 之前確認它不在權限或提問選單（打字會變成選選項）
fn send_to_free_agent(to: u64, text: &str) -> Result<(), String> {
    let text = terminal::sanitize_input(text)?;
    let (status, has_terminal) = agent_status(to)?;
    if !has_terminal {
        return Err("接手的 agent 不是小程式開的，沒辦法送字給它".to_string());
    }
    if matches!(status, Status::Permission | Status::Question) {
        return Err(format!("接手的 agent 現在{}，先處理完它的選單再交接", status.label()));
    }
    if terminal::shows_menu(to) {
        return Err("接手的 agent 畫面上是一個選單（例如「要不要信任這個資料夾」），先處理完再交接".to_string());
    }
    terminal::send_to_claude(to, &text)
}

/// 頁面代替使用者送字給 Claude 之前問：Claude 是不是已經結束、只剩一般終端機了
#[tauri::command]
pub async fn claude_has_ended(agent_id: u64) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || terminal::has_claude_ended(agent_id)).await.map_err(|e| e.to_string())?
}

/// 連結對話：from 做完一輪，把它最後的回覆轉給 to。回傳有沒有送（回覆是空的、或只說「結束」就不送）。送不出去（對方在選單等）回錯誤
#[tauri::command]
pub async fn agent_relay(from: u64, from_name: String, to: u64) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (_, has_terminal) = agent_status(from)?;
        if !has_terminal {
            return Err("連結的 agent 不是小程式開的，讀不到它的回覆".to_string());
        }
        let reply = latest_result_of(from)?;
        let Some(body) = handoff::relay_body(&reply) else {
            return Ok(false);
        };
        let sender = handoff::Sender::Agent { name: &from_name, id: from };
        send_to_free_agent(to, &handoff::envelope(handoff::Message { sender, body: &body }))?;
        Ok(true)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 收件匣「全部 agent」：某個對話最後一則回覆（讀對話紀錄尾端）。還沒回覆過、找不到紀錄回 None。
/// 頁面只在打開那個分頁、或 agent 狀態變了（做完一輪）時才問，不定時輪詢
#[tauri::command]
pub async fn agent_last_reply(session_id: String) -> Option<String> {
    tauri::async_runtime::spawn_blocking(move || crate::transcript::read_last_reply(&session_id))
        .await
        .ok()
        .flatten()
}

/// 提醒氣泡的細節（做完了：最後回覆的開頭；問問題、等核准：正在等的那個問題或工具）。
/// 頁面只在提醒出現時問一次，讀不到（紀錄還沒寫進去等）回 None，由頁面稍後再試
#[tauri::command]
pub async fn agent_detail(session_id: Option<String>, folder: Option<String>, kind: String) -> Option<String> {
    tauri::async_runtime::spawn_blocking(move || crate::transcript::read_detail(session_id.as_deref(), folder.as_deref(), &kind))
        .await
        .ok()
        .flatten()
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_image_counts_as_recent_only_inside_the_window() {
        use std::time::{Duration, SystemTime};
        let now = SystemTime::UNIX_EPOCH + Duration::from_secs(10_000);
        let check = |age_secs: u64| super::is_recent(super::RecentCheck { modified: now - Duration::from_secs(age_secs), now, within_secs: 300 });
        assert!(check(0));
        assert!(check(300));
        assert!(!check(301));
        // 修改時間比現在晚（時鐘調過）：當成剛改
        assert!(super::is_recent(super::RecentCheck { modified: now + Duration::from_secs(5), now, within_secs: 300 }));
    }

    use super::{answer_of, gallery_request, image_mime, log_images, saved_path};
    use serde_json::json;
    use std::path::Path;

    #[test]
    fn gallery_request_rejects_bad_input_and_clamps_index() {
        assert!(gallery_request(&json!({})).is_err());
        assert!(gallery_request(&json!({ "paths": [] })).is_err());
        assert!(gallery_request(&json!({ "paths": ["C:\\nope\\a.txt"] })).unwrap_err().contains("不是圖片檔"));
        assert!(gallery_request(&json!({ "paths": ["C:\\nope\\a.png"] })).unwrap_err().contains("找不到檔案"));
        let too_many: Vec<String> = (0..21).map(|n| format!("{n}.png")).collect();
        assert!(gallery_request(&json!({ "paths": too_many })).unwrap_err().contains("最多"));
    }

    #[test]
    fn gallery_request_keeps_order_labels_and_clamps_index() {
        let dir = std::env::temp_dir().join(format!("pa-gallery-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (first, second) = (dir.join("a.png"), dir.join("b.JPG"));
        std::fs::write(&first, b"x").unwrap();
        std::fs::write(&second, b"x").unwrap();
        let paths = [first.to_str().unwrap(), second.to_str().unwrap()];
        let request = gallery_request(&json!({ "paths": paths, "labels": ["操作前"], "index": 9 })).unwrap();
        assert_eq!(request["index"], 1);
        assert_eq!(request["items"][0]["label"], "操作前");
        assert!(request["items"][1]["label"].is_null());
        assert_eq!(request["items"][1]["path"], paths[1]);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn log_images_keep_only_well_formed_entries() {
        let args = json!({ "images": [{ "label": "操作前", "path": "C:\\a.png" }, { "label": 1, "path": "x" }, { "path": "y" }, "z"] });
        assert_eq!(log_images(&args), vec![json!({ "label": "操作前", "path": "C:\\a.png" })]);
        assert!(log_images(&json!({})).is_empty());
    }

    #[test]
    fn only_image_extensions_are_previewed() {
        assert_eq!(image_mime(Path::new("C:\\a\\x.PNG")), Some("image/png"));
        assert_eq!(image_mime(Path::new("y.jpeg")), Some("image/jpeg"));
        assert_eq!(image_mime(Path::new("secrets.txt")), None);
        assert_eq!(image_mime(Path::new("noext")), None);
    }

    #[test]
    fn saved_path_is_read_from_the_report_text() {
        let report = "已擷取整個桌面，原尺寸 1×1，存在：C:\\tmp\\a b.png\n用 Read 工具打開。";
        assert_eq!(saved_path(report), Some("C:\\tmp\\a b.png"));
        assert_eq!(saved_path("畫面有變化。已擷取視窗，存在：D:\\x.PNG"), Some("D:\\x.PNG"));
        assert_eq!(saved_path("畫面變化約 2%。\n操作後截圖：E:\\after.png\n操作前截圖：E:\\before.png"), Some("E:\\after.png"));
        assert_eq!(saved_path("逾時，沒有路徑"), None);
        assert_eq!(saved_path("存在：C:\\notes.txt"), None);
    }

    #[test]
    fn page_answers_map_to_allow_session_or_deny() {
        assert_eq!(answer_of("true"), "allow");
        assert_eq!(answer_of("\"session\""), "allow_session");
        assert_eq!(answer_of("false"), "deny");
        assert_eq!(answer_of("null"), "deny");
    }
}
