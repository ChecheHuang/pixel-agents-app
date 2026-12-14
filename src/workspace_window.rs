//! 工作區彈出成獨立視窗：同一支程式裡另開一個視窗，載入同一套介面、連到同一個 pixel-agents server。
//! - session 的工作區（label `ws-<agentId>`，前端見 page-view.js 的 __PA_WS）：只顯示那個 session 的工作區（頁面＋瀏覽器），
//!   「送給 Claude」一樣貼進那個 agent 的終端機（新視窗也有它的終端機，藏在工作區底下）。
//! - 首頁的工作區（label `ws-home`，前端見 workspace-home.js 的 __PA_WS_HOME）：頁面清單＋預覽、首頁用的共用瀏覽器。
//! 放在裡面的瀏覽器由 browser.rs 的 WS_HOSTS 記著。關掉視窗＝放回主視窗。
//!
//! 只載入工作區用得到的腳本：通知、收件匣、MCP 橋接、Claude Desktop 操作這類「整個程式只該有一份」的不載，免得重複通知或重複動作。

use serde_json::{json, Value};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

const PREFIX: &str = "ws-";
const HOME_LABEL: &str = "ws-home";
const WIDTH: f64 = 1200.0;
const HEIGHT: f64 = 860.0;

/// 兩種工作區視窗都要的腳本（順序同主視窗：agent-info 最先，ui-kit 在功能腳本之前）
const BASE_SCRIPTS: &[&str] = &[
    include_str!("ticker.js"),
    include_str!("agent-info.js"),
    include_str!("theme.js"),
    include_str!("ui-kit.js"),
    include_str!("scrollbar.js"),
    include_str!("zh-tw.js"),
    include_str!("annotator.js"),
    include_str!("browser-select.js"),
    include_str!("browser.js"),
    include_str!("git-calc.js"),
    // 右鍵選單（樣式平常由 git.js 套上，這兩種視窗沒有 Git 面板，改由 page-view.js／workspace-home.js 補）
    include_str!("git-menu.js"),
    include_str!("page-bridge.js"),
    include_str!("share-panel.js"),
    include_str!("page-links.js"),
    include_str!("voice-field.js"),
    include_str!("page-zoom.js"),
];
/// session 的工作區多載 page-view.js（終端機右邊那一塊）
const SESSION_SCRIPTS: &[&str] = &[include_str!("page-view.js")];
/// 首頁的工作區多載 workspace-home.js；不載 page-view.js（它在沒有 __PA_WS 的視窗會當成主視窗，回報 session、收瀏覽器）
const HOME_SCRIPTS: &[&str] = &[include_str!("workspace-home.js")];

pub fn label_of(agent: u64) -> String {
    format!("{PREFIX}{agent}")
}

/// ws-<agent> → agent；不是 session 的工作區視窗回 None
pub fn agent_of(label: &str) -> Option<u64> {
    label.strip_prefix(PREFIX)?.parse().ok()
}

/// 是不是工作區視窗（session 的或首頁的）
pub fn is_workspace(label: &str) -> bool {
    label.starts_with(PREFIX)
}

fn eval_main(app: &AppHandle, script: String) {
    if let Some(main) = app.get_webview(crate::MAIN_WINDOW) {
        let _ = main.eval(script);
    }
}

/// 已經開著就叫到前面，回 true
fn focus_existing(app: &AppHandle, label: &str) -> bool {
    let Some(window) = app.get_webview_window(label) else { return false };
    let _ = window.unminimize();
    let _ = window.set_focus();
    true
}

/// 開一個工作區視窗：init 是最先跑的那段（帶這個視窗要顯示什麼），closed 是關掉時要主視窗跑的
fn open_window(app: &AppHandle, label: String, title: String, init: String, scripts: &[&str], closed: String) -> Result<(), String> {
    let url = crate::office_url()?;
    let theme = format!("window.__PA_THEME={};", serde_json::to_string(crate::saved_theme()).unwrap_or_default());
    let builder = WebviewWindowBuilder::new(app, &label, WebviewUrl::External(url))
        .title(title)
        .inner_size(WIDTH, HEIGHT)
        // 跟主視窗一樣：只能停在 app 自己的頁面
        .on_navigation(crate::is_app_navigation)
        .initialization_script(&init)
        .initialization_script(&theme);
    let builder = BASE_SCRIPTS.iter().chain(scripts).fold(builder, |builder, script| builder.initialization_script(*script));
    let window = builder.build().map_err(|e| format!("開視窗失敗：{e}"))?;
    #[cfg(not(target_os = "macos"))]
    let _ = window.remove_menu();
    let for_events = app.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::Destroyed = event {
            crate::browser::release_workspace(&for_events, &label);
            eval_main(&for_events, closed.clone());
        }
    });
    Ok(())
}

