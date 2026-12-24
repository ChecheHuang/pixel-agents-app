//! 檢查有沒有新版：問 GitHub 的最新 Release，比對版本號，回給前端（update-check.js）。
//! 下載與換檔在 self_update.rs（Windows 免安裝版與 Mac）；其他版本開下載頁，固定是 RELEASES_PAGE，網址不由前端傳進來。
//! 自動檢查的排程也在這裡（update_watch）：啟動後稍等一下查一次，之後每 24 小時一次；同一個新版只提示一次（記在檔案）。
//! 有要提示的新版才通知頁面（__paUpdateChanged），頁面來拿（拿走就算提示過），所以頁面當下沒在聽也不會漏。

use crate::page_notice::PageNotice;
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const LATEST_RELEASE_API: &str = "https://api.github.com/repos/ChecheHuang/pixel-agents-app/releases/latest";
const RELEASES_PAGE: &str = "https://github.com/ChecheHuang/pixel-agents-app/releases/latest";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// GitHub API 一定要帶 User-Agent；用不含個人資訊的通用名稱
const USER_AGENT: &str = "pixel-agents-app-update-check";

type Version = (u64, u64, u64);

/// "v0.8.0"、"0.8.0" → (0, 8, 0)；不是三段數字就回 None（預覽版之類的不比）
fn parse_version(text: &str) -> Option<Version> {
    let mut parts = text.trim().trim_start_matches('v').split('.');
    let version = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
    parts.next().is_none().then_some(version)
}

/// 從 GitHub 的 release JSON 取出版本號（tag_name）；草稿與預覽版不算
fn latest_version_of(body: &str) -> Result<String, String> {
    let release: Value = serde_json::from_str(body).map_err(|e| format!("看不懂 GitHub 回的資料：{e}"))?;
    if release["draft"].as_bool() == Some(true) || release["prerelease"].as_bool() == Some(true) {
        return Err("GitHub 上最新的是草稿或預覽版".into());
    }
    let tag = release["tag_name"].as_str().ok_or("GitHub 的資料裡沒有版本號")?;
    parse_version(tag).ok_or_else(|| format!("看不懂版本號：{tag}"))?;
    Ok(tag.trim_start_matches('v').to_string())
}

fn is_newer(latest: &str, current: &str) -> bool {
    matches!((parse_version(latest), parse_version(current)), (Some(latest), Some(current)) if latest > current)
}

/// 開發版測試一鍵更新時可以指到自己架的假 Release（見 self_update.rs）；發布版一定問 GitHub
fn release_api() -> String {
    let test_api = if cfg!(debug_assertions) { std::env::var("PA_UPDATE_API").ok() } else { None };
    test_api.unwrap_or_else(|| LATEST_RELEASE_API.to_string())
}

/// GET 一個小的文字檔
pub(crate) fn fetch_text(url: &str) -> Result<String, String> {
    let tls = ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).build();
    let agent: ureq::Agent = ureq::Agent::config_builder().tls_config(tls).timeout_global(Some(REQUEST_TIMEOUT)).build().into();
    let mut response = agent
        .get(url)
        .header("User-Agent", USER_AGENT)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("連不上 GitHub：{e}"))?;
    response.body_mut().read_to_string().map_err(|e| format!("讀不到 GitHub 的回應：{e}"))
}

fn check_blocking() -> Result<Value, String> {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let latest = latest_version_of(&fetch_text(&release_api())?)?;
    Ok(json!({ "isNewer": is_newer(&latest, &current), "current": current, "latest": latest, "canInstall": crate::self_update::can_install() }))
}

/// 比現在新的 Release：版本號與 GitHub 回的整份 JSON（裡面有下載檔）
pub(crate) struct NewerRelease {
    pub version: String,
    pub json: Value,
}

pub(crate) fn fetch_newer_release() -> Result<NewerRelease, String> {
    let body = fetch_text(&release_api())?;
    let version = latest_version_of(&body)?;
    if !is_newer(&version, env!("CARGO_PKG_VERSION")) {
        return Err("已經是最新版".into());
    }
    let json = serde_json::from_str(&body).map_err(|e| format!("看不懂 GitHub 回的資料：{e}"))?;
    Ok(NewerRelease { version, json })
}

/// 查最新版。回 { current, latest, isNewer, canInstall }，canInstall＝這個版本能自己換檔；網路不通或 GitHub 沒回就丟出說明
#[tauri::command]
pub async fn check_update() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(check_blocking).await.map_err(|e| e.to_string())?
}

// ---- 自動檢查 ----

const STARTUP_DELAY: Duration = Duration::from_secs(20);
const CHECK_INTERVAL_MS: u64 = 24 * 60 * 60 * 1000;
/// 每隔多久醒來對一次時鐘：電腦睡眠時單調時鐘不走，不能一次睡 24 小時；沒網路時也是隔這麼久再試
const TICK: Duration = Duration::from_secs(60 * 60);
/// 已經提示過的版本（一行版本號）
const NOTIFIED_FILE: &str = "update-notified.txt";

static IS_WATCHING: AtomicBool = AtomicBool::new(false);
/// 查到、還沒交給頁面的新版 { current, latest, isNewer }
static OFFER: Mutex<Option<Value>> = Mutex::new(None);
static UPDATE_CHANGED: PageNotice = PageNotice::new("window.__paUpdateChanged?.()");

struct DueCheck {
    now: u64,
    last_checked_at: Option<u64>,
}

/// 該不該查了（純計算）：從沒成功查過、或距離上次成功超過 24 小時
fn is_check_due(DueCheck { now, last_checked_at }: DueCheck) -> bool {
    last_checked_at.is_none_or(|last| now.saturating_sub(last) >= CHECK_INTERVAL_MS)
}

