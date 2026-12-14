//! 多開：同時開好幾個小黑工作室時，只有第一個會開 pixel-agents server（Job 綁著它，程式結束 server 就跟著結束）。
//! 每個小程式在 app 資料夾的 instances/ 放一個以自己 pid 命名的空檔；開 server 的那個關視窗時若還有別的開著，
//! 就先不結束（沒有視窗、在背景等），等別的都關了才結束，其他視窗才不會斷線。不靠程式名稱判斷，免安裝版與安裝版混開也算得到。

use std::{collections::HashSet, path::PathBuf};

const DIR: &str = "instances";

fn dir() -> Option<PathBuf> {
    Some(crate::mcp_bridge::app_dir()?.join(DIR))
}

/// 登記自己
pub fn register() {
    let Some(dir) = dir() else { return };
    if std::fs::create_dir_all(&dir).is_ok() {
        let _ = std::fs::write(dir.join(std::process::id().to_string()), "");
    }
}

/// 結束時拿掉自己的登記
pub fn unregister() {
    if let Some(dir) = dir() {
        let _ = std::fs::remove_file(dir.join(std::process::id().to_string()));
    }
}

/// 登記過、還活著的其他小程式（純計算）
fn others(registered: &[u32], running: &HashSet<u32>, me: u32) -> Vec<u32> {
    registered.iter().copied().filter(|pid| *pid != me && running.contains(pid)).collect()
}

/// 還有沒有別的小程式開著；順便清掉已經結束（例如當掉）的登記
pub fn others_alive() -> bool {
    let Some(dir) = dir() else { return false };
    let registered: Vec<u32> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .collect();
    let running = crate::claude_sessions::running_pids();
    registered
        .iter()
        .filter(|pid| !running.contains(pid))
        .for_each(|pid| {
            let _ = std::fs::remove_file(dir.join(pid.to_string()));
        });
    !others(&registered, &running, std::process::id()).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn others_skips_self_and_dead() {
        let running: HashSet<u32> = [1, 2, 3].into_iter().collect();
        assert_eq!(others(&[1, 2, 9], &running, 1), vec![2]);
        assert!(others(&[1], &running, 1).is_empty());
    }
}
