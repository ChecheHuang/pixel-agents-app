//! Claude 執行的 hook／狀態列程式的邏輯（`src/bin/pixel_agents_hook.rs` 只負責讀 stdin、參數與結束碼）：
//! `claude/hooks/claude-hook.ts`、`claude/hooks/claude-statusline.ts`、`claude/hooks/serverRegistry.ts` 的 POST。
//!
//! 全部是同步的（標準函式庫）：這支程式每個 hook 事件、每次狀態列重畫都會啟動一次，不要拉 tokio 進來。
//! 任何失敗都安靜地吞掉並以 0 結束（狀態列模式例外：回傳被包住的指令的結束碼）——Claude 不能因為工坊沒開而報錯或變慢。
//! 除錯：`PIXEL_AGENTS_DEBUG_LOG` 有設（或登記檔的 `debugLog` 有值）時，每個結束點附加一行 `<時間> HOOKSCRIPT ...`。

use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus, Stdio};
use std::time::Duration;

use base64::Engine;
use serde_json::{Map, Value};

use crate::core::constants::{HOOK_API_PREFIX, USAGE_API_PREFIX};
use crate::core::paths::AppPaths;
use crate::core::registry::{live_servers, LiveServers, ServerTarget, SkipReason};

/// 每個 server 的 hook POST 逾時。
pub const HOOK_POST_TIMEOUT_MS: u64 = 2_000;
/// 狀態列的用量 POST 逾時（遠小於狀態列的重畫間隔）。
pub const USAGE_POST_TIMEOUT_MS: u64 = 1_000;
/// 狀態列模式包住使用者指令的參數（跟 Node 版相同）。
pub const STATUSLINE_WRAP_FLAG: &str = "--wrap";
/// 除錯紀錄的環境變數（跟 Node 版相同）。
pub const DEBUG_LOG_ENV: &str = "PIXEL_AGENTS_DEBUG_LOG";
/// 被包住的指令啟動不了、或被訊號結束時回報的結束碼（Node 版也是 1）。
const WRAPPED_FAILURE_EXIT: i32 = 1;
/// 回應的狀態列最長讀多少（`HTTP/1.1 200 OK\r\n` 遠小於它）。
const STATUS_LINE_MAX_BYTES: usize = 1_024;
/// session id 在除錯紀錄裡只顯示前幾個字（跟 Node 的 slice(0, 8) 一樣）。
const SESSION_ID_LOG_CHARS: usize = 8;

/// 除錯紀錄。沒有路徑時什麼都不做（零成本）；寫不進去也不能影響 hook。
#[derive(Debug, Clone, Default)]
pub struct HookDebug {
    path: Option<PathBuf>,
}

impl HookDebug {
    pub fn from_env() -> Self {
        Self { path: std::env::var_os(DEBUG_LOG_ENV).filter(|v| !v.is_empty()).map(PathBuf::from) }
    }

    /// 環境變數不一定傳得到 Claude 開的程序（例如 VS Code 終端機設定 inheritEnv:false），
    /// 所以讀完登記檔後改用 server 寫在登記檔裡的路徑。
    fn or_from_servers(self, servers: &[ServerTarget]) -> Self {
        if self.path.is_some() {
            return self;
        }
        Self { path: servers.iter().find_map(|s| s.debug_log.as_ref().filter(|p| !p.is_empty()).map(PathBuf::from)) }
    }

