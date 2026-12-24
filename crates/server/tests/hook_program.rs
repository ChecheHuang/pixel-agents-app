//! 真的執行編好的 `pixel-agents-hook`：狀態列包裝（成功、失敗、慢、沒有指令、stdin 穿過）、hook 轉送、
//! plugin 子指令，以及安裝時的「放程式＋驗證」。家目錄一律是暫存資料夾（子程序的 USERPROFILE／HOME 指過去）。

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use base64::Engine;
use pixel_agents_server::core::paths::AppPaths;
use pixel_agents_server::core::registry::{standalone_server_config, write_registry, NewServerConfig};
use pixel_agents_server::hooks::claude::constants::HOOK_BINARY_NAME;
use pixel_agents_server::hooks::install::{
    install_hooks_blocking, install_usage_bridge_blocking, place_hook_binary_blocking, uninstall_hooks_blocking,
    uninstall_usage_bridge_blocking, HookInstall,
};

const HOOK_EXE: &str = env!("CARGO_BIN_EXE_pixel-agents-hook");

fn temp_home() -> (tempfile::TempDir, AppPaths) {
    let dir = tempfile::tempdir().expect("建得了暫存資料夾");
    let paths = AppPaths::new(dir.path().to_path_buf());
    (dir, paths)
}

/// 用暫存家目錄執行 hook 程式，餵 stdin，等它結束。
struct Run<'a> {
    home: &'a Path,
    args: &'a [&'a str],
    stdin: &'a str,
}

fn run(request: Run<'_>) -> Output {
    let mut child = Command::new(HOOK_EXE)
        .args(request.args)
        .env("USERPROFILE", request.home)
        .env("HOME", request.home)
        .env_remove("PIXEL_AGENTS_DEBUG_LOG")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("執行得了 hook 程式");
    let mut stdin = child.stdin.take().expect("有 stdin");
    let input = request.stdin.to_owned();
    // 被包住的指令可能不讀 stdin：寫入失敗不是錯。
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(input.as_bytes());
    });
    let output = child.wait_with_output().expect("等得到結束");
    writer.join().expect("寫入執行緒結束");
    output
}

fn wrap_arg(command: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(command)
}

/// 收請求的假 server：每個連線回 200，把 (路徑, body) 丟進 channel。
fn fake_server() -> (u16, mpsc::Receiver<(String, String)>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("綁得了埠");
    let port = listener.local_addr().expect("有位址").port();
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        for socket in listener.incoming() {
            let Ok(mut socket) = socket else { continue };
            socket.set_read_timeout(Some(Duration::from_secs(3))).expect("設定逾時");
            let mut received = Vec::new();
            let mut chunk = [0u8; 4096];
            let request = loop {
                let read = socket.read(&mut chunk).unwrap_or(0);
                received.extend_from_slice(&chunk[..read]);
                let text = String::from_utf8_lossy(&received).into_owned();
                let complete = text.split_once("\r\n\r\n").and_then(|(head, body)| {
                    let length: usize = head.lines().find_map(|l| l.strip_prefix("Content-Length: "))?.parse().ok()?;
                    let path = head.lines().next()?.split(' ').nth(1)?.to_owned();
                    (body.len() >= length).then(|| (path, body.to_owned()))
                });
                if complete.is_some() || read == 0 {
                    break complete;
                }
            };
            let _ = socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
            if let Some(request) = request {
                let _ = sender.send(request);
            }
        }
    });
    (port, receiver)
}

fn register_server(paths: &AppPaths, port: u16) {
    let config = standalone_server_config(NewServerConfig {
        port,
        pid: std::process::id(),
        token: "test-token".into(),
        started_at: 1,
        debug_log: None,
    });
    write_registry(paths, &config).expect("寫得了登記檔");
}

#[cfg(windows)]
mod shell {
    pub const ECHO_HELLO: &str = "echo hello";
    pub const FAIL_WITH_3: &str = "echo failing & exit 3";
    /// 把 stdin 原樣印出（findstr 對每一行比對「行首」）。
    pub const CAT: &str = "findstr \"^\"";
    /// 約 1.5 秒後才印。
    pub const SLOW: &str = "ping -n 3 127.0.0.1 >nul & echo slow-done";
    pub const NEWLINE: &str = "\r\n";
}

