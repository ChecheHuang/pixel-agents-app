//! 獨立分支的準備指令：剛開好的 worktree 沒有 node_modules 這類東西，開 Claude 之前先跑使用者填的一行指令（例如 npm ci）。
//! - 只跑前端傳來的那一行（使用者自己在視窗裡填的，見 worktree.js），而且只在工坊開的 worktree 裡跑
//! - 輸出寫進暫存檔而不是管道：指令留下背景程序時，管道會一直開著、永遠等不到結束
//! - 使用者可以按「不等了」（worktree_setup_cancel），或超過 SETUP_TIMEOUT，就連子程序一起結束

use super::worktree::own_worktree;
use crate::shells::shell_choice::find_shell;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const SETUP_TIMEOUT: Duration = Duration::from_secs(20 * 60);
const POLL: Duration = Duration::from_millis(200);
/// 失敗時給使用者看的最後幾行
const TAIL_LINES: usize = 12;
const TAIL_LINE_CHARS: usize = 200;

/// 使用者按了「不等了」的 worktree；跑的那條執行緒看到就結束指令
static CANCELLED: Mutex<Option<HashSet<String>>> = Mutex::new(None);

fn take_cancel(dir: &str) -> bool {
    CANCELLED.lock().ok().and_then(|mut dirs| dirs.as_mut().map(|dirs| dirs.remove(dir))).unwrap_or(false)
}

/// 最後幾行有字的輸出；去掉顏色碼，進度條用 \r 重畫的只留最後一次
fn tail_of(output: &str) -> Vec<String> {
    let lines: Vec<String> = output
        .lines()
        .map(|line| plain(line.trim_end_matches('\r').rsplit('\r').next().unwrap_or("")).trim_end().chars().take(TAIL_LINE_CHARS).collect::<String>())
        .filter(|line| !line.trim().is_empty())
        .collect();
    lines[lines.len().saturating_sub(TAIL_LINES)..].to_vec()
}

/// 拿掉 ANSI 控制碼（ESC [ … 字母）
fn plain(line: &str) -> String {
    let mut parts = line.split("\u{1b}[");
    let first = parts.next().unwrap_or("").to_string();
    parts.fold(first, |text, part| text + part.trim_start_matches(|c: char| !c.is_ascii_alphabetic()).get(1..).unwrap_or(""))
}

/// 用使用者的 shell 跑一行指令：登入 shell 才有 nvm、homebrew 這類設定好的 PATH
fn shell_command(command: &str) -> Command {
    let (shell, _) = find_shell();
    let is_powershell = shell.file_stem().is_some_and(|name| ["pwsh", "powershell"].iter().any(|known| name.eq_ignore_ascii_case(known)));
    let mut process = Command::new(shell);
    if is_powershell {
        process.args(["-NoLogo", "-NonInteractive", "-Command", command]);
    } else {
        process.args(["-l", "-c", command]);
    }
    process
}

#[cfg(windows)]
fn detach_console(process: &mut Command) {
    use std::os::windows::process::CommandExt;
    process.creation_flags(super::CREATE_NO_WINDOW);
}

/// 自成一個程序群組，結束時才能連子程序一起結束
#[cfg(not(windows))]
fn detach_console(process: &mut Command) {
    use std::os::unix::process::CommandExt;
    process.process_group(0);
}

#[cfg(windows)]
fn kill_tree(child: &mut Child) {
    super::kill_tree(child);
}

#[cfg(not(windows))]
fn kill_tree(child: &mut Child) {
    let _ = Command::new("kill").args(["-9", "--", &format!("-{}", child.id())]).output();
    let _ = child.kill();
}

enum Ended {
    Exited(Option<i32>),
    Cancelled,
    TimedOut,
}

fn wait(child: &mut Child, dir: &str) -> Result<Ended, String> {
    let deadline = Instant::now() + SETUP_TIMEOUT;
    loop {
        if let Some(status) = child.try_wait().map_err(|e| format!("等準備指令結束時出錯：{e}"))? {
            return Ok(Ended::Exited(status.code()));
        }
        let ended = if take_cancel(dir) {
            Some(Ended::Cancelled)
        } else {
            (Instant::now() >= deadline).then_some(Ended::TimedOut)
        };
        if let Some(ended) = ended {
            kill_tree(child);
            let _ = child.wait();
            return Ok(ended);
        }
        std::thread::sleep(POLL);
    }
}

