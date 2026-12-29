//! 還在跑的 Claude：Claude Code 每個執行中的程序會在 ~/.claude/sessions/<pid>.json 記下 session id 與工作資料夾，
//! 程序結束後檔案可能留著，所以要再確認那個 pid 還活著。
//! 重開工坊時問要不要接回對話（session-restore.js）用它判斷哪些對話還有 Claude 在跑。

use std::{collections::HashSet, path::PathBuf};

use serde_json::{json, Value};

fn sessions_dir() -> Option<PathBuf> {
    let home = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))?;
    Some(PathBuf::from(home).join(".claude").join("sessions"))
}

/// 目前所有程序的 pid
#[cfg(windows)]
pub(crate) fn running_pids() -> HashSet<u32> {
    use windows::Win32::{
        Foundation::CloseHandle,
        System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS},
    };
    let mut pids = HashSet::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return pids;
        };
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut has_entry = Process32FirstW(snapshot, &mut entry).is_ok();
        while has_entry {
            pids.insert(entry.th32ProcessID);
            has_entry = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    pids
}

#[cfg(not(windows))]
pub(crate) fn running_pids() -> HashSet<u32> {
    let Ok(output) = std::process::Command::new("ps").args(["-A", "-o", "pid="]).output() else {
        return HashSet::new();
    };
    String::from_utf8_lossy(&output.stdout).lines().filter_map(|line| line.trim().parse().ok()).collect()
}

/// 留下 pid 還活著的 session 檔（純計算：檔案內容與活著的 pid 由外面給）
fn live_entries(files: Vec<(u32, Value)>, running: &HashSet<u32>) -> Vec<Value> {
    files
        .into_iter()
        .filter(|(pid, _)| running.contains(pid))
        .filter_map(|(_, info)| Some(json!({ "session": info["sessionId"].as_str()?, "cwd": info["cwd"].as_str().unwrap_or("") })))
        .collect()
}

/// ~/.claude/sessions 裡每個 <pid>.json 的 (pid, 內容)
pub(crate) fn session_files() -> Vec<(u32, Value)> {
    let Some(entries) = sessions_dir().and_then(|dir| std::fs::read_dir(dir).ok()) else {
        return Vec::new();
    };
    entries
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let pid = path.file_stem()?.to_str()?.parse().ok()?;
            let info = serde_json::from_str(&std::fs::read_to_string(&path).ok()?).ok()?;
            Some((pid, info))
        })
        .collect()
}

/// [{ session, cwd }]：還在跑的 Claude
#[tauri::command]
pub async fn claude_live_sessions() -> Vec<Value> {
    tauri::async_runtime::spawn_blocking(move || claude_live_sessions_now()).await.unwrap_or_default()
}

/// claude_live_sessions 的本體：會讀檔或查系統，所以在背景執行緒跑，不佔住其他指令共用的執行緒
fn claude_live_sessions_now() -> Vec<Value> {
    live_entries(session_files(), &running_pids())
}

fn base_name(path: &str) -> &str {
    path.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or("")
}

