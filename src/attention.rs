//! 工作列上的提醒（前端見 card-callout.js：卡片旁的對話框出現時一起叫這裡）：
//! - 徽章：工坊的工作列圖示右下角掛小圖示（❓ 有 agent 在問問題、❗ 在等核准、✓ 做完了），沒事就拿掉
//! - 泡泡（Windows）：主視窗不在前景時，在螢幕右下角（工作列上方）跳一個小視窗，點了切到那個 agent；幾秒後自己收起來。
//!   曾經改成畫在主視窗裡（怕置頂視窗蓋到別的軟體），但工坊被別的視窗蓋住時就看不到了，2026-12-29 改回來；
//!   設定的「螢幕右下角跳提醒泡泡」可以關。泡泡視窗只在顯示的那幾秒存在，收起來就整個關掉，不常駐。
//!   Mac 與主視窗在前景時仍畫在主視窗裡（card-callout.js）

use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::json;
use tauri::{AppHandle, Manager, PhysicalPosition, WebviewUrl, WebviewWindowBuilder};

const BUBBLE_LABEL: &str = "attention";
const BUBBLE_WIDTH: f64 = 340.0;
const BUBBLE_HEIGHT: f64 = 96.0;
// 離螢幕右邊、工作列的距離（邏輯像素，算位置時乘縮放）
const BUBBLE_MARGIN: f64 = 12.0;
const BUBBLE_SHOW_SECONDS: u64 = 8;
// 每跳一次泡泡加一；收起來時只收「自己那一次」的，後來又跳的不會被前一次的計時收掉
static BUBBLE_TURN: AtomicU64 = AtomicU64::new(0);
/// 「找現有的泡泡，沒有就開一個」一次只讓一個做。好幾個 agent 同時要跳（畫面回來時累積的一起跳）的話，
/// 每個都會以為還沒有泡泡而各開一個同名視窗，Tauri 只記得最後一個，其他的 ✕ 與計時都關不掉、一直卡在螢幕上
static BUBBLE_OPENING: tauri::async_runtime::Mutex<()> = tauri::async_runtime::Mutex::const_new(());

/// 徽章種類 → 圖示（純計算）
#[cfg_attr(not(windows), allow(dead_code))]
fn badge_bytes(kind: &str) -> Option<&'static [u8]> {
    match kind {
        "question" => Some(include_bytes!("../icons/attention-question.png")),
        "permission" => Some(include_bytes!("../icons/attention-permission.png")),
        "done" => Some(include_bytes!("../icons/attention-done.png")),
        _ => None,
    }
}

/// Dock 圖示的徽章文字（純計算）。macOS 的 Dock 只能掛文字，沒辦法像 Windows 掛圖示，所以用 ? ! ✓ 對應三種狀態
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn badge_label(kind: &str) -> Option<&'static str> {
    match kind {
        "question" => Some("?"),
        "permission" => Some("!"),
        "done" => Some("✓"),
        _ => None,
    }
}


/// 工作列／Dock 圖示的徽章；kind 是 None（或不認得）就拿掉。Windows 掛小圖示，macOS 掛文字，其他平台不做事。
/// 視窗標題只由 window-title.js 寫（名字＋提示），這裡不碰：兩邊都寫的話會互相蓋掉。tip 參數只是為了讓前端呼叫時不必改
#[tauri::command]
pub async fn attention_badge(app: AppHandle, kind: Option<String>, tip: Option<String>) -> Result<(), String> {
    let Some(window) = app.get_window(crate::MAIN_WINDOW) else {
        return Ok(());
    };
    let _ = tip;
    #[cfg(windows)]
    {
        let icon = match kind.as_deref().and_then(badge_bytes) {
            Some(bytes) => {
                let rgba = image::load_from_memory_with_format(bytes, image::ImageFormat::Png).map_err(|e| e.to_string())?.to_rgba8();
                let (width, height) = rgba.dimensions();
                Some(tauri::image::Image::new_owned(rgba.into_raw(), width, height))
            }
            None => None,
        };
        window.set_overlay_icon(icon).map_err(|e| e.to_string())
    }
    #[cfg(target_os = "macos")]
    {
        window.set_badge_label(kind.as_deref().and_then(badge_label).map(str::to_string)).map_err(|e| e.to_string())
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = (window, kind);
        Ok(())
    }
}

/// 泡泡的左上角（純計算）：工作區（螢幕扣掉工作列）的右下角往內留邊，單位是實體像素
fn bubble_corner(area: WorkArea, scale: f64) -> (i32, i32) {
    let x = area.x + area.width as i32 - ((BUBBLE_WIDTH + BUBBLE_MARGIN) * scale) as i32;
    let y = area.y + area.height as i32 - ((BUBBLE_HEIGHT + BUBBLE_MARGIN) * scale) as i32;
    (x, y)
}

