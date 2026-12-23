//! 工坊不在前景時，請 WebView2 降低記憶體用量（把用不到的記憶體還給系統）；回到前景就恢復。
//! 使用者整天開著工坊、大部分時間在別的視窗工作，所以背景時的記憶體比切回來那一下的快慢重要。
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use tauri::{AppHandle, Manager, Window, WindowEvent};

/// 離開前景多久才降：短暫切去別的視窗又切回來時不要來回調整（降低後切回來，畫面要重新把記憶體讀回來）
const BACKGROUND_DELAY: Duration = Duration::from_secs(60);

/// 焦點每變一次就加一：延遲結束時數字沒變，才代表這段時間都沒回到前景
static FOCUS_CHANGES: AtomicU64 = AtomicU64::new(0);
/// 目前是不是已經降低了：一樣的設定不重複送給每個 webview
static IS_LOWERED: AtomicBool = AtomicBool::new(false);

/// 掛在 `tauri::Builder::on_window_event`：任何一個工坊視窗的焦點變化都會進來
pub fn on_window_event(window: &Window, event: &WindowEvent) {
    let WindowEvent::Focused(is_focused) = event else {
        return;
    };
    let app = window.app_handle();
    FOCUS_CHANGES.fetch_add(1, Ordering::SeqCst);
    if *is_focused {
        return restore(app);
    }
    lower_if_left_in_background(app);
}

/// 啟動時就不在前景（例如開機自動啟動）不會有焦點事件，要自己排一次
pub fn lower_if_left_in_background(app: &AppHandle) {
    let app = app.clone();
    let scheduled_at = FOCUS_CHANGES.load(Ordering::SeqCst);
    tauri::async_runtime::spawn(async move {
        tokio::time::sleep(BACKGROUND_DELAY).await;
        let has_focus_changed = FOCUS_CHANGES.load(Ordering::SeqCst) != scheduled_at;
        // 點進內嵌的網頁時視窗也可能收到「失去焦點」，所以再問一次系統：前景視窗是不是我們的
        if has_focus_changed || platform::is_app_in_foreground() {
            return;
        }
        if !IS_LOWERED.swap(true, Ordering::SeqCst) {
            set_level(&app, Level::Low);
        }
    });
}

fn restore(app: &AppHandle) {
    if IS_LOWERED.swap(false, Ordering::SeqCst) {
        set_level(app, Level::Normal);
    }
}

#[derive(Clone, Copy)]
enum Level {
    Normal,
    Low,
}

fn set_level(app: &AppHandle, level: Level) {
    app.webviews().values().for_each(|webview| platform::set_level(webview, level));
}

#[cfg(windows)]
mod platform {
    use tauri::{Webview, Wry};
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2_19, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    };
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId, IsIconic};
    use windows_core::Interface;

    use super::Level;

    pub fn set_level(webview: &Webview<Wry>, level: Level) {
        let target = match level {
            Level::Normal => COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
            Level::Low => COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
        };
        // 失敗（舊版 WebView2 沒有這個介面、webview 正在關閉）就維持原狀：這只是省記憶體的提示，不影響功能
        let _ = webview.with_webview(move |platform| unsafe {
            let Ok(core) = platform.controller().CoreWebView2() else {
                return;
            };
            let Ok(core) = core.cast::<ICoreWebView2_19>() else {
                return;
            };
            let _ = core.SetMemoryUsageTargetLevel(target);
        });
    }

    pub fn is_app_in_foreground() -> bool {
        let foreground = unsafe { GetForegroundWindow() };
        let mut process_id = 0u32;
        unsafe { GetWindowThreadProcessId(foreground, Some(&mut process_id)) };
        // 縮到最小的視窗，系統仍可能回報它是前景視窗（縮小後沒有別的視窗接手時），但使用者看不到它：
        // 少了這個判斷，把工坊縮到最小就永遠不會降記憶體（實測：縮小 75 秒後仍是 494 MB）
        let is_minimized = unsafe { IsIconic(foreground) }.as_bool();
        process_id == std::process::id() && !is_minimized
    }
}

#[cfg(not(windows))]
mod platform {
    use tauri::{Webview, Wry};

    use super::Level;

    // WKWebView 沒有對應的設定；macOS 自己會壓縮背景程式的記憶體
    pub fn set_level(_webview: &Webview<Wry>, _level: Level) {}

    pub fn is_app_in_foreground() -> bool {
        false
    }
}
