//! 一鍵更新（Windows 免安裝版、Mac）：下載新版 → 驗證 → 換掉自己 → 問使用者要不要現在重開。
//! Windows 安裝版、開發版不能自己換，仍然是打開下載頁（update_check.rs）。
//!
//! 安全：GitHub Release 旁邊附一個 `.sig`（scripts/sign-update.mjs 產生），裡面是版本號、檔案的 SHA-256 與 Ed25519 簽章；
//! 公鑰編在程式裡，私鑰只在發布的人手上。能改 Release 內容的人沒有私鑰，就做不出工坊願意裝的更新。
//! 版本號也在簽章裡：拿舊版的檔案與簽章冒充新版會被擋下。
//!
//! 換檔：執行中的 exe 不能覆蓋但可以改名，所以先把自己改名成 `.old-<時間>.exe`，新檔再放到原本的路徑（檔名不變，捷徑與
//! 工作列釘選才不會掉）。舊檔要等程式結束才刪得掉，下次啟動時清。
//! Mac 換的是整個 `工坊.app`：先掛載下載的 dmg、把新的 app 複製到旁邊，再改名換上，換的那一刻才不會缺檔。
//! 自己下載的檔案沒有「從網路下載」的標記（quarantine），不會被 Gatekeeper 再擋一次。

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
#[cfg(not(target_os = "macos"))]
const ASSET_SUFFIX: &str = "_x64-portable.exe";
#[cfg(target_os = "macos")]
const ASSET_SUFFIX: &str = "_aarch64.dmg";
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

/// 執行檔所在的 `.app`（純計算）。直接從 dmg 開、或被系統搬到唯讀的隨機位置執行（App Translocation）時換不了，回 None
#[cfg(any(target_os = "macos", test))]
fn bundle_of(exe: &Path) -> Option<&Path> {
    let bundle = exe.ancestors().nth(3).filter(|path| path.extension().is_some_and(|extension| extension == "app"))?;
    let is_read_only = bundle.starts_with("/Volumes") || bundle.components().any(|part| part.as_os_str() == "AppTranslocation");
    (!is_read_only).then_some(bundle)
}

/// 要換掉的東西：Windows 是執行檔自己，Mac 是整個 .app
#[cfg(not(target_os = "macos"))]
fn install_target() -> Result<PathBuf, String> {
    std::env::current_exe().map_err(|e| format!("找不到自己的位置：{e}"))
}

#[cfg(target_os = "macos")]
fn install_target() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| format!("找不到自己的位置：{e}"))?;
    bundle_of(&exe).map(Path::to_path_buf).ok_or_else(|| "要先把工坊拖進「應用程式」資料夾，才能自動更新".to_owned())
}

/// 能不能自己換：Mac 是放在可以寫入位置的發布版 .app
#[cfg(target_os = "macos")]
pub fn can_install() -> bool {
    (is_update_test() || cfg!(pa_server_bundle)) && install_target().is_ok()
}

/// 能不能自己換檔：Windows、輔助程式內嵌的發布版、而且不是裝在安裝版的資料夾
#[cfg(not(target_os = "macos"))]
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
    let exe_url = url_of(ASSET_SUFFIX).ok_or("這個版本沒有可以自動更新的檔案")?;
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

fn extension_of(path: &Path) -> String {
    path.extension().map(|extension| extension.to_string_lossy().into_owned()).unwrap_or_default()
}

/// `工坊.exe` → `工坊.old-<時間>.exe`（Mac 是 `.app`）
fn retired_path(exe: &Path, stamp: u128) -> PathBuf {
    let stem = exe.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
    exe.with_file_name(format!("{stem}{OLD_MARK}{stamp}.{}", extension_of(exe)))
}