struct WorkArea {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

/// 泡泡放在主視窗所在螢幕的右下角、工作列上方
fn bubble_position(app: &AppHandle) -> Option<PhysicalPosition<i32>> {
    let window = app.get_window(crate::MAIN_WINDOW)?;
    let monitor = window.current_monitor().ok().flatten().or_else(|| window.primary_monitor().ok().flatten())?;
    let area = monitor.work_area();
    let (x, y) = bubble_corner(WorkArea { x: area.position.x, y: area.position.y, width: area.size.width, height: area.size.height }, monitor.scale_factor());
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
        let hwnd = HWND(raw.0);
        unsafe {
            let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style | WS_EX_NOACTIVATE.0 as isize);
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
    }
    #[cfg(not(windows))]
    let _ = window.show();
}

/// 跳泡泡。回傳有沒有跳：主視窗在前景時不跳（回 false），前端改畫在主視窗裡。已經有泡泡就換成新的內容。
/// 要用 async：同步指令跑在主執行緒，在裡面建視窗在 Windows 會卡死
#[tauri::command]
pub async fn attention_bubble(app: AppHandle, agent_id: u32, name: String, message: String, detail: String) -> Result<bool, String> {
    // 主視窗裡有瀏覽器的子 webview 時 get_webview_window 找不到，所以主視窗用 get_window／get_webview
    let is_focused = app.get_window(crate::MAIN_WINDOW).and_then(|window| window.is_focused().ok()).unwrap_or(false);
    if is_focused {
        return Ok(false);
    }
    let content = json!({ "agentId": agent_id, "name": name, "message": message, "detail": detail });
    let _opening = BUBBLE_OPENING.lock().await;
    let bubble = match app.get_webview_window(BUBBLE_LABEL) {
        Some(bubble) => bubble,
        None => {
            let builder = WebviewWindowBuilder::new(&app, BUBBLE_LABEL, WebviewUrl::App("attention-bubble.html".into()))
                .title("工坊")
                .inner_size(BUBBLE_WIDTH, BUBBLE_HEIGHT)
                .decorations(false)
                .resizable(false)
                .always_on_top(true)
                .skip_taskbar(true)
                // 跳出來不搶焦點：使用者可能正在打字
                .focused(false)
                .visible(false)
                .initialization_script(format!("window.__PA_BUBBLE={content};"));
            // 同一個資料夾的 webview 參數要一樣，不然建不起來（開發版帶除錯埠時；同 browser.rs）
            #[cfg(windows)]
            let builder = match crate::dev_cdp::browser_args() {
                Some(args) => builder.additional_browser_args(&args),
                None => builder,
            };
            builder.build().map_err(|e| format!("開提醒泡泡失敗：{e}"))?
        }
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
    Ok(true)
}

/// 泡泡還開著時補上細節（做完了的回覆開頭、問題文字：跳出來的當下通常還沒讀到）；不延長顯示時間
#[tauri::command]
pub async fn attention_bubble_detail(app: AppHandle, agent_id: u32, detail: String) {
    if let Some(bubble) = app.get_webview_window(BUBBLE_LABEL) {
        let _ = bubble.eval(format!("window.__paBubbleDetail?.({})", json!({ "agentId": agent_id, "detail": detail })));
    }
}

/// 點泡泡：泡泡收起來，交給主視窗決定怎麼開（card-callout.js 的 __paAttentionOpen：
/// 外部 agent 叫出它所在的視窗（VS Code、終端機），工坊自己開的帶出主視窗並切過去）
#[tauri::command]
pub async fn attention_open(app: AppHandle, agent_id: u32) {
    close_bubble(&app);
    let script = format!("window.__paAttentionOpen?.({agent_id})");
    match app.get_webview(crate::MAIN_WINDOW) {
        Some(main) => {
            let _ = main.eval(script);
        }
        None => crate::notify::open_agent(&app, agent_id),
    }
}

/// 泡泡上的 ✕
#[tauri::command]
pub async fn attention_close(app: AppHandle) {
    close_bubble(&app);
}

/// 帶出主視窗並切到那個 agent（點泡泡、或外部 agent 叫不出它的視窗時）
#[tauri::command]
pub async fn attention_show_main(app: AppHandle, agent_id: u32) {
    crate::notify::open_agent(&app, agent_id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bubble_sits_inside_the_bottom_right_of_the_work_area() {
        // 1920x1040 的工作區（工作列在下面）、縮放 1：右邊與下面各留 12
        assert_eq!(bubble_corner(WorkArea { x: 0, y: 0, width: 1920, height: 1040 }, 1.0), (1920 - 352, 1040 - 108));
        // 第二個螢幕在左邊（x 是負的）、縮放 1.5
        assert_eq!(bubble_corner(WorkArea { x: -2560, y: 0, width: 2560, height: 1400 }, 1.5), (-2560 + 2560 - 528, 1400 - 162));
    }

    #[test]
    fn badge_kinds() {
        assert!(badge_bytes("question").is_some());
        assert!(badge_bytes("permission").is_some());
        assert!(badge_bytes("done").is_some());
        assert!(badge_bytes("feedback").is_none());
    }

    #[test]
    fn dock_badge_labels() {
        assert_eq!(badge_label("question"), Some("?"));
        assert_eq!(badge_label("permission"), Some("!"));
        assert_eq!(badge_label("done"), Some("✓"));
        assert_eq!(badge_label("feedback"), None);
    }
}
