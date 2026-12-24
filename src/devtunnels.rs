//! 公開網址的第二種來源：微軟 Dev Tunnels（VS Code「連接埠」面板用的同一套，CLI 叫 devtunnel）。
//! Cloudflare 快速通道不用帳號，但同一個網路出口建太多次會被回 429 擋一陣子；Dev Tunnels 要先登入一次（GitHub），比較不會被擋。
//! - devtunnel 不內建：使用者在「🔌 公開網址」按登入時才下載到小程式資料夾（Windows）；Mac 用 PATH 上的（brew install devtunnel）。
//! - 建通道：`devtunnel host -p <port> --allow-anonymous --labels pixel-agents-app`，不給通道 id 就是臨時通道；另外設 1 天到期，程式被強制結束沒收到的也會自己消失。
//! - 關掉時要自己 `devtunnel delete`：小程式是直接結束 devtunnel 程序（Windows 上等於強制結束），它來不及刪通道，
//!   不刪就會一直留在帳號上，免費帳號最多 10 條，滿了就建不起來。
//! - 孤兒通道（當機、強制結束留下的）：啟動時與每次建立前，刪掉「有小程式標籤、而且沒有主機連著」的；
//!   沒有標籤的（VS Code 或別台電腦建的）一律不動，有主機連著的（多開時別的小程式正在用）也不動。
//! - 訪客第一次用瀏覽器打開時，微軟會先顯示一頁「你要連到開發通道」的提醒，按繼續才進得去（這是微軟的防釣魚設計，關不掉）。

use crate::verified_download::{self, DownloadTo, PinnedDownload};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader},
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{mpsc, Mutex},
    time::Duration,
};

#[cfg(windows)]
const BINARY_NAME: &str = "devtunnel.exe";
#[cfg(not(windows))]
const BINARY_NAME: &str = "devtunnel";
const BIN_DIR: &str = "bin";
// 固定版本＋SHA-256（見 verified_download.rs）；升級時網址與雜湊一起改，
// 版本與雜湊可以從 winget-pkgs 的 manifests/m/Microsoft/devtunnel 查到
#[cfg(windows)]
const DOWNLOAD: Option<PinnedDownload> = Some(PinnedDownload {
    url: "https://tunnelsassetsprod.blob.core.windows.net/cli/1.0.2214+1f0bfebb14/devtunnel.exe",
    sha256: "bbe17882bed44487a9404d04fa12ae46ddaebe5f51b634d6b57b8be98cc2842a",
});
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const DOWNLOAD: Option<PinnedDownload> = Some(PinnedDownload {
    url: "https://tunnelsassetsprod.blob.core.windows.net/cli/1.0.2214+1f0bfebb14/osx-arm64-devtunnel",
    sha256: "0de64bba4c7b420e6f3d6873da8d786c60c20f3879f62265243f9739fa05eb53",
});
#[cfg(not(any(windows, all(target_os = "macos", target_arch = "aarch64"))))]
const DOWNLOAD: Option<PinnedDownload> = None;
const URL_MARKER: &str = ".devtunnels.ms";
const URL_TIMEOUT: Duration = Duration::from_secs(40);
// 臨時通道多久後自動刪掉（強制結束程式時，通道不會被正常關掉）
const EXPIRATION: &str = "1d";
// 登入用裝置代碼（device code）：devtunnel 印出網址和代碼，小程式在內建瀏覽器打開網址，使用者輸入代碼。印出代碼要多久
const LOGIN_CODE_TIMEOUT: Duration = Duration::from_secs(30);
// 小程式建的通道都帶這個標籤，清孤兒時只認它
const APP_LABEL: &str = "pixel-agents-app";
// 微軟 Dev Tunnels 免費帳號最多幾條通道（含 VS Code、別台電腦建的）
const ACCOUNT_TUNNEL_LIMIT: usize = 10;
// 正在等使用者完成登入的 devtunnel（同時只會有一個）
static LOGIN: Mutex<Option<Child>> = Mutex::new(None);