    pub fn log(&self, line: &str) {
        let Some(path) = &self.path else { return };
        let entry = format!("{} HOOKSCRIPT {line}\n", super::iso_time::now_iso());
        // 診斷用的紀錄失敗時沒有地方可以回報（stderr 會被 Claude 顯示成 hook 錯誤），只能放棄。
        let _ = OpenOptions::new().create(true).append(true).open(path).and_then(|mut f| f.write_all(entry.as_bytes()));
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ServerPost<'a> {
    /// 例如 `/api/hooks/claude`。
    pub path: &'a str,
    pub body: &'a str,
    pub timeout_ms: u64,
}

/// 最小的 HTTP/1.1 POST（純計算，方便測試）。Host 跟 Node 的 http.request 送的一樣，server 的 DNS rebinding 檢查才會過。
fn http_request(server: &ServerTarget, post: ServerPost<'_>) -> String {
    format!(
        "POST {} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nAuthorization: Bearer {}\r\nConnection: close\r\n\r\n{}",
        post.path,
        server.port,
        post.body.len(),
        server.token,
        post.body
    )
}

/// `HTTP/1.1 200 OK` → 200。
fn parse_status(line: &str) -> Option<u16> {
    let mut parts = line.split_whitespace();
    parts.next().filter(|v| v.starts_with("HTTP/"))?;
    parts.next()?.parse().ok()
}

/// 對一個 server 送 `POST`（`127.0.0.1:<port>`、`Authorization: Bearer <token>`、`Content-Type: application/json`）。
/// 用 `TcpStream::connect_timeout`＋讀寫逾時，寫最小的 HTTP/1.1 請求、讀到狀態列就好。回傳狀態碼（除錯紀錄用）。
pub fn post_to_server(server: &ServerTarget, post: ServerPost<'_>) -> io::Result<u16> {
    let timeout = Duration::from_millis(post.timeout_ms);
    let address = SocketAddr::from(([127, 0, 0, 1], server.port));
    let mut stream = TcpStream::connect_timeout(&address, timeout)?;
    stream.set_write_timeout(Some(timeout))?;
    stream.set_read_timeout(Some(timeout))?;
    stream.set_nodelay(true)?;
    stream.write_all(http_request(server, post).as_bytes())?;
    let mut received = Vec::new();
    let mut chunk = [0u8; 256];
    while !received.windows(2).any(|w| w == b"\r\n") && received.len() < STATUS_LINE_MAX_BYTES {
        let read = stream.read(&mut chunk)?;
        if read == 0 {
            break;
        }
        received.extend_from_slice(&chunk[..read]);
    }
    let text = String::from_utf8_lossy(&received);
    parse_status(text.lines().next().unwrap_or("")).ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "沒有 HTTP 狀態列"))
}

/// 一次送達：送到哪、帶什麼、在除錯紀錄裡叫什麼。
struct Delivery<'a> {
    path: &'a str,
    body: &'a str,
    label: &'a str,
    timeout_ms: u64,
    debug: &'a HookDebug,
}

/// 每個 server 一條執行緒平行送，全部送完（或逾時）才回來。一個 server 掛了不影響其他的。
fn deliver_to_all(servers: &[ServerTarget], delivery: &Delivery<'_>) {
    std::thread::scope(|scope| {
        servers.iter().for_each(|server| {
            scope.spawn(move || {
                let debug = delivery.debug;
                let label = delivery.label;
                debug.log(&format!("POST {label} port={}", server.port));
                let post = ServerPost { path: delivery.path, body: delivery.body, timeout_ms: delivery.timeout_ms };
                match post_to_server(server, post) {
                    Ok(status) => debug.log(&format!("POST-done {label} status={status} port={}", server.port)),
                    Err(error) if matches!(error.kind(), io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock) => {
                        debug.log(&format!("POST-timeout {label} port={}", server.port));
                    }
                    Err(error) => debug.log(&format!("POST-error {label} port={} err={error}", server.port)),
                }
            });
        });
    });
}

/// 要送去的 server；一個都沒有時記一行結束原因並回 None。
fn servers_for(paths: &AppPaths, debug: &HookDebug, label: &str) -> Option<Vec<ServerTarget>> {
    let (servers, scan) = live_servers(paths);
    scan.skipped.iter().for_each(|skipped| match &skipped.reason {
        SkipReason::Malformed => debug.log(&format!("registry-skip reason=malformed file={} err=invalid-server-config", skipped.file)),
        SkipReason::DeadPid(pid) => debug.log(&format!("registry-skip reason=dead-pid file={} pid={pid}", skipped.file)),
    });
    match servers {
        LiveServers::Found(found) => Some(found),
        LiveServers::None { reason } => {
            debug.log(&format!("exit reason=no-server-json {label} path={} err={reason}", paths.server_json().display()));
            None
        }
    }
}