/// Claude Code 對話紀錄資料夾的編碼：英文字母與數字以外都換成 -（跟 chats.rs 的 encode 一樣）
fn encoded(path: &str) -> String {
    path.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

/// 找到的 Claude：pid、工作資料夾、是不是 Claude 桌面版開的（session 檔的 entrypoint 是 claude-desktop）、
/// 是不是 Claude 的背景 session（session 檔的 kind 是 bg：由 Claude 的常駐程序養著，關掉看它的終端機它也還在跑）
#[derive(Debug, PartialEq)]
struct Picked {
    pid: u32,
    cwd: String,
    is_desktop: bool,
    is_detached: bool,
}

/// 外部 agent 是哪個還活著的 Claude 程序：有 session id 就用它對；沒有就用資料夾名稱對。
/// 外部 agent 的名稱是 pixel-agents 從對話紀錄資料夾的編碼名稱（C--Users-...）來的：有時是整串，
/// 有時只有最後一段（pixel-agents-app → app、桌面版的 scratch-2026-12-13-1d0459 → 1d0459），都認得（純計算）
fn pick_session(files: &[(u32, Value)], running: &HashSet<u32>, session: Option<&str>, folder: Option<&str>) -> Option<Picked> {
    let alive = || files.iter().filter(|(pid, _)| running.contains(pid));
    let cwd_of = |info: &Value| info["cwd"].as_str().unwrap_or("").to_string();
    let by_session = session.and_then(|session| alive().find(|(_, info)| info["sessionId"].as_str() == Some(session)));
    let is_folder = |info: &Value, folder: &str| {
        let cwd = cwd_of(info);
        let code = encoded(cwd.trim_end_matches(['\\', '/']));
        base_name(&cwd) == folder || code == folder || code.ends_with(&format!("-{folder}"))
    };
    let by_folder = || folder.filter(|folder| !folder.is_empty()).and_then(|folder| alive().find(|(_, info)| is_folder(info, folder)));
    by_session
        .or_else(by_folder)
        .map(|(pid, info)| Picked {
            pid: *pid,
            cwd: cwd_of(info),
            is_desktop: info["entrypoint"].as_str() == Some("claude-desktop"),
            is_detached: info["kind"].as_str() == Some("bg"),
        })
}

/// 別的 agent 已經認走的 Claude，不能再靠「資料夾名稱一樣」對給這個 agent：工坊重開後，上一輪的對話會變成殘留的外部 agent，
/// 在同一個資料夾再開一個 agent 時，殘留的那個會被當成還活著、一直留在畫面上。claimed＝畫面上所有 agent 的 session（純計算）
fn without_claimed(files: &[(u32, Value)], claimed: &HashSet<&str>, own: Option<&str>) -> Vec<(u32, Value)> {
    files
        .iter()
        .filter(|(_, info)| info["sessionId"].as_str().is_none_or(|session| Some(session) == own || !claimed.contains(session)))
        .cloned()
        .collect()
}

/// Claude 桌面版開的 Claude：它的視窗就是桌面版的主視窗（程式檔名 Claude.exe，跟命令列的 claude.exe 同名但沒有視窗）（純計算）
fn desktop_window(windows: &[TopWindow], exe_of: impl Fn(u32) -> Option<String>) -> Option<(isize, u32)> {
    windows
        .iter()
        .find(|(_, owner, _)| exe_of(*owner).is_some_and(|exe| exe.eq_ignore_ascii_case("claude.exe")))
        .map(|(hwnd, owner, _)| (*hwnd, *owner))
}

/// 從 pid 往上的程序鏈（自己在最前面）；parents 是 pid → 父 pid。防止 pid 重複利用造成的迴圈（純計算）
pub(crate) fn ancestors(pid: u32, parents: &std::collections::HashMap<u32, u32>) -> Vec<u32> {
    std::iter::successors(Some(pid), |current| parents.get(current).copied().filter(|parent| *parent != 0 && parent != current))
        .scan(HashSet::new(), |seen, pid| seen.insert(pid).then_some(pid))
        .collect()
}

/// 頂層視窗：(視窗代號, 所屬 pid, 標題)
type TopWindow = (isize, u32, String);

/// 終端機分頁：(分頁裡第一個程式的 pid, 分頁所在的視窗, 那個視窗屬於的 pid)。
/// Windows 的新式終端機（Windows Terminal、VS Code／Cursor／JetBrains 的內建終端機、WezTerm…）每個分頁都有一個
/// 看不到的 PseudoConsoleWindow，屬於分頁裡的殼層程序，它的 owner 就是分頁所在的那個視窗
type ConsoleTab = (u32, isize, u32);

/// 桌面上現在有的視窗
#[derive(Default)]
struct Desktop {
    windows: Vec<TopWindow>,
    consoles: Vec<ConsoleTab>,
}

/// 沿程序鏈往上找最近的終端機分頁，回它所在的視窗：同一個程式開了好幾個視窗也對得到正確的那一個，不必猜標題。
/// 小程式自己的終端機不算（那是小程式裡的 agent）（純計算）
fn console_host(chain: &[u32], consoles: &[ConsoleTab], own_pid: u32) -> Option<(isize, u32)> {
    chain
        .iter()
        .take_while(|pid| **pid != own_pid)
        .find_map(|pid| consoles.iter().find(|(client, _, host)| client == pid && *host != own_pid))
        .map(|(_, hwnd, host)| (*hwnd, *host))
}

/// 要叫到前面的視窗：從 Claude 自己往上找第一個有視窗的程序（終端機、VS Code）。
/// 同一個程序有好幾個視窗（VS Code 開了好幾個專案）時，挑標題含資料夾名稱的（純計算）
fn pick_window(chain: &[u32], windows: &[TopWindow], folder: Option<&str>, own_pid: u32) -> Option<isize> {
    let folder = folder.filter(|folder| !folder.is_empty()).map(str::to_lowercase);
    // 小程式裡的 agent 在背景開的 Claude 會往上找到小程式自己：那不是它「所在的視窗」
    chain.iter().take_while(|pid| **pid != own_pid).find_map(|pid| {
        let owned: Vec<&TopWindow> = windows.iter().filter(|(_, owner, _)| owner == pid).collect();
        let matching = folder.as_ref().and_then(|folder| owned.iter().find(|(_, _, title)| title.to_lowercase().contains(folder.as_str())));
        matching.or(owned.first()).map(|(hwnd, _, _)| *hwnd)
    })
}

/// 程序鏈斷掉時（Git Bash 啟動程式時中間那層會先結束，往上找不到 VS Code）：改找標題含資料夾名稱的視窗，
/// 小程式自己的視窗（own_pid）不算（純計算）
/// 標題有一整段（用 " - " 分開）等於資料夾名稱的優先：VS Code 等編輯器的標題是「檔案 - 資料夾 - 程式名稱」；
/// 只是路徑裡碰巧含到的（例如終端機標題是執行中的程式路徑）排後面
fn window_by_title(windows: &[TopWindow], folder: Option<&str>, own_pid: u32) -> Option<isize> {
    let folder = folder.filter(|folder| !folder.is_empty())?.to_lowercase();
    let candidates = || windows.iter().filter(|(_, pid, _)| *pid != own_pid).map(|(hwnd, _, title)| (*hwnd, title.to_lowercase()));
    let is_segment = |title: &str| title.split(" - ").any(|segment| segment.trim() == folder);
    candidates()
        .find(|(_, title)| is_segment(title))
        .or_else(|| candidates().find(|(_, title)| title.contains(&folder)))
        .map(|(hwnd, _)| hwnd)
}

/// 外部 Claude 在哪裡（純計算的結果）
#[derive(Debug, PartialEq)]
enum Location {
    /// 找到它所在的視窗：視窗代號與那個視窗屬於的程序
    Window { hwnd: isize, owner: u32 },
    /// 小程式裡某個 agent 在背景開的 Claude，沒有自己的視窗
    Background,
    /// Claude 的背景 session：由 Claude 的常駐程序養著，沒有視窗
    Detached,
    /// 還在跑，但找不到視窗（例如從已經關掉的終端機開的）
    NoWindow,
}

/// 找它所在的視窗：先找它所在的終端機分頁，再沿著程序鏈往上找有視窗的程序（cmd、PowerShell 的舊式主控台視窗屬於殼層自己），
/// 鏈斷掉了才用資料夾名稱比對視窗標題（純計算）
fn locate(chain: &[u32], desktop: &Desktop, folder: Option<&str>, own_pid: u32) -> Location {
    if let Some((hwnd, owner)) = console_host(chain, &desktop.consoles, own_pid) {
        return Location::Window { hwnd, owner };
    }
    let windows = &desktop.windows;
    let hwnd = pick_window(chain, windows, folder, own_pid).or_else(|| window_by_title(windows, folder, own_pid));
    let owner = hwnd.and_then(|hwnd| windows.iter().find(|(other, _, _)| *other == hwnd)).map(|(_, owner, _)| *owner);
    match (hwnd, owner) {
        (Some(hwnd), Some(owner)) => Location::Window { hwnd, owner },
        _ if chain.contains(&own_pid) => Location::Background,
        _ => Location::NoWindow,
    }
}

/// 程式檔名 → 卡片上的短名稱與滑鼠提示的完整名稱（純計算）
fn host_label(exe: &str) -> (String, String) {
    let lower = exe.to_lowercase();
    let stem = lower.trim_end_matches(".exe");
    let (short, full) = match stem {
        "code" => ("VS Code", "Visual Studio Code"),
        "code - insiders" => ("VS Code", "Visual Studio Code Insiders"),
        "cursor" => ("Cursor", "Cursor"),
        "windsurf" => ("Windsurf", "Windsurf"),
        "windowsterminal" | "wt" => ("終端機", "Windows Terminal"),
        "mintty" | "bash" | "sh" | "git-bash" => ("終端機", "Git Bash"),
        "wezterm-gui" | "wezterm" => ("終端機", "WezTerm"),
        "alacritty" => ("終端機", "Alacritty"),
        "tabby" => ("終端機", "Tabby"),
        "hyper" => ("終端機", "Hyper"),
        "warp" => ("終端機", "Warp"),
        "conemu" | "conemu64" | "conemuc" | "conemuc64" => ("終端機", "ConEmu"),
        "wsl" | "wslhost" => ("終端機", "WSL"),
        "nu" => ("終端機", "Nushell"),
        "zed" => ("Zed", "Zed"),
        "kiro" => ("Kiro", "Kiro"),
        "trae" => ("Trae", "Trae"),
        "antigravity" => ("Antigravity", "Antigravity"),
        "vscodium" => ("VSCodium", "VSCodium"),
        "sublime_text" => ("Sublime", "Sublime Text"),
        "devenv" => ("VS", "Visual Studio"),
        "cmd" | "conhost" | "openconsole" => ("終端機", "命令提示字元"),
        "powershell" | "pwsh" => ("終端機", "PowerShell"),
        "claude" => ("Claude", "Claude 桌面版"),
        name if name.starts_with("idea") || name.starts_with("pycharm") || name.starts_with("webstorm") || name.starts_with("rider") || name.starts_with("goland") || name.starts_with("clion") || name.starts_with("phpstorm") || name.starts_with("rustrover") || name.starts_with("studio64") => ("JetBrains", "JetBrains IDE"),
        _ => return (exe.trim_end_matches(".exe").to_string(), exe.to_string()),
    };
    (short.to_string(), full.to_string())
}

/// 目前所有程序：pid → (父 pid, 程式檔名)
#[cfg(windows)]
fn processes() -> std::collections::HashMap<u32, (u32, String)> {
    use windows::Win32::{
        Foundation::CloseHandle,
        System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS},
    };
    let mut all = std::collections::HashMap::new();
    unsafe {
        let Ok(snapshot) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
            return all;
        };
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut has_entry = Process32FirstW(snapshot, &mut entry).is_ok();
        while has_entry {
            let length = entry.szExeFile.iter().position(|c| *c == 0).unwrap_or(entry.szExeFile.len());
            all.insert(entry.th32ProcessID, (entry.th32ParentProcessID, String::from_utf16_lossy(&entry.szExeFile[..length])));
            has_entry = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    all
}

/// 程序清單裡有哪些 pid（純計算）
#[cfg(windows)]
fn pids_of(all: &std::collections::HashMap<u32, (u32, String)>) -> HashSet<u32> {
    all.keys().copied().collect()
}

/// pid → 父 pid（ide.rs 用它從 Claude 程序往上找啟動它的 claude-shim）
#[cfg(windows)]
pub(crate) fn parent_pids() -> std::collections::HashMap<u32, u32> {
    processes().into_iter().map(|(pid, (parent, _))| (pid, parent)).collect()
}

/// pid → 程式檔名（instances.rs 確認登記的 pid 真的還是工坊）
#[cfg(windows)]
pub(crate) fn process_names() -> std::collections::HashMap<u32, String> {
    processes().into_iter().map(|(pid, (_, name))| (pid, name)).collect()
}

/// pid → 程式名稱。`comm` 在 Mac 是完整路徑（可能有空白），取最後一段；Linux 會截在 15 個字
#[cfg(not(windows))]
pub(crate) fn process_names() -> std::collections::HashMap<u32, String> {
    let Ok(output) = std::process::Command::new("ps").args(["-A", "-o", "pid=,comm="]).output() else {
        return std::collections::HashMap::new();
    };
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let (pid, command) = line.trim_start().split_once(char::is_whitespace)?;
            let name = command.trim().rsplit('/').next()?.to_string();
            Some((pid.parse().ok()?, name))
        })
        .collect()
}

