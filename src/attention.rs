//! 工作列上的提醒（前端見 card-callout.js：卡片旁的對話框出現時一起叫這裡）：
//! - 徽章：小黑工作室的工作列圖示右下角掛小圖示（❓ 有 agent 在問問題、❗ 在等核准、✓ 做完了），沒事就拿掉
//! （主視窗不在前景時的提醒氣泡畫在主視窗裡，不另開視窗：獨立的置頂視窗會蓋到別的軟體；見 card-callout.js）

use tauri::{AppHandle, Manager};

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

/// 視窗標題（純計算）：有提示就接在原本標題後面。滑到工作列圖示上顯示的縮圖標題就是它，不用點進去就看得到誰在等你
fn title_with_tip(base: &str, tip: Option<&str>) -> String {
    match tip.map(str::trim).filter(|tip| !tip.is_empty()) {
        Some(tip) => format!("{base} · {tip}"),
        None => base.to_owned(),
    }
}

/// 工作列／Dock 圖示的徽章；kind 是 None（或不認得）就拿掉。Windows 掛小圖示，macOS 掛文字，其他平台不做事。
/// tip 有字時一併接在視窗標題後面（滑過工作列圖示會看到），None 就恢復原本標題
#[tauri::command]
pub fn attention_badge(app: AppHandle, kind: Option<String>, tip: Option<String>) -> Result<(), String> {
    let Some(window) = app.get_webview_window(crate::MAIN_WINDOW) else {
        return Ok(());
    };
    window.set_title(&title_with_tip(crate::MAIN_WINDOW_TITLE, tip.as_deref())).map_err(|e| e.to_string())?;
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

/// 帶出主視窗並切到那個 agent（點泡泡、或外部 agent 叫不出它的視窗時）
#[tauri::command]
pub fn attention_show_main(app: AppHandle, agent_id: u32) {
    crate::notify::open_agent(&app, agent_id);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tip_is_appended_to_the_title() {
        assert_eq!(title_with_tip("小黑工作室", Some("❓ Agent 14 在問你")), "小黑工作室 · ❓ Agent 14 在問你");
        assert_eq!(title_with_tip("小黑工作室", Some("  ")), "小黑工作室");
        assert_eq!(title_with_tip("小黑工作室", None), "小黑工作室");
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
