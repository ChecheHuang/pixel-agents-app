//! agent 在等使用者回應時的系統通知（前端 src/notify.js 判斷何時通知，這裡負責真的發出去）。
//! - Windows：直接用 tauri-winrt-notification，才拿得到「點通知」的回呼，點了把視窗帶到最前面並叫頁面切到該 agent
//! - macOS：mac_notice.rs，一樣點了就切到該 agent；沒有按鈕，Claude Desktop 的確認點了只帶出視窗
//! - 其他平台回傳「不支援點擊」，由前端改成「視窗取得焦點時切到最近一則通知的 agent」

#[cfg(windows)]
use std::sync::OnceLock;

use tauri::{AppHandle, Manager, UserAttentionType};

/// 要發出的通知；兩個以上的值用具名欄位，避免 title、body 插反
struct Notice<'a> {
    agent_id: u32,
    title: &'a str,
    body: &'a str,
}

/// 沒有對應的 agent（例如 Claude Desktop 的確認通知）：點了只帶出視窗
const NO_AGENT: u32 = u32::MAX;

/// Claude Desktop 確認的通知；id 對到頁面上那一個確認視窗，按鈕的答案不會答到別的請求
pub struct ConfirmNotice<'a> {
    pub id: u64,
    pub title: &'a str,
    pub body: &'a str,
}

struct ConfirmAnswer {
    id: u64,
    is_allowed: bool,
}

/// 通知按鈕的 action（"allow:3"、"deny:3"）→（請求 id, 是否允許）
fn confirm_answer_of(action: &str) -> Option<(u64, bool)> {
    let (verb, id) = action.split_once(':')?;
    let is_allowed = match verb {
        "allow" => true,
        "deny" => false,
        _ => return None,
    };
    Some((id.parse().ok()?, is_allowed))
}

/// 按鈕的答案交給頁面的確認視窗（desktop-ops.js），跟在視窗裡按是同一條路
#[cfg_attr(not(windows), allow(dead_code))]
fn answer_confirm(app: &AppHandle, ConfirmAnswer { id, is_allowed }: ConfirmAnswer) {
    // 視窗裡有瀏覽器的子 webview 時 get_webview_window 找不到，所以要用 get_webview／get_window
    let Some(window) = app.get_webview(crate::MAIN_WINDOW) else {
        return;
    };
    let script = format!("window.__paDesktop?.answer({{ id: {id}, isAllowed: {is_allowed} }})");
    if let Err(e) = window.eval(script) {
        eprintln!("通知按鈕的答案送不到頁面：{e}");
    }
}

/// 發確認通知（只在主視窗不在前面時；使用者正看著工坊就不用再跳）
pub fn notify_confirm(app: &AppHandle, request: &ConfirmNotice) {
    let is_focused = app.get_window(crate::MAIN_WINDOW).and_then(|window| window.is_focused().ok()).unwrap_or(false);
    if is_focused {
        return;
    }
    if let Err(e) = platform::show_confirm(app, request) {
        eprintln!("Claude Desktop 確認通知失敗：{e}");
    }
}