#[cfg(not(windows))]
pub(crate) fn parent_pids() -> std::collections::HashMap<u32, u32> {
    let Ok(output) = std::process::Command::new("ps").args(["-A", "-o", "pid=,ppid="]).output() else {
        return std::collections::HashMap::new();
    };
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            Some((parts.next()?.parse().ok()?, parts.next()?.parse().ok()?))
        })
        .collect()
}

/// 終端機分頁那個看不到的視窗的類別名稱
#[cfg(windows)]
const CONSOLE_TAB_CLASS: &str = "PseudoConsoleWindow";

/// 看得到、不是附屬視窗、有標題的頂層視窗，加上每個終端機分頁所在的視窗（見 ConsoleTab）
#[cfg(windows)]
fn desktop() -> Desktop {
    use windows::{
        core::BOOL,
        Win32::{
            Foundation::{HWND, LPARAM},
            UI::WindowsAndMessaging::{EnumWindows, GetClassNameW, GetWindow, GetWindowTextW, GetWindowThreadProcessId, IsWindowVisible, GW_OWNER},
        },
    };
    unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
        let desktop = &mut *(lparam.0 as *mut Desktop);
        let owner = GetWindow(hwnd, GW_OWNER).ok().filter(|owner| !owner.is_invalid());
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        let mut buffer = [0u16; 512];
        if let Some(host) = owner {
            let length = GetClassNameW(hwnd, &mut buffer);
            if String::from_utf16_lossy(&buffer[..length.max(0) as usize]) == CONSOLE_TAB_CLASS {
                let mut host_pid = 0u32;
                GetWindowThreadProcessId(host, Some(&mut host_pid));
                desktop.consoles.push((pid, host.0 as isize, host_pid));
            }
        } else if IsWindowVisible(hwnd).as_bool() {
            let length = GetWindowTextW(hwnd, &mut buffer);
            if length > 0 {
                desktop.windows.push((hwnd.0 as isize, pid, String::from_utf16_lossy(&buffer[..length as usize])));
            }
        }
        true.into()
    }
    let mut desktop = Desktop::default();
    unsafe {
        let _ = EnumWindows(Some(collect), LPARAM(&mut desktop as *mut Desktop as isize));
    }
    desktop
}