/// 除錯紀錄的標籤：`event=<名稱> sid=<前 8 字>`。
fn hook_label(data: &Value) -> String {
    let event = data.get("hook_event_name").and_then(Value::as_str).unwrap_or("?");
    let sid: String = data
        .get("session_id")
        .and_then(Value::as_str)
        .map_or_else(|| "?".to_owned(), |s| s.chars().take(SESSION_ID_LOG_CHARS).collect());
    format!("event={event} sid={sid}")
}

/// hook 模式：stdin 的 JSON（解析不了就結束）原樣轉送給每個活著的 server（`core::registry::live_servers`），
/// 每個 server 一條執行緒平行送，全部送完（或逾時）才結束。
pub fn run_hook(paths: &AppPaths, stdin: &str) {
    let debug = HookDebug::from_env();
    // null 在 Node 版會在讀欄位時丟例外、什麼都不送；其他合法 JSON 都照送。
    let Some(data) = serde_json::from_str::<Value>(stdin).ok().filter(|v| !v.is_null()) else {
        debug.log("exit reason=bad-stdin");
        return;
    };
    let label = hook_label(&data);
    let Some(servers) = servers_for(paths, &debug, &label) else { return };
    let debug = debug.or_from_servers(&servers);
    let body = data.to_string();
    let path = format!("{HOOK_API_PREFIX}/claude");
    deliver_to_all(&servers, &Delivery { path: &path, body: &body, label: &label, timeout_ms: HOOK_POST_TIMEOUT_MS, debug: &debug });
}

pub struct RunStatusline<'a> {
    pub paths: &'a AppPaths,
    pub stdin: &'a str,
    /// `--wrap` 後面解出來的使用者指令（[`wrapped_command`]）。
    pub wrapped: Option<String>,
    pub cwd: &'a Path,
}

/// 狀態列模式：同時（1）把 stdin 交給使用者原本的狀態列指令（Windows `cmd /d /s /c`，其他 `/bin/sh -c`），
/// 它的 stdout／stderr 直接繼承、結束碼原樣回傳（啟動失敗回 1）；（2）把 [`report_of`] 的內容 POST 到每個 server 的
/// `/api/usage/claude`。兩件事平行做，回傳前等 POST 結束（最多 `USAGE_POST_TIMEOUT_MS`）。
/// 沒有包東西時什麼都不印、回 0。
pub fn run_statusline(request: RunStatusline<'_>) -> i32 {
    let payload = report_of(request.stdin);
    std::thread::scope(|scope| {
        if let Some(payload) = payload {
            scope.spawn(move || report_usage(request.paths, &payload));
        }
        request.wrapped.as_deref().map_or(0, |command| {
            run_wrapped(RunWrapped { command, input: request.stdin, cwd: request.cwd }).unwrap_or(WRAPPED_FAILURE_EXIT)
        })
    })
}

/// 用量 POST：不記除錯紀錄（狀態列每次重畫都跑，紀錄會灌爆），任何失敗都安靜。
fn report_usage(paths: &AppPaths, payload: &Value) {
    let quiet = HookDebug::default();
    let Some(servers) = servers_for(paths, &quiet, "usage") else { return };
    let body = payload.to_string();
    let path = format!("{USAGE_API_PREFIX}/claude");
    deliver_to_all(&servers, &Delivery { path: &path, body: &body, label: "usage", timeout_ms: USAGE_POST_TIMEOUT_MS, debug: &quiet });
}

struct RunWrapped<'a> {
    command: &'a str,
    input: &'a str,
    cwd: &'a Path,
}

