//! 伺服器登記檔：`server/src/serverConfig.ts`、`server.ts` 的登記檔讀寫，以及 hook 程式讀登記檔的
//! `providers/hook/claude/hooks/serverRegistry.ts`（讀的那一半；POST 在 hook 程式裡）。
//!
//! 為什麼還要寫：Claude 執行的 hook 程式（`pixel-agents-hook`）是另一個程序，靠
//! `~/.pixel-agents/servers/<pid>-<port>.json`（優先）與 `~/.pixel-agents/server.json`（後備）找到 server 的埠與 token。
//! 工坊本體 `src/main.rs` 的 `clear_stale_server_records` 也認得這兩種檔案。格式（欄位名、2 格縮排）跟 Node 版相同。
//!
//! 沒搬的：「已有相同設定的 server 在跑就沿用」（Node 讓第二個 `npx pixel-agents` 共用第一個）。Rust server
//! 住在工坊程序裡，一個工坊一個 server，不沿用別人的；`standalone` 欄位照寫（格式相容），但不拿來比對。
//!
//! 檔案 I/O 是同步的：server 在啟動、關閉時各呼叫一次（放進 `spawn_blocking`），hook 程式本來就是一次性的同步程序。

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::constants::{MAX_PORT, MIN_PORT, SERVER_REGISTRY_PROTOCOL_VERSION};
use super::paths::AppPaths;
use super::token::{write_private_file, PrivateFile};

/// hook 程式聯絡 server 需要的最少欄位（舊式 server.json 也有這些）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerTarget {
    pub port: u16,
    pub pid: u32,
    pub token: String,
    /// 除錯用：環境變數不一定傳得到 Claude 開的 hook 程序，所以把 PIXEL_AGENTS_DEBUG_LOG 的路徑寫在這裡轉交。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub debug_log: Option<String>,
}

/// 啟動時的存取設定（Node 拿來比對能不能沿用；這裡只為了格式相容而寫）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StandaloneAccess {
    pub terminal: bool,
    pub host: String,
    pub allowed_hosts: Vec<String>,
}

/// 一筆完整的登記。欄位順序跟 Node 寫出的 JSON 相同。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerConfig {
    pub port: u16,
    pub pid: u32,
    pub token: String,
    pub started_at: u64,
    pub serves_spa: bool,
    pub protocol: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub standalone: Option<StandaloneAccess>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub debug_log: Option<String>,
}

