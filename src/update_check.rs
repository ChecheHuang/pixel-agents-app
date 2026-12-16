//! 檢查有沒有新版：問 GitHub 的最新 Release，比對版本號，回給前端（update-check.js）。
//! 只做「通知＋開下載頁」，不自己下載或換檔；下載頁固定開 RELEASES_PAGE，網址不由前端傳進來。

use serde_json::{json, Value};
use std::time::Duration;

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

fn fetch_latest_release() -> Result<String, String> {
    let tls = ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).build();
    let agent: ureq::Agent = ureq::Agent::config_builder().tls_config(tls).timeout_global(Some(REQUEST_TIMEOUT)).build().into();
    let mut response = agent
        .get(LATEST_RELEASE_API)
        .header("User-Agent", USER_AGENT)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| format!("連不上 GitHub：{e}"))?;
    response.body_mut().read_to_string().map_err(|e| format!("讀不到 GitHub 的回應：{e}"))
}

/// 查最新版。回 { current, latest, isNewer }；網路不通或 GitHub 沒回就丟出說明
#[tauri::command]
pub async fn check_update() -> Result<Value, String> {
    let current = env!("CARGO_PKG_VERSION").to_string();
    let latest = tauri::async_runtime::spawn_blocking(|| latest_version_of(&fetch_latest_release()?)).await.map_err(|e| e.to_string())??;
    Ok(json!({ "isNewer": is_newer(&latest, &current), "current": current, "latest": latest }))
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
    fn reads_tag_name_and_skips_drafts_and_prereleases() {
        assert_eq!(latest_version_of(r#"{"tag_name":"v0.9.0"}"#), Ok("0.9.0".to_string()));
        assert!(latest_version_of(r#"{"tag_name":"v0.9.0","prerelease":true}"#).is_err());
        assert!(latest_version_of(r#"{"tag_name":"v0.9.0","draft":true}"#).is_err());
        assert!(latest_version_of(r#"{"tag_name":"nightly"}"#).is_err());
        assert!(latest_version_of(r#"{"message":"Not Found"}"#).is_err());
        assert!(latest_version_of("not json").is_err());
    }
}