struct OfferCheck<'a> {
    result: &'a Value,
    notified: Option<&'a str>,
}

/// 查到的結果要不要提示（純計算）：比較新，而且不是已經提示過的那一版
fn should_offer(OfferCheck { result, notified }: OfferCheck) -> bool {
    result["isNewer"].as_bool() == Some(true) && result["latest"].as_str().is_some_and(|latest| Some(latest) != notified)
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_millis() as u64)
}

fn notified_path() -> Option<PathBuf> {
    Some(crate::platform::app_dir()?.join(NOTIFIED_FILE))
}

fn read_notified() -> Option<String> {
    let text = std::fs::read_to_string(notified_path()?).ok()?;
    Some(text.trim().to_string()).filter(|version| !version.is_empty())
}

fn write_notified(version: &str) {
    let Some(path) = notified_path() else { return };
    // 寫不進去只是下次啟動可能再提示一次
    if let Err(e) = std::fs::write(path, version) {
        eprintln!("[update_check] 提示紀錄寫入失敗：{e}");
    }
}

fn watch(app: tauri::AppHandle) {
    std::thread::sleep(STARTUP_DELAY);
    let mut last_checked_at = None;
    loop {
        if is_check_due(DueCheck { now: now_ms(), last_checked_at }) {
            // 沒網路、GitHub 沒回都安靜略過，下一個 TICK 再試
            if let Ok(result) = check_blocking() {
                last_checked_at = Some(now_ms());
                if should_offer(OfferCheck { result: &result, notified: read_notified().as_deref() }) {
                    if let Ok(mut offer) = OFFER.lock() {
                        *offer = Some(result);
                    }
                    UPDATE_CHANGED.send(&app);
                }
            }
        }
        std::thread::sleep(TICK);
    }
}

/// 頁面載入時、收到 __paUpdateChanged 時呼叫：第一次呼叫時開始自動檢查；有還沒提示過的新版就交出去（並記成提示過），沒有回 null。
/// legacy_notified：舊版記在頁面 localStorage 的「提示過的版本」，檔案還沒有時搬過來，升級後不會重複提示
#[tauri::command]
pub async fn update_watch(app: tauri::AppHandle, legacy_notified: Option<String>) -> Result<Option<Value>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        if let (None, Some(legacy)) = (read_notified(), legacy_notified.filter(|version| !version.trim().is_empty())) {
            write_notified(legacy.trim());
        }
        if !IS_WATCHING.swap(true, Ordering::SeqCst) {
            std::thread::spawn(move || watch(app));
        }
        let offer = OFFER.lock().map_err(|e| e.to_string())?.take();
        if let Some(latest) = offer.as_ref().and_then(|offer| offer["latest"].as_str()) {
            write_notified(latest);
        }
        Ok(offer)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 用預設瀏覽器開 Release 下載頁
#[tauri::command]
pub async fn open_update_page() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(|| crate::git::open_url(RELEASES_PAGE)).await.map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_plain_and_v_prefixed_versions_only() {
        assert_eq!(parse_version("0.8.0"), Some((0, 8, 0)));
        assert_eq!(parse_version("v1.12.3"), Some((1, 12, 3)));
        for bad in ["", "1.2", "1.2.3.4", "1.2.x", "v1.2.3-beta"] {
            assert_eq!(parse_version(bad), None, "{bad}");
        }
    }

    #[test]
    fn compares_numerically_not_as_text() {
        assert!(is_newer("0.10.0", "0.9.0"));
        assert!(is_newer("1.0.0", "0.99.99"));
        assert!(!is_newer("0.8.0", "0.8.0"));
        assert!(!is_newer("0.7.0", "0.8.0"));
        assert!(!is_newer("garbage", "0.8.0"));
    }

    #[test]
    fn checks_at_start_and_then_once_a_day() {
        let due = |now: u64, last_checked_at: Option<u64>| is_check_due(DueCheck { now, last_checked_at });
        assert!(due(0, None), "啟動後還沒查過");
        assert!(!due(CHECK_INTERVAL_MS - 1, Some(0)));
        assert!(due(CHECK_INTERVAL_MS, Some(0)));
        assert!(!due(5, Some(10)), "時鐘往回調不算到期，也不能溢位");
    }

    #[test]
    fn the_same_new_version_is_offered_once() {
        let newer = json!({ "isNewer": true, "latest": "0.11.0", "current": "0.10.0" });
        let offer = |result: &Value, notified: Option<&str>| should_offer(OfferCheck { result, notified });
        assert!(offer(&newer, None));
        assert!(offer(&newer, Some("0.10.5")), "提示過的是更舊的新版");
        assert!(!offer(&newer, Some("0.11.0")));
        assert!(!offer(&json!({ "isNewer": false, "latest": "0.10.0" }), None));
    }

    #[test]
    fn reads_tag_name_and_skips_drafts_and_prereleases() {
        assert_eq!(latest_version_of(r#"{"tag_name":"v0.9.0"}"#), Ok("0.9.0".to_string()));
        assert!(latest_version_of(r#"{"tag_name":"v0.9.0","prerelease":true}"#).is_err());
        assert!(latest_version_of(r#"{"tag_name":"v0.9.0","draft":true}"#).is_err());
        assert!(latest_version_of(r#"{"tag_name":"nightly"}"#).is_err());
        assert!(latest_version_of(r#"{"message":"Not Found"}"#).is_err());
        assert!(latest_version_of("not json").is_err());
    }
}
