//! 工作列上的提醒（前端見 card-callout.js：卡片旁的對話框出現時一起叫這裡）：
//! - 徽章：小黑工作室的工作列圖示右下角掛小圖示（❓ 有 agent 在問問題、❗ 在等核准、✓ 做完了），沒事就拿掉
//! - 泡泡：主視窗不在前景時，在螢幕右下角（工作列上方）跳一個小對話框，點了帶出主視窗並切到那個 agent；幾秒後自己收起來
//!   （Windows 拿不到工作列按鈕的確切位置，所以放在右下角）

use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::json;
use tauri::{AppHandle, Manager, PhysicalPosition, WebviewUrl, WebviewWindowBuilder};

const BUBBLE_LABEL: &str = "attention";
const BUBBLE_WIDTH: f64 = 340.0;
const BUBBLE_HEIGHT: f64 = 76.0;
// 離螢幕右邊、工作列的距離（實體像素再乘縮放）
const BUBBLE_MARGIN: f64 = 12.0;
const BUBBLE_SHOW_SECONDS: u64 = 8;
// 每跳一次泡泡加一；收起來時只收「自己那一次」的，後來又跳的不會被前一次的計時收掉
static BUBBLE_TURN: AtomicU64 = AtomicU64::new(0);

/// 徽章種類 → 圖示（純計算）
fn badge_bytes(kind: &str) -> Option<&'static [u8]> {
    match kind {
        "question" => Some(include_bytes!("../icons/attention-question.png")),
        "permission" => Some(include_bytes!("../icons/attention-permission.png")),
        "done" => Some(include_bytes!("../icons/attention-done.png")),
        _ => None,
    }
}

/// 工作列圖示的徽章；kind 是 None（或不認得）就拿掉。只有 Windows 有這個功能，其他平台不做事
#[tauri::command]
pub fn attention_badge(app: AppHandle, kind: Option<String>) -> Result<(), String> {
    let Some(window) = app.get_webview_window(crate::MAIN_WINDOW) else {
        return Ok(());
    };
    let icon = match kind.as_deref().and_then(badge_bytes) {
        Some(bytes) => {
            let rgba = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).map_err(|e| e.to_string())?.to_rgba8();
            let (width, height) = rgba.dimensions();
            Some(tauri::image::Image::new_owned(rgba.into_raw(), width, height))
        }
        None => None,
    };
    #[cfg(windows)]
    {
        window.set_overlay_icon(icon).map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    {
        let _ = (window, icon);
        Ok(())
    }
}

/// 泡泡放在主視窗所在螢幕的右下角、工作列上方（實體像素）
fn bubble_position(app: &AppHandle) -> Option<PhysicalPosition<i32>> {
    let window = app.get_webview_window(crate::MAIN_WINDOW)?;
    let monitor = window.current_monitor().ok().flatten().or_else(|| window.primary_monitor().ok().flatten())?;
    let area = monitor.work_area();
    let scale = monitor.scale_factor();
    let x = area.position.x + area.size.width as i32 - ((BUBBLE_WIDTH + BUBBLE_MARGIN) * scale) as i32;
    let y = area.position.y + area.size.height as i32 - ((BUBBLE_HEIGHT + BUBBLE_MARGIN) * scale) as i32;
    Some(PhysicalPosition::new(x, y))
}

fn close_bubble(app: &AppHandle) {
    if let Some(bubble) = app.get_webview_window(BUBBLE_LABEL) {
        let _ = bubble.close();
    }
}

/// 顯示視窗但不啟用它。Tauri 的 show() 會把視窗設成前景，使用者正在別的視窗（VS Code、瀏覽器…）打字時，
/// 打的字會跑進泡泡、原本的輸入也斷掉；`.focused(false)` 只管建立當下，後來的 show() 照樣搶。
/// WS_EX_NOACTIVATE 讓泡泡被點的時候也不啟用（點擊仍然收得到）
fn show_without_activating(window: &tauri::WebviewWindow) {
    #[cfg(windows)]
    {
        use windows::Win32::{
            Foundation::HWND,
            UI::WindowsAndMessaging::{GetWindowLongPtrW, SetWindowLongPtrW, ShowWindow, GWL_EXSTYLE, SW_SHOWNOACTIVATE, WS_EX_NOACTIVATE},
        };
        let Ok(raw) = window.hwnd() else { return };
        let hwnd = HWND(raw.0 as *mut core::ffi::c_void);
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | WS_EX_NOACTIVATE.0 as isize);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
    }
    #[cfg(not(windows))]
    let _ = window.show();
}

/// 跳泡泡（主視窗在前景時不跳：使用者正看著，卡片旁就有對話框了）。已經有泡泡就換成新的內容。
/// 要用 async：同步指令跑在主執行緒，在裡面建視窗在 Windows 會卡死
#[tauri::command]
pub async fn attention_bubble(app: AppHandle, agent_id: u32, name: String, message: String) -> Result<(), String> {
    let is_focused = app.get_webview_window(crate::MAIN_WINDOW).and_then(|window| window.is_focused().ok()).unwrap_or(false);
    if is_focused {
        return Ok(());
    }
    let content = json!({ "agentId": agent_id, "name": name, "message": message });
    let bubble = match app.get_webview_window(BUBBLE_LABEL) {
        Some(bubble) => bubble,
        None => WebviewWindowBuilder::new(&app, BUBBLE_LABEL, WebviewUrl::App("attention-bubble.html".into()))
            .title("小黑工作室")
            .inner_size(BUBBLE_WIDTH, BUBBLE_HEIGHT)
            .decorations(false)
            .resizable(false)
            .always_on_top(true)
            .skip_taskbar(true)
            // 跳出來不搶焦點：使用者可能正在打字
            .focused(false)
            .visible(false)
            .initialization_script(&format!("window.__PA_BUBBLE={content};"))
            .build()
            .map_err(|e| format!("開提醒泡泡失敗：{e}"))?,
    };
    if let Some(position) = bubble_position(&app) {
        let _ = bubble.set_position(position);
    }
    let _ = bubble.eval(format!("window.__paBubble?.({content})"));
    show_without_activating(&bubble);
    let turn = BUBBLE_TURN.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(BUBBLE_SHOW_SECONDS));
        if BUBBLE_TURN.load(Ordering::SeqCst) == turn {
            close_bubble(&app);
        }
    });
    Ok(())
}

/// 點泡泡：泡泡收起來，交給主視窗決定怎麼開（card-callout.js 的 __paAttentionOpen：
/// 外部 agent 叫出它所在的視窗（VS Code、終端機），小程式自己開的帶出主視窗並切過去）
#[tauri::command]
pub async fn attention_open(app: AppHandle, agent_id: u32) {
    close_bubble(&app);
    let script = format!("window.__paAttentionOpen?.({agent_id})");
    match app.get_webview_window(crate::MAIN_WINDOW) {
        Some(main) => {
            let _ = main.eval(script);
        }
        None => crate::notify::open_agent(&app, agent_id),
    }
}

/// 帶出主視窗並切到那個 agent（點泡泡、或外部 agent 叫不出它的視窗時）
#[tauri::command]
pub fn attention_show_main(app: AppHandle, agent_id: u32) {
    crate::notify::open_agent(&app, agent_id);
}

/// 泡泡上的 ✕
#[tauri::command]
pub async fn attention_close(app: AppHandle) {
    close_bubble(&app);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn badge_kinds() {
        assert!(badge_bytes("question").is_some());
        assert!(badge_bytes("permission").is_some());
        assert!(badge_bytes("done").is_some());
        assert!(badge_bytes("feedback").is_none());
    }
}