impl ServerConfig {
    pub fn target(&self) -> ServerTarget {
        ServerTarget { port: self.port, pid: self.pid, token: self.token.clone(), debug_log: self.debug_log.clone() }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewServerConfig {
    pub port: u16,
    pub pid: u32,
    pub token: String,
    pub started_at: u64,
    pub debug_log: Option<String>,
}

/// 工坊的 server 一律是 standalone、綁 127.0.0.1、有終端機。
pub fn standalone_server_config(input: NewServerConfig) -> ServerConfig {
    ServerConfig {
        port: input.port,
        pid: input.pid,
        token: input.token,
        started_at: input.started_at,
        serves_spa: true,
        protocol: SERVER_REGISTRY_PROTOCOL_VERSION,
        standalone: Some(StandaloneAccess { terminal: true, host: "127.0.0.1".into(), allowed_hosts: Vec::new() }),
        debug_log: input.debug_log,
    }
}

// ── 驗證（純函式，跟 TS 的 isServerTarget／isServerConfig 同規則）──

/// JS 的 Number.isSafeInteger：整數值（`3100.0` 也算）且在 ±(2^53-1) 內。
fn safe_integer(value: Option<&Value>) -> Option<i64> {
    const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;
    let number = value?.as_f64()?;
    (number.fract() == 0.0 && number.abs() <= MAX_SAFE_INTEGER).then_some(number as i64)
}

pub fn is_server_target(value: &Value) -> bool {
    let Some(object) = value.as_object() else { return false };
    let port_ok = safe_integer(object.get("port")).is_some_and(|p| (i64::from(MIN_PORT)..=i64::from(MAX_PORT)).contains(&p));
    let pid_ok = safe_integer(object.get("pid")).is_some_and(|p| p > 0 && p <= i64::from(u32::MAX));
    let token_ok = object.get("token").and_then(Value::as_str).is_some_and(|t| !t.is_empty());
    let debug_ok = object.get("debugLog").is_none_or(Value::is_string);
    port_ok && pid_ok && token_ok && debug_ok
}

fn is_standalone_access(value: &Value) -> bool {
    let Some(object) = value.as_object() else { return false };
    object.get("terminal").is_some_and(Value::is_boolean)
        && object.get("host").is_some_and(Value::is_string)
        && object.get("allowedHosts").and_then(Value::as_array).is_some_and(|hosts| hosts.iter().all(Value::is_string))
}

pub fn is_server_config(value: &Value) -> bool {
    let Some(object) = value.as_object().filter(|_| is_server_target(value)) else { return false };
    safe_integer(object.get("startedAt")).is_some_and(|t| t >= 0)
        && object.get("servesSpa").is_some_and(Value::is_boolean)
        && object.get("protocol").and_then(Value::as_f64) == Some(f64::from(SERVER_REGISTRY_PROTOCOL_VERSION))
        && object.get("standalone").is_none_or(is_standalone_access)
}

/// 驗證過才轉型，免得 `3100.0` 這類 JS 合法、serde 不收的數字讓整筆被丟掉。
fn parse_server_config(value: &Value) -> Option<ServerConfig> {
    if !is_server_config(value) {
        return None;
    }
    let object = value.as_object()?;
    Some(ServerConfig {
        port: u16::try_from(safe_integer(object.get("port"))?).ok()?,
        pid: u32::try_from(safe_integer(object.get("pid"))?).ok()?,
        token: object.get("token")?.as_str()?.to_owned(),
        started_at: u64::try_from(safe_integer(object.get("startedAt"))?).ok()?,
        serves_spa: object.get("servesSpa")?.as_bool()?,
        protocol: SERVER_REGISTRY_PROTOCOL_VERSION,
        standalone: object.get("standalone").and_then(|s| serde_json::from_value(s.clone()).ok()),
        debug_log: object.get("debugLog").and_then(Value::as_str).map(str::to_owned),
    })
}

fn parse_server_target(value: &Value) -> Option<ServerTarget> {
    if !is_server_target(value) {
        return None;
    }
    let object = value.as_object()?;
    Some(ServerTarget {
        port: u16::try_from(safe_integer(object.get("port"))?).ok()?,
        pid: u32::try_from(safe_integer(object.get("pid"))?).ok()?,
        token: object.get("token")?.as_str()?.to_owned(),
        debug_log: object.get("debugLog").and_then(Value::as_str).map(str::to_owned),
    })
}

// ── 檔案 ──

fn registry_file(paths: &AppPaths, config: &ServerConfig) -> PathBuf {
    // pid＋port：同一程序開兩個 server（測試會）也不會互蓋。
    paths.servers_dir().join(format!("{}-{}.json", config.pid, config.port))
}

fn pretty_json(config: &ServerConfig) -> String {
    // 衍生的 Serialize、欄位都是字串／數字／布林，序列化不會失敗。
    serde_json::to_string_pretty(config).expect("ServerConfig 一定能序列化")
}

/// 啟動時寫：舊式 server.json（後備）＋自己的登記檔。兩個都寫，任一個寫不進去就回錯（hook 會找不到 server）。
pub fn write_registry(paths: &AppPaths, config: &ServerConfig) -> io::Result<()> {
    let contents = pretty_json(config);
    write_private_file(PrivateFile { path: &paths.server_json(), contents: &contents })?;
    write_private_file(PrivateFile { path: &registry_file(paths, config), contents: &contents })
}

/// 關閉時刪：只刪自己的。server.json 只在裡面的 pid 是自己時才刪（別的 server 可能已經接手這個指標）。
pub fn delete_own_registry(paths: &AppPaths, config: &ServerConfig) -> io::Result<()> {
    let legacy = paths.server_json();
    let owns_legacy = read_json(&legacy).and_then(|v| parse_server_target(&v)).is_some_and(|t| t.pid == config.pid);
    if owns_legacy {
        remove_if_exists(&legacy)?;
    }
    remove_if_exists(&registry_file(paths, config))
}

fn remove_if_exists(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

fn read_json(path: &Path) -> Option<Value> {
    serde_json::from_str(&fs::read_to_string(path).ok()?).ok()
}

/// 讀登記資料夾：活著的登記。`prune` 時刪掉壞掉的與程序已經結束的（server 啟動時做；hook 程式只讀不刪）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RegistryRead {
    ReadOnly,
    Prune,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkippedEntry {
    pub file: String,
    pub reason: SkipReason,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SkipReason {
    Malformed,
    DeadPid(u32),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RegistryScan {
    pub live: Vec<ServerConfig>,
    /// 給 hook 程式的除錯紀錄用。
    pub skipped: Vec<SkippedEntry>,
}

pub fn read_registry(paths: &AppPaths, mode: RegistryRead) -> RegistryScan {
    let dir = paths.servers_dir();
    // 資料夾還不存在＝沒有任何 server 登記過。
    let Ok(entries) = fs::read_dir(&dir) else { return RegistryScan::default() };
    let files: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|e| e.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "json"))
        .collect();
    files.into_iter().fold(RegistryScan::default(), |mut scan, path| {
        let file = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let verdict = read_json(&path)
            .and_then(|value| parse_server_config(&value))
            .ok_or(SkipReason::Malformed)
            .and_then(|config| if is_process_alive(config.pid) { Ok(config) } else { Err(SkipReason::DeadPid(config.pid)) });
        match verdict {
            Ok(config) => scan.live.push(config),
            Err(reason) => {
                if mode == RegistryRead::Prune {
                    // 刪不掉（被別人刪了、權限）不影響啟動；下一次啟動會再試。
                    if let Err(error) = remove_if_exists(&path) {
                        eprintln!("[Pixel Agents] 清不掉過期的登記檔 {}：{error}", path.display());
                    }
                }
                scan.skipped.push(SkippedEntry { file, reason });
            }
        }
        scan
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LiveServers {
    Found(Vec<ServerTarget>),
    /// 沒有活著的登記、server.json 也讀不到或格式不對。
    None { reason: String },
}

/// hook 程式要送去的 server：所有活著的登記，沒有就退回 server.json。
pub fn live_servers(paths: &AppPaths) -> (LiveServers, RegistryScan) {
    let scan = read_registry(paths, RegistryRead::ReadOnly);
    if !scan.live.is_empty() {
        return (LiveServers::Found(scan.live.iter().map(ServerConfig::target).collect()), scan);
    }
    let legacy = paths.server_json();
    let result = match fs::read_to_string(&legacy) {
        Err(error) => LiveServers::None { reason: error.to_string() },
        Ok(text) => match serde_json::from_str::<Value>(&text).ok().and_then(|v| parse_server_target(&v)) {
            Some(target) => LiveServers::Found(vec![target]),
            None => LiveServers::None { reason: "invalid legacy server config".into() },
        },
    };
    (result, scan)
}

// ── 程序是否還活著 ──

/// 跟 Node 的 `process.kill(pid, 0)` 一樣只是盡力而為：PID 被重用時誤判為活著，只會多一次失敗的 POST。
#[cfg(windows)]
pub fn is_process_alive(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    // SAFETY：OpenProcess 失敗回 null（不關閉）；成功的 handle 在這個函式內用完就關。
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            // 拒絕存取代表程序存在但不是我們的（Node 的 kill(pid, 0) 在這種情況也算活著）。
            return std::io::Error::last_os_error().raw_os_error() == Some(windows_sys::Win32::Foundation::ERROR_ACCESS_DENIED as i32);
        }
        let mut code: u32 = 0;
        let ok = GetExitCodeProcess(handle, &mut code) != 0;
        CloseHandle(handle);
        ok && code == STILL_ACTIVE as u32
    }
}

#[cfg(unix)]
pub fn is_process_alive(pid: u32) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else { return false };
    // SAFETY：signal 0 不送任何訊號，只檢查程序是否存在與權限。
    let result = unsafe { libc::kill(pid, 0) };
    result == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn temp_paths() -> (tempfile::TempDir, AppPaths) {
        let dir = tempfile::tempdir().expect("建得了暫存資料夾");
        let paths = AppPaths::new(dir.path().to_path_buf());
        (dir, paths)
    }

    fn config(pid: u32, port: u16) -> ServerConfig {
        standalone_server_config(NewServerConfig { port, pid, token: "tok-123".into(), started_at: 1_700_000_000_000, debug_log: None })
    }

    /// 一定不存在的 PID（Windows 的 PID 是 4 的倍數，unix 的 pid_max 遠小於它）。
    const DEAD_PID: u32 = 0x7fff_fff3;

    #[test]
    fn server_target_validation_matches_node() {
        assert!(is_server_target(&json!({ "port": 3100, "pid": 1, "token": "t" })));
        assert!(is_server_target(&json!({ "port": 3100.0, "pid": 1, "token": "t", "debugLog": "/x" })));
        assert!(!is_server_target(&json!({ "port": 0, "pid": 1, "token": "t" })));
        assert!(!is_server_target(&json!({ "port": 65536, "pid": 1, "token": "t" })));
        assert!(!is_server_target(&json!({ "port": 3100.5, "pid": 1, "token": "t" })));
        assert!(!is_server_target(&json!({ "port": 3100, "pid": 0, "token": "t" })));
        assert!(!is_server_target(&json!({ "port": 3100, "pid": 1, "token": "" })));
        assert!(!is_server_target(&json!({ "port": 3100, "pid": 1, "token": "t", "debugLog": 3 })));
        assert!(!is_server_target(&json!([3100])));
    }

    #[test]
    fn server_config_validation_matches_node() {
        let valid = serde_json::to_value(config(5, 3100)).expect("可序列化");
        assert!(is_server_config(&valid));
        let without_standalone = json!({ "port": 1, "pid": 1, "token": "t", "startedAt": 0, "servesSpa": false, "protocol": 1 });
        assert!(is_server_config(&without_standalone));
        let mut wrong_protocol = without_standalone.clone();
        wrong_protocol["protocol"] = json!(2);
        assert!(!is_server_config(&wrong_protocol));
        let mut bad_access = without_standalone.clone();
        bad_access["standalone"] = json!({ "terminal": true, "host": "h", "allowedHosts": [1] });
        assert!(!is_server_config(&bad_access));
        let mut negative_start = without_standalone;
        negative_start["startedAt"] = json!(-1);
        assert!(!is_server_config(&negative_start));
    }

    #[test]
    fn written_json_has_the_node_shape() {
        let text = pretty_json(&config(42, 3100));
        assert_eq!(
            text,
            "{\n  \"port\": 3100,\n  \"pid\": 42,\n  \"token\": \"tok-123\",\n  \"startedAt\": 1700000000000,\n  \"servesSpa\": true,\n  \"protocol\": 1,\n  \"standalone\": {\n    \"terminal\": true,\n    \"host\": \"127.0.0.1\",\n    \"allowedHosts\": []\n  }\n}"
        );
    }

    #[test]
    fn write_read_and_delete_own_entries() {
        let (_dir, paths) = temp_paths();
        let mine = config(std::process::id(), 3100);
        write_registry(&paths, &mine).expect("寫得進去");
        assert!(paths.server_json().exists());
        let (servers, _) = live_servers(&paths);
        assert_eq!(servers, LiveServers::Found(vec![mine.target()]));
        delete_own_registry(&paths, &mine).expect("刪得掉");
        assert!(!paths.server_json().exists());
        assert!(read_registry(&paths, RegistryRead::ReadOnly).live.is_empty());
    }

    #[test]
    fn never_deletes_another_servers_legacy_pointer() {
        let (_dir, paths) = temp_paths();
        let other = config(std::process::id().wrapping_add(1), 3200);
        write_registry(&paths, &other).expect("寫得進去");
        let mine = config(std::process::id(), 3100);
        delete_own_registry(&paths, &mine).expect("沒東西可刪也不算錯");
        assert!(paths.server_json().exists());
    }

    #[test]
    fn dead_and_malformed_entries_are_skipped_and_pruned_only_on_request() {
        let (_dir, paths) = temp_paths();
        let live = config(std::process::id(), 3100);
        write_registry(&paths, &live).expect("寫得進去");
        let dead = config(DEAD_PID, 3101);
        write_private_file(PrivateFile { path: &registry_file(&paths, &dead), contents: &pretty_json(&dead) }).expect("寫得進去");
        let garbage = paths.servers_dir().join("garbage.json");
        fs::write(&garbage, "{ not json").expect("寫得進去");

        let read_only = read_registry(&paths, RegistryRead::ReadOnly);
        assert_eq!(read_only.live, vec![live.clone()]);
        assert_eq!(read_only.skipped.len(), 2);
        assert!(garbage.exists());

        let pruned = read_registry(&paths, RegistryRead::Prune);
        assert_eq!(pruned.live, vec![live]);
        assert!(!garbage.exists());
        assert!(!registry_file(&paths, &dead).exists());
    }

    #[test]
    fn falls_back_to_legacy_server_json() {
        let (_dir, paths) = temp_paths();
        let legacy = json!({ "port": 3100, "pid": DEAD_PID, "token": "old" });
        write_private_file(PrivateFile { path: &paths.server_json(), contents: &legacy.to_string() }).expect("寫得進去");
        let (servers, _) = live_servers(&paths);
        assert_eq!(servers, LiveServers::Found(vec![ServerTarget { port: 3100, pid: DEAD_PID, token: "old".into(), debug_log: None }]));
    }

    #[test]
    fn no_servers_at_all() {
        let (_dir, paths) = temp_paths();
        assert!(matches!(live_servers(&paths).0, LiveServers::None { .. }));
    }

    #[test]
    fn this_process_is_alive_and_a_bogus_pid_is_not() {
        assert!(is_process_alive(std::process::id()));
        assert!(!is_process_alive(DEAD_PID));
    }
}
