//! 找出是哪個 Claude session 在用這個 MCP：Claude Code 會在 ~/.claude/sessions/<pid>.json 記下每個執行中程序的 session id，
//! 這個 MCP 是 Claude 開的子程序，所以往上找父程序，找到有那個檔案的 pid 就是呼叫我們的 Claude。
//! 小程式拿 session id 對到畫面上的 agent，瀏覽器工具就會用那個 session 自己的瀏覽器，不會開出一個新的瀏覽器角色。

use std::{collections::HashMap, path::PathBuf, sync::OnceLock};

// 父程序鏈不會無限長；超過就當作找不到
const MAX_DEPTH: usize = 16;

fn sessions_dir() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(home).join(".claude").join("sessions"))
}

/// pid → 父程序 pid
#[cfg(windows)]
fn parent_map() -> HashMap<u32, u32> {
    use windows::Win32::{
        Foundation::CloseHandle,
        System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS},
    };
    let mut parents = HashMap::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return parents;
        };
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut has_entry = Process32FirstW(snapshot, &mut entry).is_ok();
        while has_entry {
            parents.insert(entry.th32ProcessID, entry.th32ParentProcessID);
            has_entry = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    parents
}

#[cfg(not(windows))]
fn parent_map() -> HashMap<u32, u32> {
    let Ok(output) = std::process::Command::new("ps").args(["-A", "-o", "pid=", "-o", "ppid="]).output() else {
        return HashMap::new();
    };
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace().map(str::parse::<u32>);
            Some((parts.next()?.ok()?, parts.next()?.ok()?))
        })
        .collect()
}

/// 從 start 往上走父程序鏈，回傳第一個「有 session 檔」的 pid（純計算：父程序表與判斷函式都由外面給）
fn first_ancestor(start: u32, parents: &HashMap<u32, u32>, has_session: impl Fn(u32) -> bool) -> Option<u32> {
    std::iter::successors(parents.get(&start).copied(), |pid| parents.get(pid).copied().filter(|parent| parent != pid))
        .take(MAX_DEPTH)
        .find(|pid| has_session(*pid))
}

/// 呼叫我們的 Claude 程序 pid；程序一輩子不會變，找一次就好
fn claude_pid() -> Option<u32> {
    static PID: OnceLock<Option<u32>> = OnceLock::new();
    *PID.get_or_init(|| {
        let dir = sessions_dir()?;
        first_ancestor(std::process::id(), &parent_map(), |pid| dir.join(format!("{pid}.json")).is_file())
    })
}

/// 呼叫我們的 Claude：session id 與工作資料夾
pub struct Caller {
    pub session: String,
    pub cwd: Option<String>,
}

/// 每次都重讀檔案：/clear 或換對話後 Claude 會把新的 id 寫進同一個檔
pub fn current() -> Option<Caller> {
    let file = sessions_dir()?.join(format!("{}.json", claude_pid()?));
    let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()?;
    Some(Caller { session: json["sessionId"].as_str()?.to_string(), cwd: json["cwd"].as_str().map(str::to_string) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_nearest_claude_ancestor() {
        // 10（MCP）→ 20（cmd）→ 30（claude）→ 40（終端機）
        let parents = HashMap::from([(10, 20), (20, 30), (30, 40), (40, 0)]);
        assert_eq!(first_ancestor(10, &parents, |pid| pid == 30 || pid == 40), Some(30));
        assert_eq!(first_ancestor(10, &parents, |_| false), None);
        // 父程序指向自己（System Idle 之類）不會無限迴圈
        assert_eq!(first_ancestor(1, &HashMap::from([(1, 2), (2, 2)]), |_| false), None);
    }
}
