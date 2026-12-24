//! 一鍵更新（Windows 免安裝版）：下載新版 → 驗證 → 換掉自己這個檔 → 問使用者要不要現在重開。
//! 安裝版、Mac、開發版不能自己換檔，仍然是打開下載頁（update_check.rs）。
//!
//! 安全：GitHub Release 旁邊附一個 `.sig`（scripts/sign-update.mjs 產生），裡面是版本號、檔案的 SHA-256 與 Ed25519 簽章；
//! 公鑰編在程式裡，私鑰只在發布的人手上。能改 Release 內容的人沒有私鑰，就做不出工坊願意裝的更新。
//! 版本號也在簽章裡：拿舊版的檔案與簽章冒充新版會被擋下。
//!
//! 換檔：執行中的 exe 不能覆蓋但可以改名，所以先把自己改名成 `.old-<時間>.exe`，新檔再放到原本的路徑（檔名不變，捷徑與
//! 工作列釘選才不會掉）。舊檔要等程式結束才刪得掉，下次啟動時清。

use crate::verified_download::{self, DownloadTo, PinnedDownload};
use base64::{engine::general_purpose::STANDARD, Engine};
use serde::Deserialize;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Ed25519 公鑰（32 位元組的 base64）；scripts/sign-update.mjs --generate 產生
const PUBLIC_KEY: &str = include_str!("update-key.pub");
/// 簽章內容的第一行：同一把鑰匙以後簽別的東西時不會混用
const SIGNED_PURPOSE: &str = "gongfang-update-v1";
const ASSET_SUFFIX: &str = "_x64-portable.exe";
const SIGNATURE_SUFFIX: &str = ".sig";
const DOWNLOAD_PREFIX: &str = "https://github.com/ChecheHuang/pixel-agents-app/releases/download/";
/// NSIS 安裝版的資料夾裡有解除安裝程式；免安裝版旁邊不會有
const UNINSTALLER: &str = "uninstall.exe";
const OLD_MARK: &str = ".old-";
/// 重開時新的程式等舊的結束才開始（不然會連到舊的 server）
const WAIT_FOR_PID_ENV: &str = "PA_WAIT_FOR_PID";
const WAIT_FOR_EXIT_LIMIT: Duration = Duration::from_secs(30);
const WAIT_POLL: Duration = Duration::from_millis(200);

/// 這次執行期間已經換好、等重開的版本
static INSTALLED: Mutex<Option<String>> = Mutex::new(None);

/// 開發版測試用：設 PA_UPDATE_TEST=1 就當成免安裝版，下載網址也不限 GitHub。發布版沒有這個開關
fn is_update_test() -> bool {
    cfg!(debug_assertions) && std::env::var_os("PA_UPDATE_TEST").is_some()
}

/// 能不能自己換檔：Windows、輔助程式內嵌的發布版、而且不是裝在安裝版的資料夾
pub fn can_install() -> bool {
    if !cfg!(windows) {
        return false;
    }
    let is_installed_copy = std::env::current_exe().ok().and_then(|exe| Some(exe.parent()?.join(UNINSTALLER).exists())).unwrap_or(true);
    is_update_test() || (cfg!(pa_embedded) && !is_installed_copy)
}

#[derive(Debug, PartialEq, Eq)]
struct ReleaseFiles {
    exe_url: String,
    signature_url: String,
}

/// 從 GitHub 的 release JSON 找出免安裝版與它的簽章（純計算）
fn release_files(release: &Value) -> Result<ReleaseFiles, String> {
    let url_of = |suffix: &str| {
        release["assets"].as_array().into_iter().flatten().find_map(|asset| {
            asset["name"].as_str().filter(|name| name.ends_with(suffix))?;
            asset["browser_download_url"].as_str().map(str::to_owned)
        })
    };
    let exe_url = url_of(ASSET_SUFFIX).ok_or("這個版本沒有免安裝版的檔案")?;
    let signature_url = url_of(&format!("{ASSET_SUFFIX}{SIGNATURE_SUFFIX}")).ok_or("這個版本沒有附簽章，不能自動更新")?;
    Ok(ReleaseFiles { exe_url, signature_url })
}

/// `.sig` 檔的內容
#[derive(Debug, Deserialize)]
struct SignedUpdate {
    version: String,
    sha256: String,
    signature: String,
}

struct SignatureCheck<'a> {
    signed: &'a SignedUpdate,
    /// GitHub 說的最新版本
    expected_version: &'a str,
    public_key: &'a str,
}