fn local_binary() -> Option<PathBuf> {
    Some(crate::platform::app_dir()?.join(BIN_DIR).join(BINARY_NAME))
}

/// 小程式自己下載的優先，沒有就找 PATH 上的
pub(crate) fn find_binary() -> Option<PathBuf> {
    let local = local_binary().filter(|path| path.is_file());
    local.or_else(|| {
        let path = std::env::var_os("PATH")?;
        std::env::split_paths(&path).map(|dir| dir.join(BINARY_NAME)).find(|candidate| candidate.is_file())
    })
}

pub(crate) fn quiet(command: &mut Command) -> &mut Command {
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(command, 0x0800_0000);
    command
}

/// `devtunnel user show --json` 的結果裡有沒有登入；有就回顯示用的帳號名稱（沒給名稱就空字串）
fn login_of(json_text: &str) -> Option<String> {
    let value: Value = serde_json::from_str(json_text.trim()).ok()?;
    let status = value.get("status")?.as_str()?;
    if !status.to_ascii_lowercase().starts_with("logged in") {
        return None;
    }
    let name = ["username", "userName", "name"].iter().find_map(|key| value.get(*key).and_then(Value::as_str));
    Some(name.map(str::to_string).unwrap_or_else(|| status.trim_start_matches("Logged in as").trim().to_string()))
}

fn logged_in_user() -> Option<String> {
    let binary = find_binary()?;
    let mut command = Command::new(binary);
    command.args(["user", "show", "--json"]).stdin(Stdio::null());
    let output = quiet(&mut command).output().ok()?;
    login_of(&String::from_utf8_lossy(&output.stdout))
}

/// 有 devtunnel、而且登入了：建公開網址時優先用它
pub fn is_ready() -> bool {
    logged_in_user().is_some()
}

/// 「🔌 公開網址」分頁要的狀態
#[tauri::command]
pub async fn devtunnel_status() -> Value {
    tauri::async_runtime::spawn_blocking(|| {
        let user = logged_in_user();
        json!({ "installed": find_binary().is_some(), "canInstall": DOWNLOAD.is_some(), "loggedIn": user.is_some(), "user": user })
    })
    .await
    .unwrap_or_else(|_| json!({ "installed": false, "canInstall": false, "loggedIn": false, "user": null }))
}

fn install() -> Result<PathBuf, String> {
    if let Some(found) = find_binary() {
        return Ok(found);
    }
    let Some(pinned) = &DOWNLOAD else {
        return Err("這個平台要自己安裝 devtunnel（例如 brew install devtunnel）".to_string());
    };
    let target = local_binary().ok_or("找不到小程式資料夾")?;
    let folder = target.parent().ok_or("找不到小程式資料夾")?;
    std::fs::create_dir_all(folder).map_err(|e| e.to_string())?;
    let download = folder.join("devtunnel.download");
    verified_download::download(DownloadTo { pinned, destination: &download }).map_err(|e| format!("devtunnel：{e}"))?;
    // 下載回來的檔案沒有執行權限
    #[cfg(unix)]
    std::fs::set_permissions(&download, std::os::unix::fs::PermissionsExt::from_mode(0o755)).map_err(|e| format!("devtunnel 設不了執行權限：{e}"))?;
    std::fs::rename(&download, &target).map_err(|e| format!("放不進小程式資料夾：{e}"))?;
    Ok(target)
}

/// 「Browse to https://github.com/login/device and enter the code: 663B-3300」→（網址, 代碼）
fn device_code_in(line: &str) -> Option<(String, String)> {
    let url = line.split_whitespace().find(|word| word.starts_with("https://"))?.trim_end_matches(|c: char| !c.is_ascii_alphanumeric() && c != '/');
    let code = line.rsplit("code:").next().filter(|_| line.contains("code:"))?.trim();
    (!code.is_empty()).then(|| (url.to_string(), code.to_string()))
}