#[cfg(not(windows))]
mod shell {
    pub const ECHO_HELLO: &str = "echo hello";
    pub const FAIL_WITH_3: &str = "echo failing; exit 3";
    pub const CAT: &str = "cat";
    pub const SLOW: &str = "sleep 1.5; echo slow-done";
    pub const NEWLINE: &str = "\n";
}

const STATUS_INPUT: &str = r#"{"session_id":"sess-1","cwd":"/secret","model":{"id":"x"},"rate_limits":{"five_hour":{"used_percentage":12,"resets_at":1999999999}},"context_window":{"used_percentage":40,"context_window_size":200000}}"#;

#[test]
fn version_flag_identifies_the_program() {
    let (dir, _paths) = temp_home();
    let output = run(Run { home: dir.path(), args: &["--version"], stdin: "" });
    assert!(output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).starts_with("pixel-agents-hook "));
}

#[test]
fn statusline_without_a_wrapped_command_prints_nothing_and_exits_0() {
    let (dir, _paths) = temp_home();
    let output = run(Run { home: dir.path(), args: &["statusline"], stdin: STATUS_INPUT });
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stdout.is_empty());
}

#[test]
fn statusline_prints_the_wrapped_commands_output() {
    let (dir, _paths) = temp_home();
    let wrap = wrap_arg(shell::ECHO_HELLO);
    let output = run(Run { home: dir.path(), args: &["statusline", "--wrap", &wrap], stdin: STATUS_INPUT });
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stdout), format!("hello{}", shell::NEWLINE));
}

#[test]
fn statusline_passes_the_wrapped_commands_failure_through() {
    let (dir, _paths) = temp_home();
    let wrap = wrap_arg(shell::FAIL_WITH_3);
    let output = run(Run { home: dir.path(), args: &["statusline", "--wrap", &wrap], stdin: STATUS_INPUT });
    assert_eq!(output.status.code(), Some(3));
    assert!(String::from_utf8_lossy(&output.stdout).contains("failing"));
}

#[test]
fn statusline_hands_its_stdin_to_the_wrapped_command() {
    let (dir, _paths) = temp_home();
    let wrap = wrap_arg(shell::CAT);
    let output = run(Run { home: dir.path(), args: &["statusline", "--wrap", &wrap], stdin: STATUS_INPUT });
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim_end(), STATUS_INPUT);
}

#[test]
fn statusline_waits_for_a_slow_command_and_reports_usage_on_the_side() {
    let (dir, paths) = temp_home();
    let (port, requests) = fake_server();
    register_server(&paths, port);
    let wrap = wrap_arg(shell::SLOW);
    let started = Instant::now();
    let output = run(Run { home: dir.path(), args: &["statusline", "--wrap", &wrap], stdin: STATUS_INPUT });
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim_end(), "slow-done");
    assert!(started.elapsed() >= Duration::from_secs(1), "要等被包住的指令跑完");
    let (path, body) = requests.recv_timeout(Duration::from_secs(3)).expect("有回報用量");
    assert_eq!(path, "/api/usage/claude");
    // 只送用量與 context，不送 cwd、model
    assert_eq!(
        body,
        r#"{"rate_limits":{"five_hour":{"used_percentage":12,"resets_at":1999999999}},"session_id":"sess-1","context_window":{"used_percentage":40,"context_window_size":200000}}"#
    );
}

#[test]
fn statusline_with_a_command_that_cannot_start_still_exits() {
    let (dir, _paths) = temp_home();
    let wrap = wrap_arg("this-command-does-not-exist-anywhere-123");
    let output = run(Run { home: dir.path(), args: &["statusline", "--wrap", &wrap], stdin: STATUS_INPUT });
    // shell 找不到指令時自己回非 0（cmd 是 1、sh 是 127）。
    assert_ne!(output.status.code(), Some(0));
}

#[test]
fn hook_forwards_the_event_to_every_live_server() {
    let (dir, paths) = temp_home();
    let (port, requests) = fake_server();
    register_server(&paths, port);
    let event = r#"{"hook_event_name":"Stop","session_id":"abc","extra":{"nested":[1,2]}}"#;
    let output = run(Run { home: dir.path(), args: &["hook"], stdin: event });
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stdout.is_empty(), "hook 不能印東西（Claude 會把 stdout 當成回應）");
    let (path, body) = requests.recv_timeout(Duration::from_secs(3)).expect("有轉送");
    assert_eq!(path, "/api/hooks/claude");
    assert_eq!(body, event);
}