/// 跟 Node 的 `spawn(command, { shell: true })` 一樣的 shell。
#[cfg(windows)]
fn shell_command(command: &str) -> Command {
    use std::os::windows::process::CommandExt;
    let shell = std::env::var_os("ComSpec").filter(|v| !v.is_empty()).unwrap_or_else(|| "cmd.exe".into());
    let mut cmd = Command::new(shell);
    // Node 在 Windows 上用 windowsVerbatimArguments 送 `/d /s /c "<指令>"`：整串原樣交給 cmd，不再加引號跳脫。
    cmd.raw_arg(format!("/d /s /c \"{command}\""));
    cmd
}

#[cfg(not(windows))]
fn shell_command(command: &str) -> Command {
    let mut cmd = Command::new("/bin/sh");
    cmd.arg("-c").arg(command);
    cmd
}

/// 用 shell 執行使用者的狀態列，餵我們的 stdin，輸出直接穿過。回傳結束碼；啟動不了回 Err（呼叫端回 1）。
fn run_wrapped(request: RunWrapped<'_>) -> io::Result<i32> {
    let mut child = shell_command(request.command)
        .current_dir(request.cwd)
        .stdin(Stdio::piped())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit())
        .spawn()?;
    // 我們被 Claude 結束時（新的狀態列更新取代了這次），被包住的指令也要跟著結束，不能留在背景跑。
    let _guard = child_lifetime::bind(&child);
    let stdin = child.stdin.take();
    let status = std::thread::scope(|scope| {
        if let Some(mut pipe) = stdin {
            let input = request.input;
            // 不讀 stdin 的指令會提早關掉管線：那不是錯誤。另開執行緒寫，免得輸入比管線緩衝大時卡住。
            scope.spawn(move || {
                let _ = pipe.write_all(input.as_bytes());
            });
        }
        child.wait()
    })?;
    Ok(exit_code_of(status))
}

fn exit_code_of(status: ExitStatus) -> i32 {
    status.code().unwrap_or(WRAPPED_FAILURE_EXIT)
}

/// 讓子程序跟我們同生共死。
#[cfg(windows)]
mod child_lifetime {
    use std::os::windows::io::AsRawHandle;
    use std::process::Child;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    /// Job 物件：我們的程序結束（不管是正常結束還是被 TerminateProcess）時 handle 被關掉，裡面的程序（含孫程序）全部結束。
    /// 比 Node 版只結束直接子程序更徹底。建立或加入失敗（例如外層 job 不允許）就算了：只是退回 Node 版的行為。
    pub struct Guard(HANDLE);

    impl Drop for Guard {
        fn drop(&mut self) {
            // SAFETY：handle 是 CreateJobObjectW 成功回傳的，只在這裡關一次。
            unsafe { CloseHandle(self.0) };
        }
    }

    pub fn bind(child: &Child) -> Option<Guard> {
        // SAFETY：參數都是有效的指標或 null；失敗時回 null／0，不會留下要釋放的資源（除了已建立的 job，由 Guard 關）。
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return None;
            }
            let guard = Guard(job);
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = u32::try_from(std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>()).ok()?;
            let configured = SetInformationJobObject(job, JobObjectExtendedLimitInformation, std::ptr::from_ref(&info).cast(), size) != 0;
            let assigned = configured && AssignProcessToJobObject(job, child.as_raw_handle() as HANDLE) != 0;
            assigned.then_some(guard)
        }
    }
}

#[cfg(unix)]
mod child_lifetime {
    use std::process::Child;
    use std::sync::atomic::{AtomicI32, Ordering};

    /// 訊號處理函式只能讀 atomic，所以子程序的 pid 放這裡。
    static CHILD_PID: AtomicI32 = AtomicI32::new(0);

    extern "C" fn forward(signal: libc::c_int) {
        let pid = CHILD_PID.load(Ordering::SeqCst);
        // SAFETY：kill 與 _exit 都是 async-signal-safe。
        unsafe {
            if pid > 0 {
                libc::kill(pid, signal);
            }
            libc::_exit(1);
        }
    }

    pub struct Guard;

    impl Drop for Guard {
        fn drop(&mut self) {
            CHILD_PID.store(0, Ordering::SeqCst);
        }
    }