fn cancel_login() {
    if let Ok(mut login) = LOGIN.lock() {
        if let Some(mut child) = login.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// 開始用 GitHub 登入（還沒有 devtunnel 就先下載）：回傳要打開的網址和要輸入的代碼；接著呼叫 devtunnel_login_wait 等使用者完成
#[tauri::command]
pub async fn devtunnel_login_start() -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(|| {
        cancel_login();
        let binary = install()?;
        let mut command = Command::new(binary);
        command.args(["user", "login", "--github", "--use-device-code-auth"]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = quiet(&mut command).spawn().map_err(|e| format!("無法執行 devtunnel：{e}"))?;
        let (sender, receiver) = mpsc::channel::<Result<(String, String), String>>();
        let stdout = child.stdout.take().ok_or("讀不到 devtunnel 的輸出")?;
        let stderr = child.stderr.take().ok_or("讀不到 devtunnel 的輸出")?;
        // 兩邊都一直讀到結束，不然緩衝區寫滿 devtunnel 會卡住；拿到代碼就交出去，沒拿到就交出最後一行當原因
        [Box::new(stdout) as Box<dyn std::io::Read + Send>, Box::new(stderr)].into_iter().for_each(|stream| {
            let sender = sender.clone();
            std::thread::spawn(move || {
                let mut last_line = String::new();
                for line in BufReader::new(stream).lines().map_while(Result::ok) {
                    match device_code_in(&line) {
                        Some(found) => {
                            let _ = sender.send(Ok(found));
                        }
                        None if !line.trim().is_empty() => last_line = line,
                        None => {}
                    }
                }
                if !last_line.is_empty() {
                    let _ = sender.send(Err(last_line));
                }
            });
        });
        drop(sender);
        match receiver.recv_timeout(LOGIN_CODE_TIMEOUT) {
            Ok(Ok((url, code))) => {
                *LOGIN.lock().map_err(|e| e.to_string())? = Some(child);
                Ok(json!({ "url": url, "code": code }))
            }
            failure => {
                let _ = child.kill();
                let _ = child.wait();
                Err(match failure {
                    Ok(Err(last_line)) => format!("devtunnel 沒有給登入代碼：{last_line}"),
                    _ => "等不到 devtunnel 的登入代碼".to_string(),
                })
            }
        }
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 等使用者在瀏覽器輸入代碼、完成登入（devtunnel 自己會等，代碼過期就結束）。回傳登入的帳號
#[tauri::command]
pub async fn devtunnel_login_wait() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let child = LOGIN.lock().map_err(|e| e.to_string())?.take();
        let mut child = child.ok_or("沒有進行中的登入")?;
        let _ = child.wait();
        logged_in_user().ok_or_else(|| "沒有登入成功（取消了，或代碼過期了）".to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 使用者按了取消：不再等這次登入
#[tauri::command]
pub async fn devtunnel_login_cancel() {
    let _ = tauri::async_runtime::spawn_blocking(cancel_login).await;
}

/// 登出（換帳號或不想再用時）
#[tauri::command]
pub async fn devtunnel_logout() -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(|| {
        let binary = find_binary().ok_or("沒有 devtunnel")?;
        let mut command = Command::new(binary);
        command.args(["user", "logout"]).stdin(Stdio::null());
        quiet(&mut command).output().map(|_| ()).map_err(|e| format!("無法執行 devtunnel：{e}"))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// devtunnel host 的一行輸出裡的公開網址（「Connect via browser: https://xxxx-5173.jpe1.devtunnels.ms, …」）；
/// 「Inspect network activity」那個 -inspect 網址不算
fn url_in(line: &str) -> Option<String> {
    line.split_whitespace()
        .map(|word| word.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '/' && c != ':' && c != '.' && c != '-'))
        .find(|word| word.starts_with("https://") && word.contains(URL_MARKER) && !word.contains("-inspect"))
        .map(|word| word.trim_end_matches('/').to_string())
}

/// `devtunnel list --json` 裡的一條通道
#[derive(Debug, PartialEq)]
struct Listed {
    id: String,
    labels: Vec<String>,
    host_connections: u64,
}

fn parse_list(json_text: &str) -> Result<Vec<Listed>, String> {
    let value: Value = serde_json::from_str(json_text.trim()).map_err(|_| format!("看不懂 devtunnel list 的結果：{}", json_text.trim()))?;
    let tunnels = value.get("tunnels").and_then(Value::as_array).ok_or("devtunnel list 的結果沒有 tunnels")?;
    Ok(tunnels
        .iter()
        .filter_map(|tunnel| {
            Some(Listed {
                id: tunnel.get("tunnelId")?.as_str()?.to_string(),
                labels: tunnel.get("labels").and_then(Value::as_array).map(|labels| labels.iter().filter_map(Value::as_str).map(str::to_string).collect()).unwrap_or_default(),
                host_connections: tunnel.get("hostConnections").and_then(Value::as_u64).unwrap_or(0),
            })
        })
        .collect())
}

/// 可以刪的孤兒：小程式建的、而且沒有主機連著（純計算）
fn orphan_ids(listed: &[Listed]) -> Vec<String> {
    listed.iter().filter(|tunnel| tunnel.host_connections == 0 && tunnel.labels.iter().any(|label| label == APP_LABEL)).map(|tunnel| tunnel.id.clone()).collect()
}

/// 帳號上的通道已經滿了就回給使用者看的原因（純計算）
fn limit_refusal(listed: &[Listed]) -> Option<String> {
    if listed.len() < ACCOUNT_TUNNEL_LIMIT {
        return None;
    }
    let others = listed.iter().filter(|tunnel| !tunnel.labels.iter().any(|label| label == APP_LABEL)).count();
    Some(format!(
        "Dev Tunnels 帳號最多 {ACCOUNT_TUNNEL_LIMIT} 條通道，目前已經有 {} 條（其中 {others} 條不是小程式建的，例如 VS Code 或別台電腦），建不了新的。先關掉用不到的公開網址，或用 devtunnel delete 刪掉不要的通道",
        listed.len()
    ))
}

fn list() -> Result<Vec<Listed>, String> {
    let binary = find_binary().ok_or("沒有 devtunnel")?;
    let mut command = Command::new(binary);
    command.args(["list", "--json"]).stdin(Stdio::null());
    let output = quiet(&mut command).output().map_err(|e| format!("無法執行 devtunnel：{e}"))?;
    parse_list(&String::from_utf8_lossy(&output.stdout))
}

const DELETE_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(10);

/// 刪掉一條通道（已經不在的也當作成功）
pub fn delete(id: &str) {
    let Some(binary) = find_binary() else {
        return;
    };
    let mut command = Command::new(binary);
    command.args(["delete", id, "--force"]).stdin(Stdio::null());
    // 結束程式時也會呼叫：斷網或 CLI 卡住不能讓程式永遠退不出去，所以有逾時
    command.stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = match quiet(&mut command).spawn() {
        Ok(child) => child,
        Err(e) => return eprintln!("[devtunnels] 刪不掉通道 {id}：{e}"),
    };
    let started = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if !status.success() => return eprintln!("[devtunnels] 刪不掉通道 {id}（結束碼 {status}）"),
            Ok(Some(_)) => return,
            Ok(None) if started.elapsed() > DELETE_TIMEOUT => {
                let _ = child.kill();
                return eprintln!("[devtunnels] 刪除通道 {id} 逾時，已放棄");
            }
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(100)),
            Err(e) => return eprintln!("[devtunnels] 刪不掉通道 {id}：{e}"),
        }
    }
}

/// 刪掉小程式以前留下的孤兒通道（啟動時呼叫；沒有 devtunnel 或沒登入就什麼都不做）
pub fn clean_orphans() {
    if find_binary().is_none() {
        return;
    }
    match list() {
        Ok(listed) => orphan_ids(&listed).iter().for_each(|id| delete(id)),
        Err(e) => eprintln!("[devtunnels] 沒辦法清孤兒通道：{e}"),
    }
}

/// 建之前：先清孤兒，再確認帳號還有空位
fn ensure_account_room() -> Result<(), String> {
    let listed = list()?;
    let orphans = orphan_ids(&listed);
    orphans.iter().for_each(|id| delete(id));
    let remaining: Vec<Listed> = listed.into_iter().filter(|tunnel| !orphans.contains(&tunnel.id)).collect();
    limit_refusal(&remaining).map_or(Ok(()), Err)
}

/// 從公開網址推回通道 id：https://sneaky-fog-2s35nq7-5173.jpe1.devtunnels.ms → sneaky-fog-2s35nq7.jpe1
fn tunnel_id_of(url: &str, port: u16) -> Option<String> {
    let host = url.trim_start_matches("https://");
    let (first, rest) = host.split_once('.')?;
    let name = first.strip_suffix(&format!("-{port}"))?;
    let cluster = rest.strip_suffix(URL_MARKER)?;
    (!name.is_empty() && !cluster.is_empty()).then(|| format!("{name}.{cluster}"))
}

/// devtunnel 沒給網址就結束時，把它最後說的話變成看得懂的原因
fn explain_failure(last_line: &str) -> String {
    if last_line.to_ascii_lowercase().contains("rate limit") {
        return format!("Dev Tunnels 說要求太頻繁，約一分鐘後再試（{last_line}）");
    }
    format!("Dev Tunnels 沒有給網址：{last_line}")
}

/// 開一條 Dev Tunnels 通道接到本機的 port，等它印出網址。回傳（程序, 網址, 通道 id；關掉時要用它刪通道）
/// before_create：確認帳號有空位之後、真的建通道之前呼叫（記錄建立時間的防呆），回 Err 就不建
pub fn start(port: u16, before_create: impl FnOnce() -> Result<(), String>) -> Result<(Child, String, Option<String>), String> {
    let binary = find_binary().ok_or("沒有 devtunnel")?;
    ensure_account_room()?;
    before_create()?;
    let mut command = Command::new(binary);
    command
        .args(["host", "--port-numbers", &port.to_string(), "--allow-anonymous", "--expiration", EXPIRATION, "--labels", APP_LABEL])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = quiet(&mut command).spawn().map_err(|e| format!("無法啟動 devtunnel：{e}"))?;
    let (sender, receiver) = mpsc::channel::<Result<String, String>>();
    // stdout、stderr 都要一直讀掉，不然寫滿緩衝區會卡住；網址在 stdout，錯誤可能在任一邊
    let stdout = child.stdout.take().ok_or("讀不到 devtunnel 的輸出")?;
    let stderr = child.stderr.take().ok_or("讀不到 devtunnel 的輸出")?;
    [Box::new(stdout) as Box<dyn std::io::Read + Send>, Box::new(stderr)].into_iter().for_each(|stream| {
        let sender = sender.clone();
        std::thread::spawn(move || {
            let mut last_line = String::new();
            let mut has_url = false;
            for line in BufReader::new(stream).lines().map_while(Result::ok) {
                if let Some(url) = url_in(&line) {
                    has_url = true;
                    let _ = sender.send(Ok(url));
                } else if !line.trim().is_empty() {
                    last_line = line;
                }
            }
            if !has_url && !last_line.is_empty() {
                let _ = sender.send(Err(last_line));
            }
        });
    });
    drop(sender);
    let failure = match receiver.recv_timeout(URL_TIMEOUT) {
        Ok(Ok(url)) => {
            let id = tunnel_id_of(&url, port);
            return Ok((child, url, id));
        }
        Ok(Err(last_line)) => explain_failure(&last_line),
        Err(_) => "等不到 Dev Tunnels 的網址".to_string(),
    };
    let _ = child.kill();
    let _ = child.wait();
    Err(failure)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_browser_url_not_the_inspect_one() {
        assert_eq!(
            url_in("Connect via browser: https://abc12x-5173.jpe1.devtunnels.ms, https://abc12x.jpe1.devtunnels.ms:5173").as_deref(),
            Some("https://abc12x-5173.jpe1.devtunnels.ms")
        );
        assert_eq!(url_in("Inspect network activity: https://abc12x-5173-inspect.jpe1.devtunnels.ms"), None);
        assert_eq!(url_in("Hosting port: 5173"), None);
    }

    #[test]
    fn tunnel_id_comes_from_the_url() {
        assert_eq!(tunnel_id_of("https://sneaky-fog-2s35nq7-5173.jpe1.devtunnels.ms", 5173).as_deref(), Some("sneaky-fog-2s35nq7.jpe1"));
        assert_eq!(tunnel_id_of("https://sneaky-fog-2s35nq7-5173.jpe1.devtunnels.ms", 80), None);
        assert_eq!(tunnel_id_of("https://example.com", 5173), None);
    }

    fn listed(id: &str, labels: &[&str], host_connections: u64) -> Listed {
        Listed { id: id.to_string(), labels: labels.iter().map(|label| label.to_string()).collect(), host_connections }
    }

    #[test]
    fn reads_the_tunnel_list() {
        let text = r#"{ "tunnels": [ { "tunnelId": "a.jpe1", "hostConnections": 1, "labels": ["pixel-agents-app"] }, { "tunnelId": "b.jpe1", "labels": [] } ] }"#;
        assert_eq!(parse_list(text), Ok(vec![listed("a.jpe1", &["pixel-agents-app"], 1), listed("b.jpe1", &[], 0)]));
        assert!(parse_list("Not logged in").is_err());
    }

    #[test]
    fn only_idle_app_tunnels_are_orphans() {
        let tunnels = [
            listed("ours-idle.jpe1", &[APP_LABEL], 0),
            listed("ours-hosted.jpe1", &[APP_LABEL], 1),
            listed("vscode.jpe1", &["vscode-port-forward"], 0),
            listed("unlabeled.jpe1", &[], 0),
        ];
        assert_eq!(orphan_ids(&tunnels), vec!["ours-idle.jpe1".to_string()]);
    }

    #[test]
    fn full_account_is_explained() {
        let nine: Vec<Listed> = (0..9).map(|i| listed(&format!("t{i}"), &[APP_LABEL], 1)).collect();
        assert_eq!(limit_refusal(&nine), None);
        let ten: Vec<Listed> = nine.into_iter().chain([listed("vscode", &["vscode-port-forward"], 0)]).collect();
        assert!(limit_refusal(&ten).is_some_and(|reason| reason.contains("目前已經有 10 條") && reason.contains("其中 1 條不是小程式建的")));
    }

    #[test]
    fn rate_limit_is_readable() {
        assert!(explain_failure("Rate limit exceeded. Please wait about a minute and try again.").contains("約一分鐘後再試"));
        assert_eq!(explain_failure("boom"), "Dev Tunnels 沒有給網址：boom");
    }

    #[test]
    fn reads_the_device_code() {
        assert_eq!(
            device_code_in("Browse to https://github.com/login/device and enter the code: 663B-3300"),
            Some(("https://github.com/login/device".to_string(), "663B-3300".to_string()))
        );
        assert_eq!(device_code_in("Logged in as octocat using GitHub."), None);
    }

    #[test]
    fn reads_the_login_status() {
        assert_eq!(login_of(r#"{ "status": "Not logged in" }"#), None);
        assert_eq!(login_of(r#"{ "status": "Logged in", "username": "octocat" }"#).as_deref(), Some("octocat"));
        assert_eq!(login_of(r#"{ "status": "Logged in as octocat using GitHub." }"#).as_deref(), Some("octocat using GitHub."));
        assert_eq!(login_of("not json"), None);
    }
}