#[test]
fn hook_without_a_server_exits_quietly_and_fast() {
    let (dir, _paths) = temp_home();
    let started = Instant::now();
    let output = run(Run { home: dir.path(), args: &["hook"], stdin: r#"{"hook_event_name":"Stop"}"# });
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stdout.is_empty() && output.stderr.is_empty());
    assert!(started.elapsed() < Duration::from_secs(2));
    let bad = run(Run { home: dir.path(), args: &["hook"], stdin: "not json" });
    assert_eq!(bad.status.code(), Some(0));
}

#[test]
fn hook_writes_debug_lines_when_asked() {
    let (dir, _paths) = temp_home();
    let log = dir.path().join("debug.log");
    let output = Command::new(HOOK_EXE)
        .arg("hook")
        .env("USERPROFILE", dir.path())
        .env("HOME", dir.path())
        .env("PIXEL_AGENTS_DEBUG_LOG", &log)
        .stdin(Stdio::null())
        .output()
        .expect("執行得了");
    assert_eq!(output.status.code(), Some(0));
    let text = std::fs::read_to_string(&log).expect("有紀錄");
    assert!(text.contains(" HOOKSCRIPT exit reason=bad-stdin"), "{text}");
}

#[test]
fn plugin_subcommands_keep_the_node_contract() {
    let (dir, _paths) = temp_home();
    let context = run(Run { home: dir.path(), args: &["plugin", "zh-tw-context"], stdin: "" });
    assert_eq!(context.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&context.stdout).starts_with(r#"{"hookSpecificOutput":{"hookEventName":"SessionStart","additionalContext":"語言規則"#));

    let trim = run(Run { home: dir.path(), args: &["plugin", "trim-build-output"], stdin: r#"{"tool_input":{"command":"cargo build"}}"# });
    assert_eq!(trim.status.code(), Some(0));
    assert_eq!(
        String::from_utf8_lossy(&trim.stdout),
        r#"{"hookSpecificOutput":{"hookEventName":"PreToolUse","updatedInput":{"command":"set -o pipefail; cargo build 2>&1 | tail -n 100"}}}"#
    );
    let untouched = run(Run { home: dir.path(), args: &["plugin", "trim-build-output"], stdin: r#"{"tool_input":{"command":"ls"}}"# });
    assert_eq!(String::from_utf8_lossy(&untouched.stdout), "{}");
    let broken = run(Run { home: dir.path(), args: &["plugin", "trim-build-output"], stdin: "nope" });
    assert_eq!(broken.status.code(), Some(1));
    assert!(broken.stdout.is_empty());
}

// ── 安裝：放程式、驗證、改設定 ──

fn installed_binary(paths: &AppPaths) -> PathBuf {
    paths.hooks_dir().join(HOOK_BINARY_NAME)
}

#[test]
fn install_places_the_binary_then_writes_entries_pointing_at_it() {
    let (_dir, paths) = temp_home();
    let source = Path::new(HOOK_EXE);
    std::fs::create_dir_all(paths.claude_dir()).expect("建得了 .claude");
    let user = r#"{"theme":"dark","hooks":{"PreToolUse":[{"matcher":"Bash","hooks":[{"type":"command","command":"echo user-pre-tool-hook"}]}]}}"#;
    std::fs::write(paths.claude_settings_file(), user).expect("寫得了");
    install_hooks_blocking(HookInstall { paths: &paths, binary_source: source }).expect("裝得上");
    let target = installed_binary(&paths);
    assert!(target.is_file());
    let raw = std::fs::read_to_string(paths.claude_settings_file()).expect("讀得到");
    let settings: serde_json::Value = serde_json::from_str(&raw).expect("是 JSON");
    let ours = format!("\"{}\" hook", target.display());
    assert_eq!(settings["hooks"]["PreToolUse"][0]["hooks"][0]["command"], "echo user-pre-tool-hook");
    assert_eq!(settings["hooks"]["PreToolUse"][1]["hooks"][0]["command"], ours.as_str());
    assert_eq!(settings["hooks"]["Stop"][0]["hooks"][0]["timeout"], 5);
    // 第一次寫入前備份使用者原本的檔案
    let backup = std::fs::read_to_string(format!("{}.pixel-agents.backup", paths.claude_settings_file().display())).expect("有備份");
    assert_eq!(backup, user);

    // 設定檔寫進去的指令真的能跑（Claude 會原樣交給 shell）
    let (port, requests) = fake_server();
    register_server(&paths, port);
    let output = run(Run { home: paths.home(), args: &["hook"], stdin: r#"{"hook_event_name":"Stop","session_id":"x"}"# });
    assert_eq!(output.status.code(), Some(0));
    assert!(requests.recv_timeout(Duration::from_secs(3)).is_ok());

    uninstall_hooks_blocking(&paths).expect("移除得了");
    let after: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(paths.claude_settings_file()).expect("讀得到")).expect("是 JSON");
    assert_eq!(after, serde_json::from_str::<serde_json::Value>(user).expect("是 JSON"));
}

#[test]
fn usage_bridge_installs_a_bare_status_line_and_restores_on_removal() {
    let (_dir, paths) = temp_home();
    install_usage_bridge_blocking(HookInstall { paths: &paths, binary_source: Path::new(HOOK_EXE) }).expect("裝得上");
    let settings: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(paths.claude_settings_file()).expect("讀得到")).expect("是 JSON");
    assert_eq!(settings["statusLine"]["command"], format!("\"{}\" statusline", installed_binary(&paths).display()).as_str());
    uninstall_usage_bridge_blocking(&paths).expect("移除得了");
    assert_eq!(std::fs::read_to_string(paths.claude_settings_file()).expect("讀得到"), "{}");
}

#[test]
fn placing_the_same_binary_twice_does_not_rewrite_it() {
    let (_dir, paths) = temp_home();
    let source = Path::new(HOOK_EXE);
    let target = place_hook_binary_blocking(HookInstall { paths: &paths, binary_source: source }).expect("放得上");
    let first = std::fs::metadata(&target).and_then(|m| m.modified()).expect("有時間");
    std::thread::sleep(Duration::from_millis(50));
    place_hook_binary_blocking(HookInstall { paths: &paths, binary_source: source }).expect("放得上");
    assert_eq!(std::fs::metadata(&target).and_then(|m| m.modified()).expect("有時間"), first);
}

#[test]
fn a_binary_that_does_not_run_is_rejected_before_settings_change() {
    let (_dir, paths) = temp_home();
    let fake = paths.home().join("not-a-program.exe");
    std::fs::write(&fake, b"this is not an executable").expect("寫得了");
    let error = install_hooks_blocking(HookInstall { paths: &paths, binary_source: &fake }).expect_err("要拒絕");
    assert!(error.to_string().ends_with("— hooks not installed."), "{error}");
    assert!(!paths.claude_settings_file().exists());
}

/// 正在執行（例如一個慢的狀態列）的舊版 hook 程式要能被換掉：Windows 上靠改名。
#[test]
#[cfg_attr(not(windows), ignore = "unix 執行中的檔案本來就能直接換；Mac 改過內容的執行檔簽章不對，開不起來")]
fn a_running_hook_program_is_replaced() {
    let (_dir, paths) = temp_home();
    let source = Path::new(HOOK_EXE);
    let target = place_hook_binary_blocking(HookInstall { paths: &paths, binary_source: source }).expect("放得上");
    // 在檔尾加幾個位元組，內容就不同但照樣能執行（PE／ELF 都不管檔尾）。
    let mut bytes = std::fs::read(&target).expect("讀得到");
    bytes.extend_from_slice(b"old-version-padding");
    std::fs::remove_file(&target).expect("刪得掉");
    std::fs::write(&target, &bytes).expect("寫得了");
    let wrap = wrap_arg(shell::SLOW);
    let mut running = Command::new(&target)
        .args(["statusline", "--wrap", &wrap])
        .env("USERPROFILE", paths.home())
        .env("HOME", paths.home())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .spawn()
        .expect("執行得了舊版");
    std::thread::sleep(Duration::from_millis(200));
    let placed = place_hook_binary_blocking(HookInstall { paths: &paths, binary_source: source });
    let finished = running.wait().expect("舊版結束");
    placed.expect("執行中也換得掉");
    assert!(finished.success());
    assert_eq!(std::fs::read(&target).expect("讀得到"), std::fs::read(source).expect("讀得到"));
}
