//! 讓閒置的 agent 睡覺（工坊專用，Node 版沒有）：收掉 Claude 程序還回記憶體，agent 留在辦公室；有人連上它的終端機
//! （點進去、MCP 送字、手機看畫面）就用同一個 agent id 接續同一段對話。
//!
//! 收錯一次就會弄丟還沒做完的事，所以條件寧可太嚴：[`veto`] 任何一項說不行就不睡，下一分鐘再問。
//! - 頁面每分鐘送 `sleepIdleAgents`，帶著「正在看的終端機」：那些當成剛用過。所以多開視窗時，別的視窗不會把你在看的弄睡；
//!   沒有頁面在問就沒有人會睡
//! - 背景指令（dev server、監看）看程序：Claude 跑指令一定經過 shell，MCP server 不會
//! - 定時喚醒（`/loop`、排程）只存在 Claude 程序的記憶體裡，程序收掉就沒了：對話紀錄裡用過就不睡

use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tokio::sync::watch;

use crate::core::agent::AgentState;
use crate::core::messages::AgentId;

use super::sessions::{TerminalExit, TerminalSession, TerminalSize};

/// 睡著的終端機：接回時要用同一個資料夾與大小；舊程序真的結束了才能再開（同一份對話紀錄不能有兩個程序在寫）。
pub struct Nap {
    pub cwd: PathBuf,
    pub size: TerminalSize,
    pub exit: Arc<watch::Sender<Option<TerminalExit>>>,
}

const SHELLS: [&str; 7] = ["bash", "sh", "zsh", "fish", "dash", "pwsh", "powershell"];
/// 對話紀錄裡 tool_use 的寫法；只要出現過就當作可能還有排程
const TIMER_TOOLS: [&str; 2] = ["\"name\":\"ScheduleWakeup\"", "\"name\":\"CronCreate\""];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Veto {
    /// 還在工作、在等使用者回答或核准
    Busy,
    /// 有背景子 agent 或隊友
    HasHelpers,
    /// 輸入列有打了還沒送出的字
    HasDraft,
    /// 閒置得還不夠久
    TooSoon,
}

pub struct NapCheck<'a> {
    pub agent: &'a AgentState,
    pub has_teammates: bool,
    pub has_draft: bool,
    pub used_at: u64,
    pub now: u64,
    pub idle_ms: u64,
}

/// 記憶體裡就看得出來的條件（純計算）。程序與對話紀錄要另外查，見 [`has_shell_under`]、[`uses_timers`]。
pub fn veto(check: &NapCheck<'_>) -> Option<Veto> {
    let agent = check.agent;
    if agent.turn_active || agent.permission_sent || !agent.active_tool_ids.is_empty() || agent.pending_clear {
        return Some(Veto::Busy);
    }
    if check.has_teammates || !agent.background_spawns.is_empty() || !agent.active_subagent_tool_ids.is_empty() {
        return Some(Veto::HasHelpers);
    }
    if check.has_draft {
        return Some(Veto::HasDraft);
    }
    let last_used = check.used_at.max(agent.last_data_at);
    (check.now.saturating_sub(last_used) < check.idle_ms).then_some(Veto::TooSoon)
}

/// 送進終端機的字對「輸入列有沒有草稿」的影響：打字、貼上＝有；Enter＝送出了；
/// 方向鍵、焦點通知這類控制序列不影響（None）。刪光了也還算有草稿：寧可不睡。
pub fn draft_after(data: &str) -> Option<bool> {
    const PASTE_START: &str = "\x1b[200~";
    if data.ends_with('\r') && !data.starts_with('\x1b') {
        return Some(false);
    }
    (data.starts_with(PASTE_START) || !data.starts_with('\x1b')).then_some(true)
}

/// pid → (父 pid, 程式名稱)
pub type Processes = HashMap<u32, (u32, String)>;

fn is_shell(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    SHELLS.contains(&name.strip_suffix(".exe").unwrap_or(&name))
}

/// pid 是不是在 root 底下（不含自己）
fn descends(pid: u32, root: u32, processes: &Processes) -> bool {
    let mut seen = HashSet::from([pid]);
    let mut current = pid;
    while let Some((parent, _)) = processes.get(&current) {
        if *parent == root {
            return true;
        }
        // pid 會重複使用，父子關係可能繞成圈
        if !seen.insert(*parent) {
            return false;
        }
        current = *parent;
    }
    false
}

/// root 底下（不含自己）有沒有 shell
pub fn has_shell_under(root: u32, processes: &Processes) -> bool {
    processes.iter().any(|(pid, (_, name))| *pid != root && is_shell(name) && descends(*pid, root, processes))
}