/// 新的放到定位。Windows 的下載資料夾可能在別的磁碟，不能用 rename；Mac 已經先複製到旁邊（stage_app）
fn place(swap: &Swap<'_>) -> std::io::Result<()> {
    if cfg!(target_os = "macos") {
        return std::fs::rename(swap.downloaded, swap.exe);
    }
    std::fs::copy(swap.downloaded, swap.exe).map(drop)
}

#[cfg(target_os = "macos")]
fn run_tool(command: &mut std::process::Command) -> Result<(), String> {
    let name = command.get_program().to_string_lossy().into_owned();
    let output = command.output().map_err(|e| format!("無法執行 {name}：{e}"))?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!("{name} 失敗：{}", String::from_utf8_lossy(&output.stderr).trim()))
}

#[cfg(target_os = "macos")]
struct StageApp<'a> {
    dmg: &'a Path,
    bundle: &'a Path,
}

/// 掛載 dmg，把裡面的 app 複製到現在這個 app 的旁邊（同一個磁碟，之後改名就換好）；回傳複製到哪裡
#[cfg(target_os = "macos")]
fn stage_app(StageApp { dmg, bundle }: StageApp<'_>) -> Result<PathBuf, String> {
    use std::process::Command;
    let mount = dmg.with_extension("mount");
    std::fs::create_dir_all(&mount).map_err(|e| format!("建不了掛載資料夾：{e}"))?;
    run_tool(Command::new("/usr/bin/hdiutil").args(["attach", "-nobrowse", "-readonly", "-mountpoint"]).arg(&mount).arg(dmg))?;
    let copied = (|| {
        let app = std::fs::read_dir(&mount)
            .map_err(|e| format!("讀不到更新檔：{e}"))?
            .flatten()
            .map(|entry| entry.path())
            .find(|path| extension_of(path) == "app")
            .ok_or("更新檔裡找不到工坊")?;
        let staged = bundle.with_file_name(format!(".gongfang-update-{}.app", epoch_ms()));
        let result = run_tool(Command::new("/usr/bin/ditto").arg(&app).arg(&staged));
        if result.is_err() {
            let _ = std::fs::remove_dir_all(&staged);
        }
        result.map(|()| staged).map_err(|e| format!("放不進新版（{} 可能不能寫入）：{e}", bundle.display()))
    })();
    if let Err(error) = run_tool(Command::new("/usr/bin/hdiutil").args(["detach", "-force"]).arg(&mount)) {
        eprintln!("[update] 更新檔卸載不了，重開機後會消失：{error}");
    }
    let _ = std::fs::remove_dir(&mount);
    copied
}

struct Install<'a> {
    downloaded: &'a Path,
    target: &'a Path,
}

#[cfg(not(target_os = "macos"))]
fn install_download(Install { downloaded, target }: Install<'_>) -> Result<(), String> {
    swap_files(Swap { downloaded, exe: target })
}

#[cfg(target_os = "macos")]
fn install_download(Install { downloaded, target }: Install<'_>) -> Result<(), String> {
    let staged = stage_app(StageApp { dmg: downloaded, bundle: target })?;
    let swapped = swap_files(Swap { downloaded: &staged, exe: target });
    if swapped.is_err() {
        let _ = std::fs::remove_dir_all(&staged);
    }
    swapped
}

struct Swap<'a> {
    downloaded: &'a Path,
    exe: &'a Path,
}