    /// Claude 用 SIGTERM／SIGINT 取消被新更新取代的狀態列：轉給子程序再結束自己（跟 Node 版一樣）。
    pub fn bind(child: &Child) -> Option<Guard> {
        let pid = libc::pid_t::try_from(child.id()).ok()?;
        CHILD_PID.store(pid, Ordering::SeqCst);
        let handler = forward as extern "C" fn(libc::c_int) as libc::sighandler_t;
        // SAFETY：安裝的處理函式只做 async-signal-safe 的事。
        unsafe {
            libc::signal(libc::SIGTERM, handler);
            libc::signal(libc::SIGINT, handler);
        }
        Some(Guard)
    }
}

/// `--wrap <base64url>` 解出的指令；沒有、解不開或是空白回 None。
pub fn wrapped_command(args: &[String]) -> Option<String> {
    let at = args.iter().position(|arg| arg == STATUSLINE_WRAP_FLAG)?;
    let encoded = args.get(at + 1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD.decode(encoded.trim_end_matches('=')).ok()?;
    let decoded = String::from_utf8(bytes).ok()?;
    (!decoded.trim().is_empty()).then_some(decoded)
}

/// 狀態列輸入裡要回報的部分：**只有** `rate_limits`、`session_id`，以及 context 的 `used_percentage` 與
/// `context_window_size`。其他欄位（cwd、model、cost、對話紀錄路徑）絕不能離開這個程序。兩者都沒有就不回報。
pub fn report_of(input: &str) -> Option<Value> {
    let data: Value = serde_json::from_str(input).ok()?;
    let data = data.as_object()?;
    let rate_limits = data.get("rate_limits").filter(|v| v.is_object()).map(|v| ("rate_limits".to_owned(), v.clone()));
    let context = data
        .get("session_id")
        .and_then(Value::as_str)
        .zip(data.get("context_window").and_then(Value::as_object))
        .filter(|(_, window)| window.get("used_percentage").is_some_and(Value::is_number))
        .map(|(session_id, window)| {
            // JSON.stringify 會省略 undefined：context_window_size 不存在就不送，存在（即使是 null）就照送。
            let picked: Map<String, Value> = ["used_percentage", "context_window_size"]
                .into_iter()
                .filter_map(|key| window.get(key).map(|value| (key.to_owned(), value.clone())))
                .collect();
            [("session_id".to_owned(), Value::String(session_id.to_owned())), ("context_window".to_owned(), Value::Object(picked))]
        });
    let body: Map<String, Value> = rate_limits.into_iter().chain(context.into_iter().flatten()).collect();
    (!body.is_empty()).then_some(Value::Object(body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn report_keeps_only_rate_limits_and_context_share() {
        let input = json!({
            "session_id": "s1",
            "cwd": "/secret/project",
            "model": { "id": "claude" },
            "transcript_path": "/secret/t.jsonl",
            "rate_limits": { "five_hour": { "used_percentage": 12 } },
            "context_window": { "used_percentage": 40, "context_window_size": 200000, "extra": 1 }
        });
        assert_eq!(
            report_of(&input.to_string()),
            Some(json!({
                "rate_limits": { "five_hour": { "used_percentage": 12 } },
                "session_id": "s1",
                "context_window": { "used_percentage": 40, "context_window_size": 200000 }
            }))
        );
    }

    #[test]
    fn report_needs_rate_limits_or_a_numeric_context_share() {
        assert_eq!(report_of(r#"{"session_id":"s1","cwd":"/x"}"#), None);
        assert_eq!(report_of(r#"{"session_id":"s1","context_window":{"used_percentage":"40"}}"#), None);
        assert_eq!(report_of("not json"), None);
        assert_eq!(
            report_of(r#"{"session_id":"s1","context_window":{"used_percentage":5}}"#),
            Some(json!({ "session_id": "s1", "context_window": { "used_percentage": 5 } }))
        );
    }

    #[test]
    fn wrapped_command_round_trips_base64url() {
        let encoded = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode("echo \"hi\" && date");
        let args = vec!["statusline".to_owned(), STATUSLINE_WRAP_FLAG.to_owned(), encoded];
        assert_eq!(wrapped_command(&args).as_deref(), Some("echo \"hi\" && date"));
        assert_eq!(wrapped_command(&["statusline".to_owned()]), None);
        let blank = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode("   ");
        assert_eq!(wrapped_command(&[STATUSLINE_WRAP_FLAG.to_owned(), blank]), None);
    }

    #[test]
    fn request_matches_what_node_sends() {
        let server = ServerTarget { port: 4321, pid: 1, token: "tok".into(), debug_log: None };
        let request = http_request(&server, ServerPost { path: "/api/hooks/claude", body: "{\"a\":\"é\"}", timeout_ms: 1 });
        assert_eq!(
            request,
            "POST /api/hooks/claude HTTP/1.1\r\nHost: 127.0.0.1:4321\r\nContent-Type: application/json\r\nContent-Length: 10\r\nAuthorization: Bearer tok\r\nConnection: close\r\n\r\n{\"a\":\"é\"}"
        );
        assert_eq!(parse_status("HTTP/1.1 200 OK"), Some(200));
        assert_eq!(parse_status("HTTP/1.0 401 Unauthorized"), Some(401));
        assert_eq!(parse_status("garbage"), None);
    }

    #[test]
    fn labels_use_the_first_eight_characters_of_the_session() {
        assert_eq!(hook_label(&json!({ "hook_event_name": "Stop", "session_id": "abcdefghijkl" })), "event=Stop sid=abcdefgh");
        assert_eq!(hook_label(&json!({})), "event=? sid=?");
    }

    /// 一個只回固定狀態的假 server，記下收到的請求。
    fn fake_server(status: &'static str) -> (u16, std::thread::JoinHandle<String>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("綁得了埠");
        let port = listener.local_addr().expect("有位址").port();
        let handle = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().expect("有連線");
            socket.set_read_timeout(Some(Duration::from_secs(2))).expect("設定逾時");
            let mut received = Vec::new();
            let mut chunk = [0u8; 1024];
            // 讀到 body 結束（標頭裡的 Content-Length）
            loop {
                let read = socket.read(&mut chunk).unwrap_or(0);
                received.extend_from_slice(&chunk[..read]);
                let text = String::from_utf8_lossy(&received).into_owned();
                let done = text.split_once("\r\n\r\n").is_some_and(|(head, body)| {
                    head.lines()
                        .find_map(|l| l.strip_prefix("Content-Length: "))
                        .and_then(|n| n.parse::<usize>().ok())
                        .is_some_and(|n| body.len() >= n)
                });
                if done || read == 0 {
                    break;
                }
            }
            socket.write_all(format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\n\r\n").as_bytes()).expect("回得了");
            String::from_utf8_lossy(&received).into_owned()
        });
        (port, handle)
    }

    #[test]
    fn posts_to_a_live_server_and_reads_the_status() {
        let (port, handle) = fake_server("200 OK");
        let server = ServerTarget { port, pid: std::process::id(), token: "secret".into(), debug_log: None };
        let status = post_to_server(&server, ServerPost { path: "/api/hooks/claude", body: "{\"x\":1}", timeout_ms: 2_000 });
        assert_eq!(status.expect("送得到"), 200);
        let received = handle.join().expect("假 server 結束");
        assert!(received.contains("Authorization: Bearer secret"));
        assert!(received.ends_with("{\"x\":1}"));
    }

    #[test]
    fn an_unreachable_server_fails_fast() {
        let port = std::net::TcpListener::bind("127.0.0.1:0").expect("綁得了埠").local_addr().expect("有位址").port();
        // listener 已經 drop：連線會被拒絕。
        let server = ServerTarget { port, pid: 1, token: "t".into(), debug_log: None };
        let started = std::time::Instant::now();
        assert!(post_to_server(&server, ServerPost { path: "/x", body: "{}", timeout_ms: 2_000 }).is_err());
        assert!(started.elapsed() < Duration::from_millis(2_500));
    }
}