/// Claude 的程序名稱。Mac 用 npm 裝的 Claude 看到的是 node
const CLAUDE_PROCESSES: &[&str] = if cfg!(windows) { &["claude"] } else { &["claude", "node"] };

fn is_claude(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    CLAUDE_PROCESSES.contains(&name.strip_suffix(".exe").unwrap_or(&name))
}

/// 終端機（root 是它的第一個程序）現在收字的是不是一般的 shell。工坊用轉接程式開 Claude，Claude 結束後同一個終端機會留下
/// 一個 shell（Windows 是轉接程式的子程序，Mac 是轉接程式直接換成它）；在裡面又打 `claude` 就又是 Claude 在收字。
/// Claude 自己跑指令用的 shell 在 Claude 底下，不是 root 的直接子程序，不會誤認。
pub fn is_shell_in_front(root: u32, processes: &Processes) -> bool {
    processes
        .iter()
        .filter(|(pid, (parent, name))| (**pid == root || *parent == root) && is_shell(name))
        .any(|(shell, _)| !processes.iter().any(|(pid, (_, name))| is_claude(name) && descends(*pid, *shell, processes)))
}

/// 對話紀錄裡有沒有用過定時喚醒。讀不到就當作有（不睡）。檔案可能幾十 MB，只在其他條件都過了才呼叫。
pub fn uses_timers(transcript: &Path) -> bool {
    let Ok(file) = std::fs::File::open(transcript) else { return true };
    BufReader::new(file).split(b'\n').any(|line| match line {
        Ok(line) => {
            let line = String::from_utf8_lossy(&line);
            TIMER_TOOLS.iter().any(|tool| line.contains(tool))
        }
        Err(_) => true,
    })
}

#[cfg(windows)]
pub fn running_processes() -> Option<Processes> {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
    };
    // SAFETY: 快照的把手檢查過才用、用完就關；entry 是全零加上 dwSize，符合 API 要求
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return None;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut all = Processes::new();
        let mut has_entry = Process32FirstW(snapshot, &mut entry) != 0;
        while has_entry {
            let length = entry.szExeFile.iter().position(|unit| *unit == 0).unwrap_or(entry.szExeFile.len());
            all.insert(entry.th32ProcessID, (entry.th32ParentProcessID, String::from_utf16_lossy(&entry.szExeFile[..length])));
            has_entry = Process32NextW(snapshot, &mut entry) != 0;
        }
        CloseHandle(snapshot);
        (!all.is_empty()).then_some(all)
    }
}

#[cfg(not(windows))]
pub fn running_processes() -> Option<Processes> {
    let output = std::process::Command::new("ps").args(["-A", "-o", "pid=,ppid=,comm="]).output().ok()?;
    let all: Processes = String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let (pid, rest) = line.trim_start().split_once(char::is_whitespace)?;
            let (parent, command) = rest.trim_start().split_once(char::is_whitespace)?;
            // 登入 shell 的名字前面有一個 -
            let name = command.trim().rsplit('/').next()?.trim_start_matches('-').to_owned();
            Some((pid.parse().ok()?, (parent.parse().ok()?, name)))
        })
        .collect();
    (!all.is_empty()).then_some(all)
}

/// 程序與對話紀錄這兩項（會碰系統，不能在 World 執行緒上跑）。查不到程序就不睡。
pub fn is_quiet_outside(session: &TerminalSession, transcript: &Path, processes: &Processes) -> bool {
    session.pid().is_some_and(|pid| processes.contains_key(&pid) && !has_shell_under(pid, processes)) && !uses_timers(transcript)
}

/// 還沒睡、是我們開的終端機的 agent 裡，記憶體條件都過的
pub struct Candidate {
    pub id: AgentId,
    pub session: Arc<TerminalSession>,
    pub transcript: PathBuf,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::agent::{test_support::agent, BackgroundSpawn};

    const MINUTE: u64 = 60_000;