/// 把下載好的檔放到 exe 的位置；放不進去就把原本的改名回來
fn swap_files(swap: Swap<'_>) -> Result<(), String> {
    let exe = swap.exe;
    let retired = retired_path(exe, epoch_ms());
    std::fs::rename(exe, &retired).map_err(|e| format!("換不掉 {}（這個資料夾可能不能寫入）：{e}", exe.display()))?;
    if let Err(error) = place(&swap) {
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
    let target = install_target()?;
    let extension = if cfg!(target_os = "macos") { "dmg" } else { "exe" };
    let downloaded = folder.join(format!("{}.{extension}", release.version));
    verified_download::download(DownloadTo { pinned: &PinnedDownload { url: &files.exe_url, sha256 }, destination: &downloaded })?;
    let swapped = install_download(Install { downloaded: &downloaded, target: &target });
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
    let Ok(target) = install_target() else { return };
    let (Some(folder), Some(stem)) = (target.parent(), target.file_stem()) else { return };
    let prefix = format!("{}{OLD_MARK}", stem.to_string_lossy());
    let suffix = format!(".{}", extension_of(&target));
    std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            name.starts_with(&prefix) && name.ends_with(&suffix)
        })
        .for_each(|entry| {
            let path = entry.path();
            let _ = if path.is_dir() { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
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
        let exe = &format!("Gongfang_1.2.3{ASSET_SUFFIX}");
        let release = json!({ "assets": [asset("Gongfang_1.2.3_x64-setup.exe"), asset(&format!("{exe}.sig")), asset(exe)] });
        let files = release_files(&release).expect("兩個都在");
        assert_eq!(files, ReleaseFiles { exe_url: format!("https://x/{exe}"), signature_url: format!("https://x/{exe}.sig") });
        assert!(release_files(&json!({ "assets": [asset(exe)] })).is_err());
        assert!(release_files(&json!({})).is_err());
    }

    #[test]
    fn only_a_writable_app_bundle_can_be_replaced() {
        let bundle = |exe: &str| bundle_of(Path::new(exe)).map(|path| path.to_string_lossy().into_owned());
        assert_eq!(bundle("/Applications/工坊.app/Contents/MacOS/pixel-agents-app").as_deref(), Some("/Applications/工坊.app"));
        assert_eq!(bundle("/Volumes/工坊/工坊.app/Contents/MacOS/pixel-agents-app"), None);
        assert_eq!(bundle("/private/var/folders/x/AppTranslocation/ABC/d/工坊.app/Contents/MacOS/pixel-agents-app"), None);
        assert_eq!(bundle("/Users/me/repo/target/debug/pixel-agents-app"), None);
    }

    /// 真的做一個 dmg、掛載、換掉 app（GitHub 的 Mac 會跑）
    #[cfg(target_os = "macos")]
    #[test]
    fn a_dmg_replaces_the_whole_app_and_leaves_the_old_one_aside() {
        let root = std::env::temp_dir().join(format!("pa-dmg-{}", std::process::id()));
        let write_app = |app: &Path, content: &str| {
            let folder = app.join("Contents/MacOS");
            std::fs::create_dir_all(&folder).expect("建得了 app");
            std::fs::write(folder.join("pixel-agents-app"), content).expect("寫得進去");
        };
        let read_app = |app: &Path| std::fs::read_to_string(app.join("Contents/MacOS/pixel-agents-app")).expect("讀得到");
        let (installed, source, dmg) = (root.join("Applications/工坊.app"), root.join("source"), root.join("1.2.3.dmg"));
        write_app(&installed, "old");
        write_app(&source.join("工坊.app"), "new");
        run_tool(std::process::Command::new("/usr/bin/hdiutil").args(["create", "-quiet", "-volname", "test", "-srcfolder"]).arg(&source).arg(&dmg))
            .expect("做得出 dmg");
        install_download(Install { downloaded: &dmg, target: &installed }).expect("換得掉");
        assert_eq!(read_app(&installed), "new");
        let others: Vec<PathBuf> =
            std::fs::read_dir(root.join("Applications")).expect("讀得到").flatten().map(|entry| entry.path()).filter(|path| *path != installed).collect();
        assert_eq!(others.len(), 1, "只留下換下來的那一個：{others:?}");
        assert!(others[0].to_string_lossy().contains(OLD_MARK));
        assert_eq!(read_app(&others[0]), "old");
        assert!(!root.join("1.2.3.mount").exists(), "已經卸載");
        std::fs::remove_dir_all(&root).expect("清得掉");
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
