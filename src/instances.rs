//! 多開：同時開好幾個工坊時，只有第一個開 server（內建的 Rust server 在它自己的程序裡，見 backend.rs），
//! 後開的只當客戶端連過去。每個工坊在 app 資料夾的 instances/ 放一個以自己 pid 命名的檔，內容是自己的程式檔名；
//! 開 server 的那個關視窗時若還有別的開著，就先不結束（沒有視窗、在背景等），等別的都關了才結束，其他視窗才不會斷線。
//!
//! 「還開著」要同時符合：pid 還有程序，而且那個程序的檔名跟登記的一樣。當掉或被強制結束的工坊會留下登記，
//! 之後 pid 可能被不相干的程式拿去用；只看 pid 的話，開 server 的工坊關視窗後會永遠留在背景。
//! 檔名記在登記檔裡、不寫死：免安裝版、安裝版、各版本的檔名都不同，混開也要認得出來。

use std::{collections::HashMap, path::PathBuf};

const DIR: &str = "instances";
/// Linux 的 `ps -o comm` 只給前 15 個字
const TRUNCATED_NAME_LEN: usize = 15;

fn dir() -> Option<PathBuf> {
    Some(crate::mcp_bridge::app_dir()?.join(DIR))
}

fn own_program_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.file_name().map(|name| name.to_string_lossy().into_owned()))
        .unwrap_or_default()
}

/// 登記自己
pub fn register() {
    let Some(dir) = dir() else { return };
    if std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::write(dir.join(std::process::id().to_string()), own_program_name());
    }
}

/// 結束時拿掉自己的登記
pub fn unregister() {
    if let Some(dir) = dir() {
        let _ = std::fs::remove_file(dir.join(std::process::id().to_string()));
    }
}

/// 舊版（0.10.15 以前）的登記是空檔，沒記檔名：改看那個程序的名字像不像工坊發布過的執行檔
const KNOWN_PROGRAM_PREFIXES: [&str; 5] = ["pixel-agents-ap", "工坊_", "小黑工作室_", "Gongfang_", "XiaoHeiStudio_"];

/// 登記的檔名跟正在跑的程序是不是同一支程式（純計算）
fn is_same_program(recorded: &str, running: &str) -> bool {
    let recorded = recorded.trim();
    if running.is_empty() {
        return false;
    }
    if recorded.is_empty() {
        return KNOWN_PROGRAM_PREFIXES.iter().any(|prefix| running.starts_with(prefix));
    }
    let is_truncated = running.chars().count() >= TRUNCATED_NAME_LEN && recorded.starts_with(running);
    recorded.eq_ignore_ascii_case(running) || is_truncated
}

/// 一筆登記：pid 與登記時寫下的程式檔名
struct Registration {
    pid: u32,
    program: String,
}

fn is_alive(registration: &Registration, running: &HashMap<u32, String>) -> bool {
    running.get(&registration.pid).is_some_and(|name| is_same_program(&registration.program, name))
}

/// 還開著的其他工坊（純計算）
fn others(registered: &[Registration], running: &HashMap<u32, String>, me: u32) -> Vec<u32> {
    registered.iter().filter(|r| r.pid != me && is_alive(r, running)).map(|r| r.pid).collect()
}

/// 已經結束（或 pid 被別的程式拿去用）的登記（純計算）；自己不算，自己的登記由 unregister 收
fn stale(registered: &[Registration], running: &HashMap<u32, String>, me: u32) -> Vec<u32> {
    registered.iter().filter(|r| r.pid != me && !is_alive(r, running)).map(|r| r.pid).collect()
}

/// 還有沒有別的小程式開著；順便清掉已經結束的登記
pub fn others_alive() -> bool {
    let Some(dir) = dir() else { return false };
    let registered: Vec<Registration> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let pid = entry.file_name().to_str()?.parse().ok()?;
            let program = std::fs::read_to_string(entry.path()).unwrap_or_default();
            Some(Registration { pid, program })
        })
        .collect();
    let running = crate::claude_sessions::process_names();
    let me = std::process::id();
    stale(&registered, &running, me).iter().for_each(|pid| {
        let _ = std::fs::remove_file(dir.join(pid.to_string()));
    });
    !others(&registered, &running, me).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: &str = "工坊_0.10.15_x64-portable.exe";

    fn registration(pid: u32, program: &str) -> Registration {
        Registration { pid, program: program.to_string() }
    }

    #[test]
    fn others_skips_self_and_dead() {
        let running: HashMap<u32, String> = [(1, APP), (2, APP), (3, APP)].into_iter().map(|(pid, name)| (pid, name.to_string())).collect();
        let registered = [registration(1, APP), registration(2, APP), registration(9, APP)];
        assert_eq!(others(&registered, &running, 1), vec![2]);
        assert!(others(&[registration(1, APP)], &running, 1).is_empty());
        assert_eq!(stale(&registered, &running, 1), vec![9]);
    }

    #[test]
    fn a_reused_pid_is_not_a_workshop() {
        // 工坊當掉留下 pid 7 的登記，之後 pid 7 給了別的程式
        let running: HashMap<u32, String> = [(7, "chrome.exe".to_string())].into_iter().collect();
        let registered = [registration(7, APP)];
        assert!(others(&registered, &running, 1).is_empty());
        assert_eq!(stale(&registered, &running, 1), vec![7]);
    }

    #[test]
    fn different_builds_are_recognised_by_their_own_name() {
        let running: HashMap<u32, String> =
            [(2, "pixel-agents-app.exe".to_string()), (3, APP.to_string())].into_iter().collect();
        let registered = [registration(2, "pixel-agents-app.exe"), registration(3, APP)];
        assert_eq!(others(&registered, &running, 1), vec![2, 3]);
    }

    #[test]
    fn program_names_compare_loosely_where_the_system_does() {
        assert!(is_same_program("Pixel-Agents-App.EXE", "pixel-agents-app.exe"));
        assert!(is_same_program("pixel-agents-app\n", "pixel-agents-app"));
        // Linux 的 comm 截在 15 個字
        assert!(is_same_program("pixel-agents-app", "pixel-agents-ap"));
        assert!(!is_same_program("pixel-agents-app", "pixel"));
        // 舊版的空登記：名字像工坊才算（換版時舊版還開著），pid 被別的程式拿去用就不算
        assert!(is_same_program("", "pixel-agents-app.exe"));
        assert!(is_same_program("", APP));
        assert!(!is_same_program("", "chrome.exe"));
        assert!(!is_same_program(APP, ""));
    }
}