#[cfg(windows)]
fn bring_to_front(hwnd: isize) -> Result<(), String> {
    use windows::Win32::{
        Foundation::HWND,
        UI::WindowsAndMessaging::{IsIconic, SetForegroundWindow, ShowWindow, SW_RESTORE},
    };
    let hwnd = HWND(hwnd as *mut core::ffi::c_void);
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        // 使用者剛點了小程式（小程式在前景），Windows 允許把前景交給別的視窗
        if !SetForegroundWindow(hwnd).as_bool() {
            return Err("Windows 不讓切換視窗".to_string());
        }
    }
    Ok(())
}

/// 找到的 Claude 在哪個視窗：桌面版開的找桌面版的主視窗；其他的沿程序鏈往上找，斷了再比對視窗標題。
/// 比對標題用 Claude 自己記的真實資料夾名稱（卡片上的名稱可能是編碼過的）
#[cfg(windows)]
fn location_of(picked: &Picked, all: &std::collections::HashMap<u32, (u32, String)>, desktop: &Desktop) -> Location {
    // 背景 session 的上層是 Claude 的常駐程序，不在任何視窗裡：不往下找，免得用資料夾名稱對到不相干的視窗
    if picked.is_detached {
        return Location::Detached;
    }
    if picked.is_desktop {
        if let Some((hwnd, owner)) = desktop_window(&desktop.windows, |pid| all.get(&pid).map(|(_, exe)| exe.clone())) {
            return Location::Window { hwnd, owner };
        }
    }
    let parents: std::collections::HashMap<u32, u32> = all.iter().map(|(pid, (parent, _))| (*pid, *parent)).collect();
    let folder = Some(base_name(&picked.cwd)).filter(|name| !name.is_empty());
    locate(&ancestors(picked.pid, &parents), desktop, folder, std::process::id())
}

