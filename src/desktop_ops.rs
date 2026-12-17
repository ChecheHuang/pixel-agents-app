//! Claude Desktop 指揮 session 時，MCP（pixel-agents-mcp）要小程式幫忙的事，都走瀏覽器控制埠（見 browser.rs）：
//! - confirm：開新 agent、對 agent 送字這類會動手的操作，先在工坊跳確認，使用者按「允許」才做；
//!   設定開了「也發系統通知」時同時發一則帶按鈕的通知（Windows），按哪一邊都是答同一個請求
//! - desktop_log：在 Claude Desktop 對話裡核准的操作，也記進工坊的遙控紀錄
//! - projects：目前「+」選單裡的專案資料夾（開新 agent 要選哪一個）
//! - name_agent：新開的 agent 取名
//! - phone_camera_snapshot：從主畫面正在顯示的手機即時取景擷取一張，存成圖片（沒有取景就回說明）
//! - desktop_windows／desktop_screenshot：桌面視窗清單與截圖（desktop_capture.rs，只讀）
//! - desktop_input：帶到前景、點擊、打字、按鍵（desktop_input.rs）；desktop_watch：等畫面變化或文字出現（desktop_watch.rs）
//! - link_agents：agent 之間送了訊息或交接，記一筆讓卡片顯示來源與去向（頁面的名字只存在頁面裡）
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
const QUERY_TIMEOUT: Duration = Duration::from_secs(10);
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
    let request = json!({ "id": id, "title": title, "detail": detail, "grantLabel": grant_label, "timeoutMs": (timeout_secs - 2) * 1000 });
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

pub fn handle(app: &AppHandle, op: &str, args: &Value) -> Result<String, String> {
    match op {
        "confirm" => confirm(app, args),
        "desktop_log" => {
            let entry = json!({
                "title": clipped(text_arg(args, "title")?, MAX_TEXT_CHARS),
                "detail": clipped(text_arg(args, "detail")?, MAX_TEXT_CHARS),
                "isAllowed": text_arg(args, "answer")? == "allow",
                "place": "desktop",
            });
            run_in_main(app, &format!("return window.__paDesktop.log({entry});"), QUERY_TIMEOUT).map(|_| "ok".to_string())
        }
        "projects" => run_in_main(app, "return window.__paDesktop.projects();", QUERY_TIMEOUT),
        "phone_camera_snapshot" => crate::lan::camera_snapshot(app),
        // 桌面視窗清單與截圖（只讀；MCP 那邊已經請使用者確認過）
        "desktop_windows" => crate::desktop_capture::windows_list(),
        "desktop_screenshot" => crate::desktop_capture::screenshot(args),
        // 動手與長時間監看：MCP 那邊已經把整批步驟或監看條件給使用者確認過
        "desktop_input" => crate::desktop_input::run(args),
        "desktop_watch" => crate::desktop_watch::run(args),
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

/// 設定面板：Claude Desktop 的確認要出現在哪裡
#[tauri::command]
pub fn desktop_confirm_settings() -> Value {
    let settings = mcp_bridge::read_desktop_confirm();
    json!({ "notify": settings.notify, "inDesktop": settings.in_desktop, "skipReadOnly": settings.skip_read_only })
}

#[tauri::command]
pub fn set_desktop_confirm_settings(notify: bool, in_desktop: bool, skip_read_only: bool) -> Result<(), String> {
    mcp_bridge::write_desktop_confirm(DesktopConfirm { notify, in_desktop, skip_read_only })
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
    terminal::send_text(to, &text)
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
    use super::answer_of;

    #[test]
    fn page_answers_map_to_allow_session_or_deny() {
        assert_eq!(answer_of("true"), "allow");
        assert_eq!(answer_of("\"session\""), "allow_session");
        assert_eq!(answer_of("false"), "deny");
        assert_eq!(answer_of("null"), "deny");
    }
}
