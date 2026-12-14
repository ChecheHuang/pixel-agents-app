//! 工作列上的提醒（前端見 card-callout.js：卡片旁的對話框出現時一起叫這裡）：
//! - 徽章：小黑工作室的工作列圖示右下角掛小圖示（❓ 有 agent 在問問題、❗ 在等核准、✓ 做完了），沒事就拿掉
//! （主視窗不在前景時的提醒氣泡畫在主視窗裡，不另開視窗：獨立的置頂視窗會蓋到別的軟體；見 card-callout.js）

use tauri::{AppHandle, Manager};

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

/// 帶出主視窗並切到那個 agent（點泡泡、或外部 agent 叫不出它的視窗時）
#[tauri::command]
pub fn attention_show_main(app: AppHandle, agent_id: u32) {
    crate::notify::open_agent(&app, agent_id);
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