/// 通知的點擊回到頁面：把視窗帶到最前面，再叫前端（notify.js 掛的 activateAgent）切到該 agent
pub(crate) fn open_agent(app: &AppHandle, agent_id: u32) {
    let Some(window) = app.get_window(crate::MAIN_WINDOW) else {
        return;
    };
    // 最小化時要先還原才有辦法取得焦點
    let results = [window.unminimize(), window.show(), window.set_focus()];
    results
        .into_iter()
        .filter_map(Result::err)
        .for_each(|e| eprintln!("通知點擊後帶出視窗失敗：{e}"));
    if agent_id == NO_AGENT {
        return;
    }
    let script = format!("window.__pixelAgentsApp?.activateAgent?.({agent_id})");
    let Some(webview) = app.get_webview(crate::MAIN_WINDOW) else {
        return;
    };
    if let Err(e) = webview.eval(script) {
        eprintln!("通知點擊後切換 agent 失敗：{e}");
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use tauri_winrt_notification::Toast;
    use windows_registry::CURRENT_USER;

    pub const IS_CLICK_SUPPORTED: bool = true;

    /// 沒安裝成套件的程式要自己在登錄檔登記 AUMID，通知才會顯示自己的名稱與圖示（否則掛成 PowerShell）
    const APP_USER_MODEL_ID: &str = "local.pixel-agents.app";
    const APP_DISPLAY_NAME: &str = "工坊";
    const ICON_FILE: &str = "notify-icon.png";
    const ICON_BYTES: &[u8] = include_bytes!("../icons/128x128.png");

    fn register_app_id(app: &AppHandle) -> Result<(), String> {
        let icon_dir = app.path().app_local_data_dir().map_err(|e| e.to_string())?;
        std::fs::create_dir_all(&icon_dir).map_err(|e| format!("建立通知圖示資料夾失敗：{e}"))?;
        let icon_path = icon_dir.join(ICON_FILE);
        std::fs::write(&icon_path, ICON_BYTES).map_err(|e| format!("寫入通知圖示失敗：{e}"))?;
        let key = CURRENT_USER
            .create(format!(r"SOFTWARE\Classes\AppUserModelId\{APP_USER_MODEL_ID}"))
            .map_err(|e| format!("登記通知名稱失敗：{e}"))?;
        key.set_string("DisplayName", APP_DISPLAY_NAME)
            .and_then(|_| key.set_string("IconUri", &icon_path.to_string_lossy()))
            .map_err(|e| format!("登記通知名稱失敗：{e}"))
    }

    pub fn show(app: &AppHandle, notice: &Notice) -> Result<(), String> {
        // 每次啟動只登記一次；失敗的原因要留著，之後每次通知都回報同一個錯
        static REGISTERED: OnceLock<Result<(), String>> = OnceLock::new();
        REGISTERED.get_or_init(|| register_app_id(app)).clone()?;

        let app = app.clone();
        let agent_id = notice.agent_id;
        Toast::new(APP_USER_MODEL_ID)
            .title(notice.title)
            .text1(notice.body)
            .on_activated(move |_| {
                open_agent(&app, agent_id);
                Ok(())
            })
            .show()
            .map_err(|e| format!("顯示通知失敗：{e}"))
    }

    /// 帶「允許／拒絕」按鈕的通知（Claude Desktop 的確認）；按鈕的答案交給頁面上同一個確認視窗（answer_confirm）
    pub fn show_confirm(app: &AppHandle, request: &ConfirmNotice) -> Result<(), String> {
        static REGISTERED: OnceLock<Result<(), String>> = OnceLock::new();
        REGISTERED.get_or_init(|| register_app_id(app)).clone()?;

        let app = app.clone();
        let id = request.id;
        Toast::new(APP_USER_MODEL_ID)
            .title(request.title)
            .text1(request.body)
            .add_button("允許", &format!("allow:{id}"))
            .add_button("拒絕", &format!("deny:{id}"))
            .on_activated(move |action| {
                match action.as_deref().and_then(confirm_answer_of) {
                    Some((answered, is_allowed)) if answered == id => answer_confirm(&app, ConfirmAnswer { id, is_allowed }),
                    // 點通知本身（不是按鈕）：帶出視窗，在工坊裡決定
                    _ => open_agent(&app, NO_AGENT),
                }
                Ok(())
            })
            .show()
            .map_err(|e| format!("顯示通知失敗：{e}"))
    }
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use crate::mac_notice::{self, MacNotice};

    pub const IS_CLICK_SUPPORTED: bool = true;

    pub fn show(app: &AppHandle, notice: &Notice) -> Result<(), String> {
        let request = MacNotice { target: notice.agent_id, title: notice.title.to_owned(), body: notice.body.to_owned() };
        let for_click = app.clone();
        // 不等主執行緒做完：呼叫端可能就在主執行緒上，等它會卡死
        app.run_on_main_thread(move || {
            if let Err(error) = mac_notice::show(&request, move |agent_id| open_agent(&for_click, agent_id)) {
                eprintln!("顯示通知失敗：{error}");
            }
        })
        .map_err(|e| format!("顯示通知失敗：{e}"))
    }

    /// macOS 的通知沒辦法加按鈕回應，只提醒使用者回工坊確認
    pub fn show_confirm(app: &AppHandle, request: &ConfirmNotice) -> Result<(), String> {
        show(app, &Notice { agent_id: NO_AGENT, title: request.title, body: request.body })
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod platform {
    use super::*;

    pub const IS_CLICK_SUPPORTED: bool = false;

    pub fn show(_app: &AppHandle, _notice: &Notice) -> Result<(), String> {
        Err("這個平台沒有支援系統通知".into())
    }

    pub fn show_confirm(_app: &AppHandle, _request: &ConfirmNotice) -> Result<(), String> {
        Err("這個平台沒有支援系統通知".into())
    }
}

/// 發出通知並讓工作列／Dock 圖示提醒。回傳「點通知會不會由原生端切換 agent」：
/// false 時前端要自己在視窗取得焦點時切換
#[tauri::command]
pub async fn notify_agent(app: AppHandle, agent_id: u32, title: String, body: String) -> Result<bool, String> {
    platform::show(&app, &Notice { agent_id, title: &title, body: &body })?;
    // 圖示提醒失敗不影響通知本身，但要看得到原因
    if let Some(window) = app.get_window(crate::MAIN_WINDOW) {
        if let Err(e) = window.request_user_attention(Some(UserAttentionType::Informational)) {
            eprintln!("工作列圖示提醒失敗：{e}");
        }
    }
    Ok(platform::IS_CLICK_SUPPORTED)
}

#[cfg(test)]
mod confirm_tests {
    use super::*;

    #[test]
    fn button_actions_carry_the_request_id() {
        assert_eq!(confirm_answer_of("allow:7"), Some((7, true)));
        assert_eq!(confirm_answer_of("deny:12"), Some((12, false)));
        assert_eq!(confirm_answer_of("allow:x"), None);
        assert_eq!(confirm_answer_of("open"), None);
    }
}