    fn check(agent: &AgentState) -> NapCheck<'_> {
        NapCheck { agent, has_teammates: false, has_draft: false, used_at: MINUTE, now: 40 * MINUTE, idle_ms: 30 * MINUTE }
    }

    #[test]
    fn only_a_long_idle_agent_may_sleep() {
        let idle = agent(1);
        assert_eq!(veto(&check(&idle)), None);
        assert_eq!(veto(&NapCheck { used_at: 11 * MINUTE, ..check(&idle) }), Some(Veto::TooSoon));
        let talked = AgentState { last_data_at: 20 * MINUTE, ..agent(1) };
        assert_eq!(veto(&check(&talked)), Some(Veto::TooSoon));
    }

    #[test]
    fn work_helpers_and_drafts_keep_it_awake() {
        assert_eq!(veto(&check(&AgentState { turn_active: true, ..agent(1) })), Some(Veto::Busy));
        assert_eq!(veto(&check(&AgentState { permission_sent: true, ..agent(1) })), Some(Veto::Busy));
        let mut asking = agent(1);
        asking.active_tool_ids.insert("t".into());
        assert_eq!(veto(&check(&asking)), Some(Veto::Busy));
        let mut spawning = agent(1);
        spawning.background_spawns.insert("bg".into(), BackgroundSpawn::default());
        assert_eq!(veto(&check(&spawning)), Some(Veto::HasHelpers));
        let idle = agent(1);
        assert_eq!(veto(&NapCheck { has_teammates: true, ..check(&idle) }), Some(Veto::HasHelpers));
        assert_eq!(veto(&NapCheck { has_draft: true, ..check(&idle) }), Some(Veto::HasDraft));
    }

    #[test]
    fn typing_makes_a_draft_and_enter_sends_it() {
        assert_eq!(draft_after("a"), Some(true));
        assert_eq!(draft_after("\x1b[200~貼上\r\n兩行\x1b[201~"), Some(true));
        assert_eq!(draft_after("\r"), Some(false));
        assert_eq!(draft_after("hi\r"), Some(false));
        // 焦點通知、方向鍵、Alt+Enter 換行
        ["\x1b[I", "\x1b[O", "\x1b[A", "\x1b\r"].into_iter().for_each(|keys| assert_eq!(draft_after(keys), None, "{keys:?}"));
    }

    #[test]
    fn a_shell_anywhere_below_counts_but_mcp_servers_do_not() {
        let entry = |pid: u32, parent: u32, name: &str| (pid, (parent, name.to_owned()));
        let mcp = [entry(10, 1, "claude.exe"), entry(11, 10, "cmd.exe"), entry(12, 11, "node.exe"), entry(90, 1, "bash.exe")];
        assert!(!has_shell_under(10, &mcp.clone().into()));
        let deep: Processes = mcp.into_iter().chain([entry(13, 12, "Bash.EXE")]).collect();
        assert!(has_shell_under(10, &deep));
        // 父子關係繞成圈也要停得下來
        assert!(!has_shell_under(10, &[entry(20, 21, "sh"), entry(21, 20, "sh")].into()));
    }

    #[test]
    fn a_shell_is_in_front_only_after_claude_ended() {
        let entry = |pid: u32, parent: u32, name: &str| (pid, (parent, name.to_owned()));
        // 轉接程式（10）→ Claude（11）→ 它跑指令用的 bash（12）
        let running: Processes = [entry(10, 1, "claude.exe"), entry(11, 10, "claude.exe"), entry(12, 11, "bash.exe")].into();
        assert!(!is_shell_in_front(10, &running));
        // Claude 結束，轉接程式開了 bash（Git Bash 會再生一個自己）
        let ended: Processes = [entry(10, 1, "claude.exe"), entry(20, 10, "bash.exe"), entry(21, 20, "bash.exe")].into();
        assert!(is_shell_in_front(10, &ended));
        // 在那個 bash 裡又打 claude
        let restarted: Processes = ended.into_iter().chain([entry(30, 21, "claude.exe"), entry(31, 30, "claude.exe")]).collect();
        assert!(!is_shell_in_front(10, &restarted));
        // Mac：轉接程式直接換成 shell，root 自己就是
        assert!(is_shell_in_front(10, &[entry(10, 1, "zsh")].into()));
        // 別的終端機的 shell 不算
        assert!(!is_shell_in_front(10, &[entry(10, 1, "claude.exe"), entry(90, 1, "bash.exe")].into()));
    }

    #[test]
    fn timers_in_the_transcript_keep_it_awake() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.jsonl");
        assert!(uses_timers(&file), "讀不到就不睡");
        std::fs::write(&file, "{\"text\":\"聊到 ScheduleWakeup\"}\n").unwrap();
        assert!(!uses_timers(&file));
        std::fs::write(&file, "{}\n{\"type\":\"tool_use\",\"name\":\"CronCreate\"}\n").unwrap();
        assert!(uses_timers(&file));
    }

    #[test]
    fn this_process_is_listed() {
        assert!(running_processes().unwrap().contains_key(&std::process::id()));
    }
}