fn log_path(dir: &Path) -> PathBuf {
    let name = dir.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
    std::env::temp_dir().join(format!("gongfang-setup-{}-{name}.log", std::process::id()))
}

fn run(dir: &str, command: &str) -> Result<Value, String> {
    let path = own_worktree(dir)?;
    let log = log_path(&path);
    let output = std::fs::File::create(&log).map_err(|e| format!("寫不出準備指令的紀錄：{e}"))?;
    let errors = output.try_clone().map_err(|e| format!("寫不出準備指令的紀錄：{e}"))?;
    take_cancel(dir);
    let mut process = shell_command(command);
    process.current_dir(&path).stdin(Stdio::null()).stdout(output).stderr(errors);
    detach_console(&mut process);
    let mut child = process.spawn().map_err(|e| format!("準備指令跑不起來：{e}"))?;
    let ended = wait(&mut child, dir)?;
    let text = std::fs::read(&log).map(|bytes| String::from_utf8_lossy(&bytes).into_owned()).unwrap_or_default();
    let _ = std::fs::remove_file(&log);
    let (result, code) = match ended {
        Ended::Exited(Some(0)) => ("ok", Some(0)),
        Ended::Exited(code) => ("failed", code),
        Ended::Cancelled => ("cancelled", None),
        Ended::TimedOut => ("timeout", None),
    };
    Ok(json!({ "result": result, "code": code, "output": tail_of(&text) }))
}

/// 跑準備指令，等它結束：{ result: 'ok' | 'failed' | 'cancelled' | 'timeout', code, output: 最後幾行 }
#[tauri::command]
pub async fn worktree_setup(dir: String, command: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || run(&dir, &command)).await.map_err(|e| e.to_string())?
}

/// 「不等了」：結束正在跑的準備指令
#[tauri::command]
pub async fn worktree_setup_cancel(dir: String) {
    if let Ok(mut dirs) = CANCELLED.lock() {
        dirs.get_or_insert_with(HashSet::new).insert(dir);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tail_keeps_the_last_plain_lines() {
        assert_eq!(tail_of("a\n\n\u{1b}[31mERR\u{1b}[0m x\r\n10%\r50%\r100%\n"), ["a", "ERR x", "100%"]);
        assert_eq!(tail_of(&(0..50).map(|n| format!("{n}\n")).collect::<String>()).first().map(String::as_str), Some("38"));
        assert!(tail_of("").is_empty());
    }

    fn worktree(name: &str) -> (PathBuf, String) {
        let base = std::env::temp_dir().join(format!("pa-setup-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let repo = base.join("repo");
        let path = repo.join(".claude").join("worktrees").join(name);
        std::fs::create_dir_all(&repo).unwrap();
        let git = |args: &[&str]| assert!(super::super::git_command(&repo).args(args).status().unwrap().success(), "git {args:?} 失敗");
        git(&["init", "-q", "-b", "main"]);
        git(&["-c", "user.email=t@example.com", "-c", "user.name=t", "commit", "-q", "--allow-empty", "-m", "first"]);
        git(&["worktree", "add", "-q", "-b", &format!("agent/{name}"), &path.to_string_lossy()]);
        (base, path.to_string_lossy().into_owned())
    }

    #[test]
    fn runs_in_the_worktree_and_reports_failure() {
        let (base, dir) = worktree("run");
        assert_eq!(run(&dir, "echo hi > made.txt").unwrap()["result"], "ok");
        assert!(Path::new(&dir).join("made.txt").exists());
        let failed = run(&dir, "echo broken; exit 3").unwrap();
        assert_eq!((failed["result"].clone(), failed["code"].clone()), (json!("failed"), json!(3)));
        assert!(failed["output"].to_string().contains("broken"));
        // 不是工坊開的 worktree 不跑
        assert!(run(&base.join("repo").to_string_lossy(), "echo x > no.txt").is_err());
        assert!(!base.join("repo").join("no.txt").exists());
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn cancel_ends_it_early() {
        let (base, dir) = worktree("cancel");
        let started = Instant::now();
        let running = std::thread::spawn({
            let dir = dir.clone();
            move || run(&dir, "sleep 60; echo end").unwrap()
        });
        std::thread::sleep(Duration::from_secs(1));
        tauri::async_runtime::block_on(worktree_setup_cancel(dir));
        assert_eq!(running.join().unwrap()["result"], "cancelled");
        assert!(started.elapsed() < Duration::from_secs(30));
        let _ = std::fs::remove_dir_all(&base);
    }
}