/// 外部 agent 的提示泡泡被點：把那個 Claude 所在的視窗（VS Code、終端機）叫到最前面讓使用者回答。
/// 只能叫出視窗，沒辦法切到視窗裡的某個終端機分頁。
/// 回 true＝叫出來了；false＝那個 Claude 已經結束（卡片幾秒內會自己消失，頁面不必跳對話框）；Err＝還在跑但叫不出視窗
#[tauri::command]
pub async fn external_focus(session: Option<String>, folder: Option<String>) -> Result<bool, String> {
    tauri::async_runtime::spawn_blocking(move || external_focus_now(session, folder)).await.map_err(|e| e.to_string())?
}

/// external_focus 的本體：會讀檔或查系統，所以在背景執行緒跑，不佔住其他指令共用的執行緒
fn external_focus_now(session: Option<String>, folder: Option<String>) -> Result<bool, String> {
    #[cfg(windows)]
    {
        // 程序清單只拍一次：活著的 pid 與程序鏈都從同一份來（列舉全系統的程序不便宜）
        let all = processes();
        let Some(picked) = pick_session(&session_files(), &pids_of(&all), session.as_deref(), folder.as_deref()) else {
            return Ok(false);
        };
        match location_of(&picked, &all, &desktop()) {
            Location::Window { hwnd, .. } => bring_to_front(hwnd).map(|()| true),
            Location::Background => Err("它是小程式裡某個 agent 在背景開的 Claude，沒有自己的視窗可以叫出來".to_string()),
            Location::Detached => Err("這是 Claude 的背景 session：關掉終端機後它還在背景跑，沒有視窗可以叫出來".to_string()),
            Location::NoWindow => Err("找不到它所在的視窗（可能是從已經關掉的終端機開的）".to_string()),
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (session, folder);
        Err("這個平台的工坊還不能把別的視窗叫到前面，請自己切到開著這個 Claude 的終端機".to_string())
    }
}

/// 卡片徽章要寫外部 agent 是用什麼開的：agents 是 [{ agentId, session, folder }]，
/// claimed 是畫面上所有 agent（含工坊自己開的）的 session，見 without_claimed。
/// 回傳 { agentId: { short, full } }（short 放卡片上、full 放滑鼠提示）。已經結束的回「已結束」（pixel-agents 幾秒內就會自己拿掉它）
#[tauri::command]
pub async fn external_hosts(agents: Vec<Value>, claimed: Option<Vec<String>>) -> Value {
    tauri::async_runtime::spawn_blocking(move || external_hosts_now(agents, claimed)).await.unwrap_or_else(|_| json!({}))
}

/// external_hosts 的本體：會讀檔或查系統，所以在背景執行緒跑，不佔住其他指令共用的執行緒
fn external_hosts_now(agents: Vec<Value>, claimed: Option<Vec<String>>) -> Value {
    #[cfg(windows)]
    {
        let files = session_files();
        // 程序清單只拍一次（卡片上有外部 agent 時每 5 秒會問一次）：活著的 pid 從同一份清單取，不另外再列舉一次
        let all = processes();
        let running = pids_of(&all);
        let windows = desktop();
        let claimed: HashSet<&str> = claimed.iter().flatten().map(String::as_str).collect();
        let label = |agent: &Value| {
            let candidates = without_claimed(&files, &claimed, agent["session"].as_str());
            let Some(picked) = pick_session(&candidates, &running, agent["session"].as_str(), agent["folder"].as_str()) else {
                return json!({ "short": "已結束", "full": "這個 Claude 已經關掉了，很快會自己消失" });
            };
            match location_of(&picked, &all, &windows) {
                Location::Window { owner, .. } => {
                    let (short, full) = host_label(all.get(&owner).map(|(_, exe)| exe.as_str()).unwrap_or(""));
                    json!({ "short": short, "full": format!("在 {full} 裡開的，點一下叫出那個視窗") })
                }
                Location::Background => json!({ "short": "背景", "full": "小程式裡某個 agent 在背景開的 Claude，沒有自己的視窗" }),
                Location::Detached => json!({ "short": "背景", "full": "Claude 的背景 session：關掉終端機後還在背景跑，沒有視窗" }),
                Location::NoWindow => json!({ "short": "外部", "full": "在小程式外面開的，但找不到它所在的視窗" }),
            }
        };
        let entries: serde_json::Map<String, Value> = agents.iter().filter_map(|agent| Some((agent["agentId"].as_u64()?.to_string(), label(agent)))).collect();
        Value::Object(entries)
    }
    #[cfg(not(windows))]
    {
        let _ = (agents, claimed);
        json!({})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 殘留的外部 agent（session 已經不在）不能因為「同一個資料夾有別的 agent 的 Claude」就被當成還活著
    #[test]
    fn a_claude_owned_by_another_agent_is_not_matched_by_folder() {
        let files = vec![(10, json!({ "sessionId": "new", "cwd": r"C:\work\app" })), (20, json!({ "sessionId": "rotated", "cwd": r"C:\work\web" }))];
        let running = HashSet::from([10, 20]);
        let claimed = HashSet::from(["old", "new", "stale"]);
        let pid = |session, folder| pick_session(&without_claimed(&files, &claimed, session), &running, session, folder).map(|picked| picked.pid);
        assert_eq!(pid(Some("old"), Some("app")), None, "app 資料夾那個 Claude 是別的 agent 的");
        assert_eq!(pid(Some("new"), Some("app")), Some(10), "自己的 session 照樣對得到");
        assert_eq!(pid(Some("stale"), Some("web")), Some(20), "沒人認走的（Claude 換了 session）還是用資料夾對");
    }

    #[test]
    fn keeps_only_sessions_whose_process_is_running() {
        let files = vec![
            (10, json!({ "sessionId": "a", "cwd": "C:\\work\\app" })),
            (20, json!({ "sessionId": "b", "cwd": "C:\\work\\web" })),
            (30, json!({ "cwd": "沒有 session id" })),
        ];
        let running = HashSet::from([10, 30]);
        assert_eq!(live_entries(files, &running), vec![json!({ "session": "a", "cwd": "C:\\work\\app" })]);
    }

    #[test]
    fn picks_session_by_id_then_folder() {
        let files = vec![
            (10, json!({ "sessionId": "a", "cwd": r"C:\work\app" })),
            (20, json!({ "sessionId": "b", "cwd": r"C:\work\web\" })),
            (30, json!({ "sessionId": "c", "cwd": r"C:\work\dead" })),
            (40, json!({ "sessionId": "d", "cwd": r"C:\Users\me\AI協助整理" })),
            (50, json!({ "sessionId": "e", "cwd": r"C:\Users\me\Claude\scratch-2026-12-13-1d0459", "entrypoint": "claude-desktop" })),
        ];
        let running = HashSet::from([10, 20, 40, 50]);
        let pid = |session, folder| pick_session(&files, &running, session, folder).map(|picked| picked.pid);
        assert_eq!(pid(Some("b"), None), Some(20));
        assert_eq!(pid(None, Some("app")), Some(10));
        assert_eq!(pid(Some("zzz"), Some("web")), Some(20), "session 對不到就用資料夾");
        assert_eq!(pid(Some("c"), Some("dead")), None, "程序已經結束");
        // 卡片名稱是對話紀錄資料夾的編碼名稱：整串，或只有最後一段
        assert_eq!(pid(None, Some("C--Users-me-AI----")), Some(40));
        assert_eq!(pid(None, Some("1d0459")), Some(50));
        assert_eq!(
            pick_session(&files, &running, Some("e"), None),
            Some(Picked { pid: 50, cwd: r"C:\Users\me\Claude\scratch-2026-12-13-1d0459".to_string(), is_desktop: true, is_detached: false })
        );
        assert_eq!(pick_session(&files, &running, Some("a"), None).map(|picked| picked.is_desktop), Some(false));
        // Claude 的背景 session（kind 是 bg）要認得出來：它沒有視窗
        let detached = vec![(70, json!({ "sessionId": "f", "cwd": r"C:\work\app", "kind": "bg" }))];
        assert_eq!(pick_session(&detached, &HashSet::from([70]), Some("f"), None).map(|picked| picked.is_detached), Some(true));
        assert_eq!(pick_session(&files, &running, Some("a"), None).map(|picked| picked.is_detached), Some(false));
    }

    #[test]
    fn desktop_window_is_the_claude_app() {
        let windows = vec![(1, 100, "app - Visual Studio Code".to_string()), (2, 300, "Claude".to_string())];
        let exe_of = |pid: u32| Some(if pid == 300 { "Claude.exe" } else { "Code.exe" }.to_string());
        assert_eq!(desktop_window(&windows, exe_of), Some((2, 300)));
        assert_eq!(desktop_window(&windows[..1], exe_of), None);
    }

    #[test]
    fn ancestors_stop_at_root_and_cycles() {
        let parents = std::collections::HashMap::from([(5, 4), (4, 3), (3, 0)]);
        assert_eq!(ancestors(5, &parents), vec![5, 4, 3]);
        let cyclic = std::collections::HashMap::from([(5, 4), (4, 5)]);
        assert_eq!(ancestors(5, &cyclic), vec![5, 4]);
    }

    #[test]
    fn picks_nearest_window_matching_folder() {
        let windows = vec![(1, 100, "其他 - Visual Studio Code".to_string()), (2, 100, "demo-webapp - Visual Studio Code".to_string()), (3, 200, "Windows PowerShell".to_string())];
        // claude(50) → shell(60) → VS Code(100)
        assert_eq!(pick_window(&[50, 60, 100], &windows, Some("DEMO-webapp"), 1), Some(2));
        assert_eq!(pick_window(&[50, 60, 100], &windows, Some("沒有"), 1), Some(1), "對不到標題就用第一個");
        assert_eq!(pick_window(&[50, 200, 100], &windows, None, 1), Some(3), "最近的有視窗的程序優先");
        assert_eq!(pick_window(&[50, 60], &windows, None, 1), None);
        // 往上碰到小程式自己（pid 60）就停：小程式裡的 agent 在背景開的 Claude
        assert_eq!(pick_window(&[50, 60, 100], &windows, None, 60), None);
    }

    /// 手動檢查用（cargo test -- --ignored --nocapture live_lookup）：對這台電腦上每個還活著的 Claude 跑一次真正的查找，
    /// 印出會叫出哪個視窗（不真的切換）
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn live_lookup() {
        let files = session_files();
        let running = running_pids();
        let parents = parent_pids();
        let desktop = desktop();
        let windows = &desktop.windows;
        let own_pid = std::process::id();
        for (pid, info) in files.iter().filter(|(pid, _)| running.contains(pid)) {
            let session = info["sessionId"].as_str();
            let cwd = info["cwd"].as_str().unwrap_or("");
            let folder = Some(base_name(cwd));
            let found = pick_session(&files, &running, session, folder).map(|picked| picked.pid);
            let chain = ancestors(*pid, &parents);
            let tab = console_host(&chain, &desktop.consoles, own_pid);
            let how = if tab.is_some() { "終端機分頁" } else { "程序鏈或標題" };
            let hwnd = match locate(&chain, &desktop, folder, own_pid) {
                Location::Window { hwnd, .. } => Some(hwnd),
                _ => None,
            };
            let title = hwnd.and_then(|hwnd| windows.iter().find(|(other, _, _)| *other == hwnd)).map(|(_, owner, title)| format!("{title}（pid {owner}）"));
            println!("pid {pid}｜{cwd}\n  找到的 pid：{found:?}｜程序鏈：{chain:?}\n  → {}（{how}）", title.unwrap_or_else(|| "找不到視窗".to_string()));
        }
        // 卡片徽章會寫的名稱（用資料夾名稱查，跟卡片一樣）
        let agents: Vec<Value> = files
            .iter()
            .filter(|(pid, _)| running.contains(pid))
            .enumerate()
            .map(|(index, (_, info))| json!({ "agentId": index, "session": info["sessionId"], "folder": base_name(info["cwd"].as_str().unwrap_or("")) }))
            .collect();
        println!("徽章：{}", tauri::async_runtime::block_on(external_hosts(agents, None)));
    }

    #[test]
    fn locates_window_background_or_nothing() {
        let windows = Desktop { windows: vec![(1, 100, "app - Visual Studio Code".to_string())], consoles: vec![] };
        assert_eq!(locate(&[50, 60, 100], &windows, Some("app"), 1), Location::Window { hwnd: 1, owner: 100 });
        // 程序鏈碰到小程式自己（60），而且標題也對不到：背景開的
        assert_eq!(locate(&[50, 60], &windows, Some("沒有"), 60), Location::Background);
        assert_eq!(locate(&[50], &windows, Some("沒有"), 60), Location::NoWindow);
    }

    #[test]
    fn terminal_tab_points_at_its_own_window() {
        // Windows Terminal（pid 100）開了兩個視窗，標題都沒有資料夾名稱；Claude（50）的殼層（60）在第二個視窗的分頁裡
        let desktop = Desktop {
            windows: vec![(1, 100, "cmd".to_string()), (2, 100, "PowerShell".to_string())],
            consoles: vec![(70, 1, 100), (60, 2, 100)],
        };
        assert_eq!(locate(&[50, 60, 100], &desktop, Some("app"), 9), Location::Window { hwnd: 2, owner: 100 });
        // 程序鏈上沒有 Windows Terminal（從檔案總管開的殼層）也對得到
        assert_eq!(locate(&[50, 60, 300], &desktop, Some("app"), 9), Location::Window { hwnd: 2, owner: 100 });
        // 小程式自己的終端機（視窗屬於小程式 9）不算外部視窗
        let own = Desktop { windows: vec![], consoles: vec![(60, 5, 9)] };
        assert_eq!(console_host(&[50, 60, 9], &own.consoles, 9), None);
        assert_eq!(locate(&[50, 60, 9], &own, Some("app"), 9), Location::Background);
        // 小程式裡的 agent 再開的終端機分頁在別的程式裡時，鏈一碰到小程式就停
        assert_eq!(console_host(&[50, 9, 60], &desktop.consoles, 9), None);
    }

    #[test]
    fn host_labels() {
        assert_eq!(host_label("Code - Insiders.exe"), ("VS Code".to_string(), "Visual Studio Code Insiders".to_string()));
        assert_eq!(host_label("WindowsTerminal.exe").0, "終端機");
        assert_eq!(host_label("pycharm64.exe").0, "JetBrains");
        assert_eq!(host_label("Zed.exe"), ("Zed".to_string(), "Zed".to_string()));
        assert_eq!(host_label("mintty.exe"), ("終端機".to_string(), "Git Bash".to_string()));
        assert_eq!(host_label("wezterm-gui.exe").1, "WezTerm");
        assert_eq!(host_label("Whatever.exe"), ("Whatever".to_string(), "Whatever.exe".to_string()));
    }

    #[test]
    fn falls_back_to_window_title_but_not_own_window() {
        let windows = vec![(1, 7, "工坊 - 求職".to_string()), (2, 100, "104履歷.md - 求職 - Visual Studio Code - Insiders".to_string())];
        assert_eq!(window_by_title(&windows, Some("求職"), 7), Some(2));
        assert_eq!(window_by_title(&windows, Some("沒有"), 7), None);
        // 終端機標題只是路徑裡含到資料夾名稱，排在編輯器（標題有一整段是資料夾名稱）後面
        let mixed = vec![(3, 200, r"C:\work\app\target\debug\app.exe".to_string()), (4, 100, "SKILL.md - app - Visual Studio Code".to_string())];
        assert_eq!(window_by_title(&mixed, Some("app"), 7), Some(4));
        assert_eq!(window_by_title(&mixed[..1], Some("app"), 7), Some(3), "沒有更好的才用路徑含到的");
        assert_eq!(window_by_title(&windows, None, 7), None);
    }
}