/// 主視窗工作區的「↗」：把這個 session 的工作區開在獨立視窗；已經開著就叫到前面。
/// seed 是主視窗當下的狀態（開著的頁面分頁、目前分頁、模式、綁的瀏覽器、名字），新視窗從這裡接著用
#[tauri::command]
pub async fn workspace_popout(app: AppHandle, agent: u64, seed: Value) -> Result<(), String> {
    if focus_existing(&app, &label_of(agent)) {
        return Ok(());
    }
    let name = seed.get("name").and_then(Value::as_str).filter(|name| !name.is_empty()).unwrap_or("工作區").to_string();
    let init = format!("window.__PA_WS={};", json!({ "agent": agent, "seed": seed }));
    open_window(
        &app,
        label_of(agent),
        format!("【{name}】工作區 — 小黑工作室"),
        init,
        SESSION_SCRIPTS,
        format!("window.__paWorkspacePopped?.({agent}, false)"),
    )?;
    eval_main(&app, format!("window.__paWorkspacePopped?.({agent}, true)"));
    Ok(())
}

/// 首頁工作區的「↗」：seed 是首頁當下的狀態（預覽中的頁面、模式、首頁用的瀏覽器）
#[tauri::command]
pub async fn workspace_home_popout(app: AppHandle, seed: Value) -> Result<(), String> {
    if focus_existing(&app, HOME_LABEL) {
        return Ok(());
    }
    let init = format!("window.__PA_WS_HOME={};", json!({ "seed": seed }));
    open_window(
        &app,
        HOME_LABEL.to_string(),
        "【首頁】工作區 — 小黑工作室".to_string(),
        init,
        HOME_SCRIPTS,
        "window.__paWorkspaceHome?.setPopped?.(false)".to_string(),
    )?;
    eval_main(&app, "window.__paWorkspaceHome?.setPopped?.(true)".to_string());
    Ok(())
}

fn close_window(app: &AppHandle, label: &str) -> Result<(), String> {
    match app.get_webview_window(label) {
        Some(window) => window.close().map_err(|e| e.to_string()),
        None => Ok(()),
    }
}

/// 工作區視窗的「↙ 放回」，或主視窗那一塊的「放回這裡」：關掉視窗（關掉時會把瀏覽器搬回主視窗）
#[tauri::command]
pub fn workspace_popin(app: AppHandle, agent: u64) -> Result<(), String> {
    close_window(&app, &label_of(agent))
}

#[tauri::command]
pub fn workspace_home_popin(app: AppHandle) -> Result<(), String> {
    close_window(&app, HOME_LABEL)
}

/// 主視窗重新整理後問一次：哪些 session 的工作區開在獨立視窗、首頁的有沒有
#[tauri::command]
pub fn workspace_popped(app: AppHandle) -> Value {
    let labels: Vec<String> = app.webview_windows().into_keys().collect();
    json!({
        "agents": labels.iter().filter_map(|label| agent_of(label)).collect::<Vec<u64>>(),
        "home": labels.iter().any(|label| label == HOME_LABEL),
    })
}

/// 兩邊的綁定要一致：一邊換了這個 session 綁的瀏覽器，告訴另一邊（主視窗 ↔ 工作區視窗）。
/// 只轉交 agent、瀏覽器編號與是不是專屬的，對方用 __paWorkspace.syncBinding 套用
#[tauri::command]
pub fn workspace_binding(app: AppHandle, webview: tauri::Webview, agent: u64, browser: Option<u64>, owned: bool) {
    let script = format!("window.__paWorkspace?.syncBinding?.({})", json!({ "agentId": agent, "browserId": browser, "isOwned": owned }));
    let target = if webview.label() == crate::MAIN_WINDOW { label_of(agent) } else { crate::MAIN_WINDOW.to_string() };
    if let Some(other) = app.get_webview(&target) {
        let _ = other.eval(script);
    }
}

/// 首頁工作區視窗開了自己的瀏覽器：告訴主視窗的首頁，放回後接著用同一個
#[tauri::command]
pub fn workspace_home_browser(app: AppHandle, browser: Option<u64>) {
    eval_main(&app, format!("window.__paWorkspaceHome?.syncBrowser?.({})", json!(browser)));
}

/// 主視窗關掉時，工作區視窗一起關（不然程式會只剩它開著）
pub fn close_all(app: &AppHandle) {
    app.webview_windows().into_iter().filter(|(label, _)| is_workspace(label)).for_each(|(_, window)| {
        let _ = window.close();
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn label_round_trips() {
        assert_eq!(agent_of(&label_of(12)), Some(12));
        assert_eq!(agent_of("main"), None);
        assert_eq!(agent_of(HOME_LABEL), None);
        assert_eq!(agent_of("popwin-3"), None);
    }

    #[test]
    fn workspace_labels() {
        assert!(is_workspace(&label_of(3)));
        assert!(is_workspace(HOME_LABEL));
        assert!(!is_workspace("main"));
        assert!(!is_workspace("popwin-3"));
        assert!(!is_workspace("browser-3-1"));
    }
}