/// 簽章對、版本也對，才回傳檔案該有的 SHA-256（純計算）
fn verified_hash(check: SignatureCheck<'_>) -> Result<&str, String> {
    let SignatureCheck { signed, expected_version, public_key } = check;
    let invalid = || "更新檔的簽章不對，為了安全沒有安裝".to_string();
    let key = STANDARD.decode(public_key.trim()).map_err(|_| invalid())?;
    let signature = STANDARD.decode(signed.signature.trim()).map_err(|_| invalid())?;
    let message = format!("{SIGNED_PURPOSE}\n{}\n{}\n", signed.version, signed.sha256);
    ring::signature::UnparsedPublicKey::new(&ring::signature::ED25519, key)
        .verify(message.as_bytes(), &signature)
        .map_err(|_| invalid())?;
    if signed.version != expected_version {
        return Err(format!("更新檔是 {} 版，不是最新的 {expected_version}，沒有安裝", signed.version));
    }
    Ok(&signed.sha256)
}

fn epoch_ms() -> u128 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_millis())
}

/// `工坊.exe` → `工坊.old-<時間>.exe`
fn retired_path(exe: &Path, stamp: u128) -> PathBuf {
    let stem = exe.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    exe.with_file_name(format!("{stem}{OLD_MARK}{stamp}.exe"))
}

struct Swap<'a> {
    downloaded: &'a Path,
    exe: &'a Path,
}

/// 把下載好的檔放到 exe 的位置；放不進去就把原本的改名回來
fn swap_files(swap: Swap<'_>) -> Result<(), String> {
    let Swap { downloaded, exe } = swap;
    let retired = retired_path(exe, epoch_ms());
    std::fs::rename(exe, &retired).map_err(|e| format!("換不掉 {}（這個資料夾可能不能寫入）：{e}", exe.display()))?;
    // 下載資料夾可能在別的磁碟，不能用 rename
    if let Err(error) = std::fs::copy(downloaded, exe) {
        let _ = std::fs::remove_file(exe);
        return Err(match std::fs::rename(&retired, exe) {
            Ok(()) => format!("放不進新版，已還原成原本的版本：{error}"),
            Err(undo) => format!("放不進新版（{error}），也改不回原本的檔名（{undo}）。原本的程式在 {}", retired.display()),
        });
    }
    Ok(())
}

fn install_blocking() -> Result<String, String> {
    if !can_install() {
        return Err("這個版本不能自動更新，請到下載頁下載".into());
    }
    let mut installed = INSTALLED.lock().map_err(|e| e.to_string())?;
    let release = crate::update_check::fetch_newer_release()?;
    if installed.as_deref() == Some(release.version.as_str()) {
        return Ok(release.version);
    }
    let files = release_files(&release.json)?;
    if !is_update_test() && [&files.exe_url, &files.signature_url].iter().any(|url| !url.starts_with(DOWNLOAD_PREFIX)) {
        return Err("更新檔的下載位置不對，沒有安裝".into());
    }
    let signed: SignedUpdate =
        serde_json::from_str(&crate::update_check::fetch_text(&files.signature_url)?).map_err(|e| format!("看不懂簽章檔：{e}"))?;
    let sha256 = verified_hash(SignatureCheck { signed: &signed, expected_version: &release.version, public_key: PUBLIC_KEY })?;

    let folder = crate::platform::app_dir().ok_or("找不到工坊的資料夾")?.join("updates");
    std::fs::create_dir_all(&folder).map_err(|e| format!("建不了下載資料夾：{e}"))?;
    let downloaded = folder.join(format!("{}.exe", release.version));
    verified_download::download(DownloadTo { pinned: &PinnedDownload { url: &files.exe_url, sha256 }, destination: &downloaded })?;
    let exe = std::env::current_exe().map_err(|e| format!("找不到自己的位置：{e}"))?;
    let swapped = swap_files(Swap { downloaded: &downloaded, exe: &exe });
    let _ = std::fs::remove_file(&downloaded);
    swapped?;
    *installed = Some(release.version.clone());
    Ok(release.version)
}

/// 下載、驗證並換掉檔案。回 { version, canRestart }；canRestart 是 false 代表還有別的工坊開著，要全部關掉再開才會是新版
#[tauri::command]
pub async fn update_install() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let version = install_blocking()?;
        Ok(serde_json::json!({ "version": version, "canRestart": !crate::instances::others_alive() }))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 開新的程式（它會等這個結束才開始），然後結束自己
#[tauri::command]
pub async fn update_restart(app: tauri::AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        if INSTALLED.lock().map_err(|e| e.to_string())?.is_none() {
            return Err("還沒有裝好的更新".to_string());
        }
        if crate::instances::others_alive() {
            return Err("還有別的工坊視窗開著，全部關掉再打開就是新版".to_string());
        }
        let exe = std::env::current_exe().map_err(|e| format!("找不到自己的位置：{e}"))?;
        crate::backend::let_children_outlive(&app)?;
        std::process::Command::new(&exe)
            .env(WAIT_FOR_PID_ENV, std::process::id().to_string())
            .spawn()
            .map_err(|e| format!("開不了新版：{e}"))?;
        app.exit(0);
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// main 一開始就呼叫：更新後重開時，等舊的程式結束（server 與連接埠都放掉）
pub fn wait_for_previous() {
    let Some(pid) = std::env::var(WAIT_FOR_PID_ENV).ok().and_then(|pid| pid.parse::<u32>().ok()) else { return };
    // 不要傳給之後開的程式
    std::env::remove_var(WAIT_FOR_PID_ENV);
    let deadline = Instant::now() + WAIT_FOR_EXIT_LIMIT;
    while crate::claude_sessions::process_names().contains_key(&pid) && Instant::now() < deadline {
        std::thread::sleep(WAIT_POLL);
    }
}

/// 啟動時清掉換下來的舊檔；還在跑的刪不掉，留到下次
pub fn remove_retired() {
    let Ok(exe) = std::env::current_exe() else { return };
    let (Some(folder), Some(stem)) = (exe.parent(), exe.file_stem()) else { return };
    let prefix = format!("{}{OLD_MARK}", stem.to_string_lossy());
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.starts_with(&prefix) && name.ends_with(".exe")
        })
        .for_each(|entry| {
            let _ = std::fs::remove_file(entry.path());
        });
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::{Ed25519KeyPair, KeyPair};
    use serde_json::json;

    fn signed_by(pair: &Ed25519KeyPair, version: &str, sha256: &str) -> SignedUpdate {
        let message = format!("{SIGNED_PURPOSE}\n{version}\n{sha256}\n");
        SignedUpdate { version: version.into(), sha256: sha256.into(), signature: STANDARD.encode(pair.sign(message.as_bytes())) }
    }

    #[test]
    fn only_the_right_key_version_and_hash_pass() {
        let pair = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).expect("固定的測試種子");
        let key = STANDARD.encode(pair.public_key().as_ref());
        let check = |signed: &SignedUpdate, public_key: &str| {
            verified_hash(SignatureCheck { signed, expected_version: "1.2.3", public_key }).map(str::to_owned)
        };
        let good = signed_by(&pair, "1.2.3", "abc");
        assert_eq!(check(&good, &key), Ok("abc".into()));
        assert!(check(&SignedUpdate { sha256: "abd".into(), ..signed_by(&pair, "1.2.3", "abc") }, &key).is_err(), "換過檔案");
        assert!(check(&signed_by(&pair, "1.0.0", "abc"), &key).is_err(), "拿舊版冒充");
        let other = Ed25519KeyPair::from_seed_unchecked(&[8; 32]).expect("固定的測試種子");
        assert!(check(&signed_by(&other, "1.2.3", "abc"), &key).is_err(), "別人的鑰匙");
        assert!(check(&good, "不是 base64").is_err());
    }

    #[test]
    fn the_built_in_public_key_is_a_key() {
        assert_eq!(STANDARD.decode(PUBLIC_KEY.trim()).expect("base64").len(), 32);
    }

    #[test]
    fn a_release_without_a_signature_is_not_installable() {
        let asset = |name: &str| json!({ "name": name, "browser_download_url": format!("https://x/{name}") });
        let exe = "Gongfang_1.2.3_x64-portable.exe";
        let release = json!({ "assets": [asset("Gongfang_1.2.3_x64-setup.exe"), asset(&format!("{exe}.sig")), asset(exe)] });
        let files = release_files(&release).expect("兩個都在");
        assert_eq!(files, ReleaseFiles { exe_url: format!("https://x/{exe}"), signature_url: format!("https://x/{exe}.sig") });
        assert!(release_files(&json!({ "assets": [asset(exe)] })).is_err());
        assert!(release_files(&json!({})).is_err());
    }

    #[test]
    fn swapping_keeps_the_name_and_restores_when_the_new_file_is_gone() {
        let folder = std::env::temp_dir().join(format!("pa-swap-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("建得了資料夾");
        let (exe, downloaded) = (folder.join("工坊_1.0.0.exe"), folder.join("new"));
        std::fs::write(&exe, "old").expect("寫得進去");
        assert!(swap_files(Swap { downloaded: &downloaded, exe: &exe }).is_err());
        assert_eq!(std::fs::read_to_string(&exe).expect("還原了"), "old");
        std::fs::write(&downloaded, "new").expect("寫得進去");
        swap_files(Swap { downloaded: &downloaded, exe: &exe }).expect("換得掉");
        assert_eq!(std::fs::read_to_string(&exe).expect("新檔"), "new");
        assert_eq!(retired_path(&exe, 5).file_name().and_then(|name| name.to_str()), Some("工坊_1.0.0.old-5.exe"));
        std::fs::remove_dir_all(&folder).expect("清得掉");
    }
}
