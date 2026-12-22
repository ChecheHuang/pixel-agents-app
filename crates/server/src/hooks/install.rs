//! 安裝／移除 hook 與狀態列橋接，以及 hook 程式本身的放置：`claude/claudeHookInstaller.ts`、
//! `claude/statusLineInstaller.ts`、`claude/bundledScripts.ts`、`claudeUsageBridge.ts` 的 install／uninstall。
//! 遷移規則（Node → Rust）見 [`super`] 的模組說明，這裡是它的實作位置。
//!
//! 結構：設定檔的改法全部是純函式（收 `&mut Value`，回傳有沒有改），檔案操作只在外層薄薄一層
//! （[`super::claude::settings_file::mutate_claude_settings`]）。async 函式把整段同步工作放進 `spawn_blocking`
//! （設定檔讀寫有重試與 sleep，不能卡住 tokio worker）。

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde_json::{Map, Value};

use super::claude::constants::{CLAUDE_HOOK_EVENTS, HOOK_BINARY_NAME};
use super::claude::entries::{first_command_token, is_our_hook, make_hook_entry};
use super::claude::settings_file::{mutate_claude_settings, read_claude_settings};
use super::claude::statusline::{
    is_node_status_line_command, is_our_status_line, is_our_status_line_command, make_bare_status_line,
    make_status_line_command, wrapped_status_line_command,
};
use crate::core::paths::AppPaths;
use crate::persistence::config::{self as config_file, HooksConsent, ProviderKey};

/// 驗證剛放好的 hook 程式能執行時，最多等多久（防毒第一次掃描新的 exe 可能要幾秒）。
const VERIFY_TIMEOUT: Duration = Duration::from_secs(10);
/// 等驗證程序結束時的檢查間隔（只在安裝時跑一次，不是常駐輪詢）。
const VERIFY_POLL: Duration = Duration::from_millis(25);
/// hook 程式的版本旗標：印出 `pixel-agents-hook <版本>` 並以 0 結束（安裝時用來確認放好的檔案能執行）。
pub const VERSION_FLAG: &str = "--version";
/// 換版時暫放新檔、舊檔的後綴。
const NEW_SUFFIX: &str = ".new";
const OLD_SUFFIX: &str = ".old";

/// `statusLine` 不是 `{ type: "command", command }`。
pub const STATUSLINE_NOT_COMMAND_MESSAGE: &str =
    "statusLine in ~/.claude/settings.json is not a command status line — fix or remove it";
/// Windows 上使用者有自己的狀態列：照 Node 版拒絕包。Claude 在 Windows 用 Git Bash／PowerShell 執行狀態列，
/// 包住後我們用 cmd.exe 執行它，可能會壞掉（沒有使用者狀態列時照樣裝空的橋接）。
pub const STATUSLINE_WINDOWS_CUSTOM_MESSAGE: &str =
    "Usage Bars can't wrap your own status line on Windows yet — remove it from ~/.claude/settings.json to connect them";
/// 我們的指令被手動改過。
pub const STATUSLINE_EDITED_MESSAGE: &str =
    "The Pixel Agents status line in ~/.claude/settings.json was edited by hand, so the original can't be restored — fix or remove it";

/// 每種操作失敗時接在錯誤後面的結果說明（照 TS 的文字，前端會直接顯示）。
pub const HOOKS_NOT_INSTALLED: &str = "hooks not installed.";
pub const HOOK_ENTRIES_LEFT: &str = "hook entries left in place.";
pub const USAGE_BARS_NOT_CONNECTED: &str = "usage bars not connected.";
pub const STATUS_LINE_LEFT: &str = "status line left in place.";

#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    /// settings.json 存在但讀不懂：拒絕改寫（訊息照 TS）。
    #[error("Couldn't parse ~/.claude/settings.json")]
    Unparseable,
    /// 讀與寫之間一直被別人改（重試用完）。
    #[error("~/.claude/settings.json is being modified by another process")]
    ConcurrentWrite,
    #[error("hooks in ~/.claude/settings.json is not an object — fix or remove it")]
    HooksNotObject,
    #[error("hooks.{0} in ~/.claude/settings.json is not an array — fix or remove it")]
    NonArrayEvent(String),
    /// 狀態列不是 command 形式、或被手動改過、或 Windows 上不能包，不知道要還原成什麼。
    #[error("{0}")]
    StatusLineUntouchable(&'static str),
    /// 備份檔的名字被不是一般檔案的東西佔住（資料夾、斷掉的符號連結）：沒有備份就不寫。
    #[error("{} exists but is not a regular file, so no backup of settings.json could be made — move or remove it", .0.display())]
    UnusableBackup(PathBuf),
    /// 工坊沒附帶 hook 程式，或複製／驗證失敗。設定檔沒有被改。
    #[error("hook 程式無法就位：{0}")]
    Binary(String),
    /// 錯誤加上「所以結果是什麼」（TS 的 `${message} — hooks not installed.`）。
    #[error("{source} — {outcome}")]
    Outcome { source: Box<InstallError>, outcome: &'static str },
    #[error(transparent)]
    Io(#[from] io::Error),
}

impl InstallError {
    fn with_outcome(self, outcome: &'static str) -> Self {
        Self::Outcome { source: Box::new(self), outcome }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct HookInstall<'a> {
    pub paths: &'a AppPaths,
    /// 隨工坊附帶的 `pixel-agents-hook` 執行檔。
    pub binary_source: &'a Path,
}

// ── 設定檔的純計算 ─────────────────────────────────────────────

/// 一個項目拿掉我們的指令之後的樣子。
enum Slimmed {
    Unchanged,
    /// 我們的移除讓它變空：整個項目拿掉。
    Drop,
    Kept(Value),
}

/// 從一個項目移除我們的指令，保留同一項目裡別人的 hook（使用者可能把我們的指令合併進自己的項目）。
/// 垃圾元素（null、純量、沒有 hooks 陣列的物件）原樣保留：不可能是我們的，也不能讓安裝當掉。
fn without_our_hooks(entry: &Value) -> Slimmed {
    let Some(hooks) = entry.get("hooks").and_then(Value::as_array) else { return Slimmed::Unchanged };
    let kept: Vec<Value> = hooks.iter().filter(|hook| !is_our_hook(hook)).cloned().collect();
    if kept.len() == hooks.len() {
        return Slimmed::Unchanged;
    }
    if kept.is_empty() {
        return Slimmed::Drop;
    }
    let mut slimmed = entry.clone();
    slimmed["hooks"] = Value::Array(kept);
    Slimmed::Kept(slimmed)
}

/// 一個事件的項目陣列拿掉我們的指令；裡面沒有我們的東西就回 None（呼叫端不動這個 key）。
fn without_our_entries(entries: &[Value]) -> Option<Vec<Value>> {
    let filtered: Vec<Value> = entries
        .iter()
        .filter_map(|entry| match without_our_hooks(entry) {
            Slimmed::Unchanged => Some(entry.clone()),
            Slimmed::Drop => None,
            Slimmed::Kept(slimmed) => Some(slimmed),
        })
        .collect();
    (filtered != entries).then_some(filtered)
}

/// 把我們在某些事件裡的項目換掉（`keep_ours` 判斷哪些我們的項目要留下）。回傳有沒有改。
/// 只有「我們的移除讓它變空」才刪 key；使用者自己留的空陣列不動。
fn strip_ours_from_events(hooks: &mut Map<String, Value>, events: &[String]) -> bool {
    events.iter().fold(false, |changed, event| {
        let Some(filtered) = hooks.get(event).and_then(Value::as_array).and_then(|entries| without_our_entries(entries)) else {
            return changed;
        };
        if filtered.is_empty() {
            hooks.shift_remove(event);
        } else {
            hooks.insert(event.clone(), Value::Array(filtered));
        }
        true
    })
}

/// 設定物件裡的 `hooks`（要裝的話不存在就建立）。`hooks` 不是物件就拒絕：寫進陣列的 key 會在序列化時消失，
/// 寫進純量會失敗，兩種都不能假裝裝好了。
fn hooks_object_for_install(settings: &mut Value) -> Result<&mut Map<String, Value>, InstallError> {
    let root = settings.as_object_mut().ok_or(InstallError::HooksNotObject)?;
    let hooks = root.entry("hooks").or_insert_with(|| Value::Object(Map::new()));
    if hooks.is_null() {
        *hooks = Value::Object(Map::new());
    }
    hooks.as_object_mut().ok_or(InstallError::HooksNotObject)
}

pub struct InstallEntries<'a> {
    pub settings: &'a mut Value,
    /// 已經放好、驗證過的 hook 程式。
    pub binary: &'a Path,
}

/// 安裝 12 個事件（TS 的 installEntries）：先把不在清單裡的事件上我們的項目清掉（舊版裝過 UserPromptSubmit、
/// TaskCreated；不清的話舊安裝會永遠把提示文字送過來），再在每個清單事件裡「刪我們的舊項目、接上新項目」
/// ——這一步也就是把 Node 指令換成 Rust 指令。
pub fn install_entries(request: InstallEntries<'_>) -> Result<bool, InstallError> {
    let new_entry = make_hook_entry(request.binary);
    let hooks = hooks_object_for_install(request.settings)?;
    let unlisted: Vec<String> = hooks
        .iter()
        .filter(|(event, value)| !CLAUDE_HOOK_EVENTS.contains(&event.as_str()) && value.is_array())
        .map(|(event, _)| event.clone())
        .collect();
    let swept = strip_ours_from_events(hooks, &unlisted);
    let installed = CLAUDE_HOOK_EVENTS.iter().try_fold(false, |changed, event| -> Result<bool, InstallError> {
        let existing = hooks.entry(event.to_string()).or_insert_with(|| Value::Array(Vec::new()));
        let entries = existing.as_array().ok_or_else(|| InstallError::NonArrayEvent(event.to_string()))?;
        let filtered: Vec<Value> =
            without_our_entries(entries).unwrap_or_else(|| entries.clone()).into_iter().chain([new_entry.clone()]).collect();
        if &filtered == entries {
            return Ok(changed);
        }
        *existing = Value::Array(filtered);
        Ok(true)
    })?;
    Ok(swept || installed)
}

/// 移除所有我們的項目（所有事件，不只清單上的）；`hooks` 被我們清空才刪掉 `hooks`。
pub fn uninstall_entries(settings: &mut Value) -> bool {
    let Some(root) = settings.as_object_mut() else { return false };
    let Some(hooks) = root.get_mut("hooks").and_then(Value::as_object_mut) else { return false };
    let events: Vec<String> = hooks.keys().cloned().collect();
    let changed = strip_ours_from_events(hooks, &events);
    if changed && hooks.is_empty() {
        root.shift_remove("hooks");
    }
    changed
}

/// 設定裡有沒有任何我們的 hook（「任何」而不是「12 個都在」：裝了一半的 hook 照樣會執行）。走過每個事件 key，
/// 跟移除一致（不然「移除」會留下這裡說不存在的東西）。
pub fn has_our_hooks(settings: &Value) -> bool {
    settings.get("hooks").and_then(Value::as_object).is_some_and(|hooks| {
        hooks.values().filter_map(Value::as_array).flatten().any(|entry| {
            entry.get("hooks").and_then(Value::as_array).is_some_and(|hooks| hooks.iter().any(is_our_hook))
        })
    })
}

/// 我們的 hook 項目裡，第一個 token 指向的檔案已經不存在的（每個事件都會報錯）全部移除。
/// `exists` 由呼叫端提供（測試可以換掉）。只移除這種，使用者的 hook 與還找得到的我們的項目都不動。
pub struct RemoveDangling<'a> {
    pub settings: &'a mut Value,
    pub exists: &'a dyn Fn(&Path) -> bool,
}

pub fn remove_dangling_entries(request: RemoveDangling<'_>) -> bool {
    let exists = request.exists;
    let dangling = |hook: &Value| {
        is_our_hook(hook)
            && hook
                .get("command")
                .and_then(Value::as_str)
                .and_then(first_command_token)
                .is_some_and(|file| !exists(Path::new(&file)))
    };
    let Some(root) = request.settings.as_object_mut() else { return false };
    let Some(hooks) = root.get_mut("hooks").and_then(Value::as_object_mut) else { return false };
    let events: Vec<String> = hooks.keys().cloned().collect();
    let changed = events.iter().fold(false, |changed, event| {
        let Some(entries) = hooks.get(event).and_then(Value::as_array) else { return changed };
        let filtered: Vec<Value> = entries
            .iter()
            .filter_map(|entry| {
                let Some(list) = entry.get("hooks").and_then(Value::as_array) else { return Some(entry.clone()) };
                let kept: Vec<Value> = list.iter().filter(|hook| !dangling(hook)).cloned().collect();
                match (kept.len() == list.len(), kept.is_empty()) {
                    (true, _) => Some(entry.clone()),
                    (false, true) => None,
                    (false, false) => {
                        let mut slimmed = entry.clone();
                        slimmed["hooks"] = Value::Array(kept);
                        Some(slimmed)
                    }
                }
            })
            .collect();
        if &filtered == entries {
            return changed;
        }
        if filtered.is_empty() {
            hooks.shift_remove(event);
        } else {
            hooks.insert(event.clone(), Value::Array(filtered));
        }
        true
    });
    if changed && hooks.is_empty() {
        root.shift_remove("hooks");
    }
    changed
}

/// 能不能把使用者自己的狀態列包起來。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WrapPolicy {
    Wrap,
    /// Windows：照 Node 版拒絕（見 [`STATUSLINE_WINDOWS_CUSTOM_MESSAGE`]）。
    RefuseCustom,
}

impl WrapPolicy {
    pub fn for_this_platform() -> Self {
        if cfg!(windows) {
            Self::RefuseCustom
        } else {
            Self::Wrap
        }
    }
}

fn is_command_setting(value: &Value) -> bool {
    value.get("type").and_then(Value::as_str) == Some("command")
        && value.get("command").and_then(Value::as_str).is_some_and(|c| !c.trim().is_empty())
        && value.is_object()
}

pub struct InstallStatusLine<'a> {
    pub settings: &'a mut Value,
    pub binary: &'a Path,
    pub policy: WrapPolicy,
}

/// 把狀態列換成我們的指令（包住使用者原本的）。冪等：已經是我們的就只在路徑或形式變了時改寫，絕不包兩層。
/// 只改 `command`：padding、refreshInterval 等使用者設的欄位保留。
pub fn install_status_line(request: InstallStatusLine<'_>) -> Result<bool, InstallError> {
    let root = request.settings.as_object_mut().ok_or(InstallError::StatusLineUntouchable(STATUSLINE_NOT_COMMAND_MESSAGE))?;
    let Some(current) = root.get_mut("statusLine") else {
        root.insert("statusLine".into(), make_bare_status_line(request.binary));
        return Ok(true);
    };
    if !is_command_setting(current) {
        return Err(InstallError::StatusLineUntouchable(STATUSLINE_NOT_COMMAND_MESSAGE));
    }
    let existing = current["command"].as_str().unwrap_or_default().to_owned();
    let wrapped = if is_our_status_line_command(&existing) {
        wrapped_status_line_command(&existing).ok_or(InstallError::StatusLineUntouchable(STATUSLINE_EDITED_MESSAGE))?
    } else {
        Some(existing.clone())
    };
    if wrapped.is_some() && request.policy == WrapPolicy::RefuseCustom {
        return Err(InstallError::StatusLineUntouchable(STATUSLINE_WINDOWS_CUSTOM_MESSAGE));
    }
    let command = make_status_line_command(request.binary, wrapped.as_deref());
    if command == existing {
        return Ok(false);
    }
    current["command"] = Value::String(command);
    Ok(true)
}

/// 還原使用者的狀態列：包住的指令放回去，沒包東西就刪掉 `statusLine`；不是我們的不動；我們的被手動改過就拒絕。
pub fn uninstall_status_line(settings: &mut Value) -> Result<bool, InstallError> {
    let Some(root) = settings.as_object_mut() else { return Ok(false) };
    let Some(current) = root.get_mut("statusLine").filter(|value| is_our_status_line(value)) else { return Ok(false) };
    let command = current["command"].as_str().unwrap_or_default();
    match wrapped_status_line_command(command) {
        None => Err(InstallError::StatusLineUntouchable(STATUSLINE_EDITED_MESSAGE)),
        Some(None) => {
            root.shift_remove("statusLine");
            Ok(true)
        }
        Some(Some(inner)) => {
            current["command"] = Value::String(inner);
            Ok(true)
        }
    }
}

pub struct MigrateStatusLine<'a> {
    pub settings: &'a mut Value,
    pub binary: &'a Path,
}

/// 狀態列是我們的 Node 指令 → 換成 Rust 指令，被包住的使用者指令原封不動（先解出來再用新格式包回去）。
/// 解不出來（被手動改過）就不動。不套用 Windows 的拒絕規則：使用者的指令已經被包著了，這裡只是換外殼。
pub fn migrate_status_line(request: MigrateStatusLine<'_>) -> bool {
    let Some(current) = request.settings.get_mut("statusLine").filter(|v| v.is_object()) else { return false };
    let Some(command) = current.get("command").and_then(Value::as_str).filter(|c| is_node_status_line_command(c)) else {
        return false;
    };
    let Some(wrapped) = wrapped_status_line_command(command) else { return false };
    current["command"] = Value::String(make_status_line_command(request.binary, wrapped.as_deref()));
    true
}

/// 狀態列是我們的（任何形式）、但它執行的檔案不見了：還原使用者原本的狀態列（不然整條狀態列會變空白）。
pub struct RestoreDanglingStatusLine<'a> {
    pub settings: &'a mut Value,
    pub exists: &'a dyn Fn(&Path) -> bool,
}

pub fn restore_dangling_status_line(request: RestoreDanglingStatusLine<'_>) -> bool {
    let dangling = request
        .settings
        .get("statusLine")
        .filter(|value| is_our_status_line(value))
        .and_then(|value| value.get("command").and_then(Value::as_str))
        .and_then(first_command_token)
        .is_some_and(|file| !(request.exists)(Path::new(&file)));
    // 被手動改過（解不出原指令）時 uninstall 會拒絕：那就保持原樣，讓使用者自己處理。
    dangling && uninstall_status_line(request.settings).unwrap_or(false)
}

// ── hook 程式的放置 ─────────────────────────────────────────────

fn sibling(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

/// 兩個檔案內容是否相同（先比大小，不同就不讀內容）。
fn same_contents(left: &Path, right: &Path) -> io::Result<bool> {
    let (Ok(a), Ok(b)) = (fs::metadata(left), fs::metadata(right)) else { return Ok(false) };
    if a.len() != b.len() {
        return Ok(false);
    }
    Ok(fs::read(left)? == fs::read(right)?)
}

/// 刪掉上次換版留下的 `.old`／`.new`（Windows 上舊檔可能還在執行中，刪不掉就下次再刪）。
fn clean_leftovers(target: &Path) {
    let Some(dir) = target.parent() else { return };
    let Some(name) = target.file_name().map(|n| n.to_string_lossy().into_owned()) else { return };
    let Ok(entries) = fs::read_dir(dir) else { return };
    entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name().is_some_and(|file| {
                let file = file.to_string_lossy();
                file.starts_with(&format!("{name}{OLD_SUFFIX}")) || file == format!("{name}{NEW_SUFFIX}")
            })
        })
        .for_each(|path| {
            // 刪不掉是預期中的（執行中的舊版）；不是錯誤。
            let _ = fs::remove_file(path);
        });
}

#[cfg(unix)]
fn make_executable(path: &Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755))
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> io::Result<()> {
    Ok(())
}

/// 換上新檔。Windows：執行中的 exe 不能覆寫也不能刪，但可以改名——舊檔先改名成 `.old`（名字被佔了就加序號），
/// 新檔再改名就位，失敗時把舊檔改回來。unix：rename 直接覆蓋（執行中的程序拿的是舊的 inode，不受影響）。
fn swap_in(staged: &Path, target: &Path) -> io::Result<()> {
    if cfg!(windows) && target.exists() {
        let old = (0..100u32)
            .map(|n| if n == 0 { sibling(target, OLD_SUFFIX) } else { sibling(target, &format!("{OLD_SUFFIX}{n}")) })
            .find(|candidate| !candidate.exists() || fs::remove_file(candidate).is_ok())
            .ok_or_else(|| io::Error::other("舊版 hook 程式的暫存名稱全被佔用"))?;
        fs::rename(target, &old)?;
        if let Err(error) = fs::rename(staged, target) {
            // 把舊檔放回去：設定檔指向的路徑不能空著。
            let _ = fs::rename(&old, target);
            return Err(error);
        }
        // 盡力刪舊檔；執行中刪不掉就留給下次啟動的 clean_leftovers。
        let _ = fs::remove_file(&old);
        return Ok(());
    }
    fs::rename(staged, target)
}

/// 執行 `<exe> --version`，確認它真的能跑（防毒隔離、權限、架構不對都在這裡被擋下）。
pub fn verify_hook_binary(binary: &Path) -> Result<(), InstallError> {
    let mut child = Command::new(binary)
        .arg(VERSION_FLAG)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| InstallError::Binary(format!("{} 無法執行：{error}", binary.display())))?;
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > VERIFY_TIMEOUT {
            // 卡住的程序不能留著。
            let _ = child.kill();
            let _ = child.wait();
            return Err(InstallError::Binary(format!("{} 執行逾時", binary.display())));
        }
        std::thread::sleep(VERIFY_POLL);
    };
    let mut stdout = String::new();
    if let Some(mut pipe) = child.stdout.take() {
        pipe.read_to_string(&mut stdout)?;
    }
    if !status.success() || !stdout.starts_with("pixel-agents-hook") {
        return Err(InstallError::Binary(format!("{} 不是可用的 hook 程式（結束碼 {status}）", binary.display())));
    }
    Ok(())
}

/// 同步版的放置（`spawn_blocking` 裡用）。
pub fn place_hook_binary_blocking(install: HookInstall<'_>) -> Result<PathBuf, InstallError> {
    let target = install.paths.hooks_dir().join(HOOK_BINARY_NAME);
    if !install.binary_source.is_file() {
        return Err(InstallError::Binary(format!("找不到 {}", install.binary_source.display())));
    }
    let hooks_dir = install.paths.hooks_dir();
    if !hooks_dir.exists() {
        let mut builder = fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder.create(&hooks_dir).map_err(|e| InstallError::Binary(format!("建不了 {}：{e}", hooks_dir.display())))?;
    }
    let replaced = copy_executable(CopyExecutable { source: install.binary_source, target: &target })
        .map_err(|error| InstallError::Binary(format!("複製到 {} 失敗：{error}", target.display())))?;
    if replaced {
        eprintln!("[Pixel Agents] Hook program installed at {}", target.display());
    }
    verify_hook_binary(&target)?;
    Ok(target)
}

pub struct CopyExecutable<'a> {
    pub source: &'a Path,
    pub target: &'a Path,
}

/// 把執行檔放到 `target`（資料夾要已經存在）：內容相同就不動；不同就先寫成 `.new` 再換上，
/// Windows 上執行中的舊檔用改名避開「不能覆寫」（見 [`swap_in`]）。回傳有沒有換檔。
/// 工坊也用它把 hook 程式放進自己的 plugin 資料夾（plugin 的 hook 不經同意流程，位置也不同）。
pub fn copy_executable(CopyExecutable { source, target }: CopyExecutable<'_>) -> io::Result<bool> {
    clean_leftovers(target);
    if same_contents(source, target)? {
        return Ok(false);
    }
    let staged = sibling(target, NEW_SUFFIX);
    let copied = fs::copy(source, &staged).and_then(|_| make_executable(&staged)).and_then(|()| swap_in(&staged, target));
    if let Err(error) = copied {
        let _ = fs::remove_file(&staged);
        return Err(error);
    }
    Ok(true)
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T, InstallError> + Send + 'static) -> Result<T, InstallError> {
    tokio::task::spawn_blocking(work).await.map_err(|error| InstallError::Io(io::Error::other(error.to_string())))?
}

/// 把 hook 程式放到 `~/.pixel-agents/hooks/`（內容相同就不動；Windows 上用改名避開「執行中不能覆寫」），
/// 並確認能執行。回傳安裝後的路徑。
pub async fn place_hook_binary(install: HookInstall<'_>) -> Result<PathBuf, InstallError> {
    let paths = install.paths.clone();
    let source = install.binary_source.to_path_buf();
    blocking(move || place_hook_binary_blocking(HookInstall { paths: &paths, binary_source: &source })).await
}

// ── 安裝／移除（同步核心）─────────────────────────────────────

/// 程式就位後才改設定檔（順序是遷移規則第 2 點）。
pub fn install_hooks_blocking(install: HookInstall<'_>) -> Result<bool, InstallError> {
    let run = || {
        let binary = place_hook_binary_blocking(install)?;
        mutate_claude_settings(install.paths, &mut |settings| install_entries(InstallEntries { settings, binary: &binary }))
    };
    let wrote = run().map_err(|e| e.with_outcome(HOOKS_NOT_INSTALLED))?;
    if wrote {
        eprintln!("[Pixel Agents] Hooks installed in ~/.claude/settings.json");
    }
    Ok(wrote)
}

pub fn uninstall_hooks_blocking(paths: &AppPaths) -> Result<bool, InstallError> {
    let wrote = mutate_claude_settings(paths, &mut |settings| Ok(uninstall_entries(settings)))
        .map_err(|e| e.with_outcome(HOOK_ENTRIES_LEFT))?;
    if wrote {
        eprintln!("[Pixel Agents] Hooks removed from ~/.claude/settings.json");
    }
    Ok(wrote)
}

pub fn are_hooks_installed_blocking(paths: &AppPaths) -> bool {
    read_claude_settings(paths).is_ok_and(|settings| has_our_hooks(&settings))
}

pub fn install_usage_bridge_blocking(install: HookInstall<'_>) -> Result<bool, InstallError> {
    let run = || {
        // 程式先就位：指向不存在檔案的狀態列會讓使用者的狀態列整條變空白。
        let binary = place_hook_binary_blocking(install)?;
        mutate_claude_settings(install.paths, &mut |settings| {
            install_status_line(InstallStatusLine { settings, binary: &binary, policy: WrapPolicy::for_this_platform() })
        })
    };
    let wrote = run().map_err(|e| e.with_outcome(USAGE_BARS_NOT_CONNECTED))?;
    if wrote {
        eprintln!("[Pixel Agents] Status line bridge installed in ~/.claude/settings.json");
    }
    Ok(wrote)
}

pub fn uninstall_usage_bridge_blocking(paths: &AppPaths) -> Result<bool, InstallError> {
    let wrote = mutate_claude_settings(paths, &mut uninstall_status_line).map_err(|e| e.with_outcome(STATUS_LINE_LEFT))?;
    if wrote {
        eprintln!("[Pixel Agents] Status line restored in ~/.claude/settings.json");
    }
    Ok(wrote)
}

pub fn is_usage_bridge_installed_blocking(paths: &AppPaths) -> bool {
    read_claude_settings(paths).is_ok_and(|settings| settings.get("statusLine").is_some_and(is_our_status_line))
}

// ── async 介面（client／http 區塊呼叫）────────────────────────

/// 安裝 12 個事件的 hook（先放程式、再改設定；同時清掉不在清單裡的事件上我們的舊項目）。
pub async fn install_hooks(install: HookInstall<'_>) -> Result<(), InstallError> {
    let paths = install.paths.clone();
    let source = install.binary_source.to_path_buf();
    blocking(move || install_hooks_blocking(HookInstall { paths: &paths, binary_source: &source })).await.map(|_| ())
}

/// 移除所有形式（Node 與 Rust）的我們的項目；讀不懂設定檔就拒絕。
pub async fn uninstall_hooks(paths: &AppPaths) -> Result<(), InstallError> {
    let paths = paths.clone();
    blocking(move || uninstall_hooks_blocking(&paths)).await.map(|_| ())
}

/// 設定檔裡有沒有任何我們的 hook（讀不懂當作沒有）。
pub async fn are_hooks_installed(paths: &AppPaths) -> bool {
    let paths = paths.clone();
    blocking(move || Ok(are_hooks_installed_blocking(&paths))).await.unwrap_or(false)
}

/// 用量條：把狀態列換成我們的指令（包住使用者原本的）。
pub async fn install_usage_bridge(install: HookInstall<'_>) -> Result<(), InstallError> {
    let paths = install.paths.clone();
    let source = install.binary_source.to_path_buf();
    blocking(move || install_usage_bridge_blocking(HookInstall { paths: &paths, binary_source: &source })).await.map(|_| ())
}

/// 還原使用者原本的狀態列（沒有就刪掉 statusLine）。
pub async fn uninstall_usage_bridge(paths: &AppPaths) -> Result<(), InstallError> {
    let paths = paths.clone();
    blocking(move || uninstall_usage_bridge_blocking(&paths)).await.map(|_| ())
}

pub async fn is_usage_bridge_installed(paths: &AppPaths) -> bool {
    let paths = paths.clone();
    blocking(move || Ok(is_usage_bridge_installed_blocking(&paths))).await.unwrap_or(false)
}

// ── 啟動同步與遷移 ─────────────────────────────────────────────

/// 啟動時做的事的結果，給 http 區塊寫 log。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartupHooks {
    Installed,
    /// 還沒同意：等有 token 的前端連上時詢問。
    AwaitingConsent,
    /// 使用者關掉了 hook。
    Disabled,
    Failed(String),
}

#[derive(Debug, Clone, Copy)]
pub struct StartupSync<'a> {
    pub paths: &'a AppPaths,
    /// None＝這個環境沒有 hook 程式（只做「移除指向不存在檔案的項目」）。
    pub binary_source: Option<&'a Path>,
}

/// 啟動時從 config.json 讀到的事實（persistence 區塊）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StartupFacts {
    pub hooks_enabled: bool,
    pub consent: HooksConsent,
}

/// 啟動時對 hook 要做什麼（純計算）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HookPlan {
    /// 重新安裝（同時把 Node 指令換成 Rust 指令）。`grant` 表示要先記下同意（舊版沒問過就裝了）。
    Reinstall { grant: bool },
    AwaitConsent,
    Disabled,
}

pub fn hook_plan(facts: StartupFacts, installed: bool) -> HookPlan {
    if !facts.hooks_enabled {
        return HookPlan::Disabled;
    }
    match (facts.consent, installed) {
        (HooksConsent::Granted, _) => HookPlan::Reinstall { grant: false },
        // 我們的 hook 已經在設定檔裡、已經在執行：是還沒有同意流程的舊版裝的。照 Node 版直接視為同意、不再詢問
        // （接下來的重新安裝只會縮小範圍）。
        (_, true) => HookPlan::Reinstall { grant: true },
        _ => HookPlan::AwaitConsent,
    }
}

/// 不改 hook 時對設定檔做的最小清理：指向不存在檔案的我們的項目移除、狀態列的 Node 指令換成 Rust 指令
/// （有程式才換）、指向不存在檔案的我們的狀態列還原。全部在同一次讀改寫裡。
struct Housekeeping<'a> {
    paths: &'a AppPaths,
    /// 已經放好的 hook 程式（None＝沒有程式可用，不遷移狀態列）。
    binary: Option<&'a Path>,
}

fn housekeep(request: Housekeeping<'_>) -> Result<bool, InstallError> {
    let exists = |path: &Path| path.exists();
    mutate_claude_settings(request.paths, &mut |settings| {
        let migrated = request.binary.is_some_and(|binary| migrate_status_line(MigrateStatusLine { settings, binary }));
        let restored = restore_dangling_status_line(RestoreDanglingStatusLine { settings, exists: &exists });
        let removed = remove_dangling_entries(RemoveDangling { settings, exists: &exists });
        Ok(migrated || restored || removed)
    })
}

/// 設定檔裡的狀態列是我們的 Node 指令（需要程式就位才能遷移）。
fn status_line_needs_binary(paths: &AppPaths) -> bool {
    read_claude_settings(paths).is_ok_and(|settings| {
        settings.get("statusLine").and_then(|v| v.get("command")).and_then(Value::as_str).is_some_and(is_node_status_line_command)
    })
}

pub struct ApplyStartup<'a> {
    pub sync: StartupSync<'a>,
    pub facts: StartupFacts,
    /// 記下「已同意」（persistence 區塊的 `grant_hooks_consent`；測試換成假的）。
    pub grant_consent: &'a dyn Fn() -> io::Result<()>,
}

/// 依 [`hook_plan`] 執行，並做狀態列遷移與清理。同步（在 `spawn_blocking` 裡）。
pub fn apply_startup(request: ApplyStartup<'_>) -> StartupHooks {
    let paths = request.sync.paths;
    let installed = are_hooks_installed_blocking(paths);
    let plan = hook_plan(request.facts, installed);
    let wants_binary = matches!(plan, HookPlan::Reinstall { .. }) || status_line_needs_binary(paths);
    // 程式只在真的要用時才放（放置包含一次驗證執行）。放不上去時照樣做不需要程式的清理。
    let binary = match (wants_binary, request.sync.binary_source) {
        (true, Some(source)) => Some(place_hook_binary_blocking(HookInstall { paths, binary_source: source })),
        (true, None) => Some(Err(InstallError::Binary("這個環境沒有附帶 hook 程式".into()))),
        (false, _) => None,
    };
    let placed = binary.as_ref().and_then(|result| result.as_ref().ok()).cloned();
    if let Err(error) = housekeep(Housekeeping { paths, binary: placed.as_deref() }) {
        eprintln!("[Pixel Agents] 整理 ~/.claude/settings.json 失敗：{error}");
    }
    match plan {
        HookPlan::Disabled => {
            eprintln!("[Pixel Agents] Hooks disabled — enable \"Instant Detection (Hooks)\" in the UI settings to install them.");
            StartupHooks::Disabled
        }
        HookPlan::AwaitConsent => {
            eprintln!("[Pixel Agents] Hooks not installed: modifying ~/.claude/settings.json needs one-time approval.");
            StartupHooks::AwaitingConsent
        }
        HookPlan::Reinstall { grant } => {
            if grant {
                if let Err(error) = (request.grant_consent)() {
                    eprintln!("[Pixel Agents] 記不下 hook 同意：{error}");
                }
            }
            let Some(Ok(binary)) = binary else {
                let reason = binary.and_then(Result::err).map_or_else(|| "hook 程式無法就位".to_owned(), |e| e.to_string());
                let message = InstallError::Binary(reason).with_outcome(HOOKS_NOT_INSTALLED).to_string();
                eprintln!("[Pixel Agents] {message}");
                return StartupHooks::Failed(message);
            };
            let wrote = mutate_claude_settings(paths, &mut |settings| install_entries(InstallEntries { settings, binary: &binary }))
                .map_err(|e| e.with_outcome(HOOKS_NOT_INSTALLED));
            match wrote {
                Ok(_) => {
                    eprintln!("[Pixel Agents] Hooks installed");
                    StartupHooks::Installed
                }
                Err(error) => {
                    eprintln!("[Pixel Agents] {error}");
                    StartupHooks::Failed(error.to_string())
                }
            }
        }
    }
}

/// cli.ts 啟動流程裡 hook 的部分＋遷移（見 [`super`] 的第 5 點）：讀 config.json 的同意與偏好（persistence 區塊）、
/// 「已經裝了但沒有同意紀錄」視為同意並記錄、需要時重新安裝（換掉 Node 指令）、狀態列是我們的就更新成 Rust 指令、
/// 移除指向不存在檔案的項目。
pub async fn sync_on_startup(sync: StartupSync<'_>) -> StartupHooks {
    let paths = sync.paths.clone();
    let source = sync.binary_source.map(Path::to_path_buf);
    let result = tokio::task::spawn_blocking(move || {
        let key = ProviderKey { paths: &paths, provider_id: super::claude::CLAUDE_PROVIDER_ID };
        let facts = StartupFacts { hooks_enabled: config_file::hooks_enabled(key), consent: config_file::hooks_consent(key) };
        apply_startup(ApplyStartup {
            sync: StartupSync { paths: &paths, binary_source: source.as_deref() },
            facts,
            grant_consent: &|| config_file::grant_hooks_consent(key),
        })
    })
    .await;
    result.unwrap_or_else(|error| StartupHooks::Failed(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hooks::claude::settings_file::test_support::{backup_path, read_json, read_raw_settings, temp_home, write_raw};
    use serde_json::json;

    const NODE_HOOK: &str = "node \"/home/u/.pixel-agents/hooks/claude-hook.js\"";

    fn bin() -> PathBuf {
        PathBuf::from("/home/u/.pixel-agents/hooks/pixel-agents-hook")
    }

    fn our_command() -> String {
        crate::hooks::claude::entries::make_hook_command(&bin())
    }

    fn install(settings: &mut Value) -> Result<bool, InstallError> {
        install_entries(InstallEntries { settings, binary: &bin() })
    }

    fn entry(command: &str) -> Value {
        json!({ "matcher": "", "hooks": [{ "type": "command", "command": command, "timeout": 5 }] })
    }

    fn all_commands(settings: &Value) -> Vec<String> {
        settings["hooks"]
            .as_object()
            .into_iter()
            .flat_map(|hooks| hooks.values())
            .filter_map(Value::as_array)
            .flatten()
            .filter_map(|entry| entry.get("hooks").and_then(Value::as_array))
            .flatten()
            .filter_map(|hook| hook.get("command").and_then(Value::as_str).map(str::to_owned))
            .collect()
    }

    // ── 純計算（claudeHookInstaller.test.ts 的案例，在記憶體裡跑）──

    #[test]
    fn install_adds_every_event_and_is_idempotent() {
        let mut settings = json!({});
        assert!(install(&mut settings).expect("裝得上"));
        let events: Vec<&str> = settings["hooks"].as_object().expect("物件").keys().map(String::as_str).collect();
        assert_eq!(events, CLAUDE_HOOK_EVENTS.to_vec());
        assert!(!install(&mut settings).expect("第二次不改"));
        assert_eq!(all_commands(&settings), vec![our_command(); CLAUDE_HOOK_EVENTS.len()]);
        assert!(has_our_hooks(&settings));
    }

    #[test]
    fn install_replaces_old_node_entries_in_place_and_keeps_user_hooks() {
        let user = json!({ "matcher": "Bash", "hooks": [{ "type": "command", "command": "echo user-pre-tool-hook" }] });
        let mut settings = json!({
            "theme": "dark",
            "hooks": {
                "PreToolUse": [user.clone(), entry(NODE_HOOK)],
                "UserPromptSubmit": [entry(NODE_HOOK)],
                "TaskCreated": [{ "matcher": "", "hooks": [{ "type": "command", "command": "node /elsewhere/x.js" }, { "type": "command", "command": NODE_HOOK }] }],
            }
        });
        install(&mut settings).expect("裝得上");
        assert_eq!(settings["theme"], "dark");
        assert_eq!(settings["hooks"]["PreToolUse"], json!([user, entry(&our_command())]));
        // 不在清單裡的事件：我們的項目清掉；只有我們的就整個 key 拿掉，有別人的就留別人的
        assert!(settings["hooks"].get("UserPromptSubmit").is_none());
        assert_eq!(all_commands(&json!({ "hooks": { "x": settings["hooks"]["TaskCreated"].clone() } })), vec!["node /elsewhere/x.js"]);
        assert!(!all_commands(&settings).iter().any(|c| c == NODE_HOOK));
    }

    #[test]
    fn install_refuses_malformed_hooks_containers() {
        for hooks in [json!([]), json!("yes"), json!(7)] {
            let mut settings = json!({ "hooks": hooks });
            assert!(matches!(install(&mut settings), Err(InstallError::HooksNotObject)));
        }
        let mut settings = json!({ "hooks": { "Stop": { "matcher": "" } } });
        let error = install(&mut settings).expect_err("要拒絕");
        assert!(error.to_string().contains("hooks.Stop"), "{error}");
    }

    #[test]
    fn install_passes_junk_entries_through() {
        let malformed = json!({ "matcher": "" });
        let mut settings = json!({ "hooks": { "UserPromptSubmit": [null, "junk"], "Stop": [null, "junk", malformed.clone()], "FutureClaudeEvent": { "some": "object" } } });
        install(&mut settings).expect("裝得上");
        let stop = settings["hooks"]["Stop"].as_array().expect("陣列");
        assert_eq!(stop.len(), 4);
        assert_eq!(stop[..3], [Value::Null, json!("junk"), malformed]);
        assert_eq!(settings["hooks"]["UserPromptSubmit"], json!([null, "junk"]));
        assert_eq!(settings["hooks"]["FutureClaudeEvent"], json!({ "some": "object" }));
    }

    #[test]
    fn uninstall_removes_only_ours_and_cleans_up_what_we_emptied() {
        let their = "node /elsewhere/other-tool.js";
        let mut settings = json!({
            "hooks": {
                "MyOwnEvent": [],
                "Stop": [{ "matcher": "", "hooks": [{ "type": "command", "command": their }, { "type": "command", "command": NODE_HOOK }] }],
                "PreToolUse": [entry(&our_command())],
            }
        });
        assert!(uninstall_entries(&mut settings));
        assert_eq!(settings["hooks"]["MyOwnEvent"], json!([]));
        assert_eq!(settings["hooks"]["Stop"], json!([{ "matcher": "", "hooks": [{ "type": "command", "command": their }] }]));
        assert!(settings["hooks"].get("PreToolUse").is_none());
        let mut only_ours = json!({ "hooks": { "Stop": [entry("node \"/home/X/.Pixel-Agents/Hooks/Claude-Hook.js\"")] } });
        assert!(uninstall_entries(&mut only_ours));
        assert_eq!(only_ours, json!({}));
        let mut junk = json!({ "hooks": { "Stop": [null, "third-party-junk"] } });
        assert!(!uninstall_entries(&mut junk));
    }

    #[test]
    fn lookalikes_are_never_claimed() {
        let lookalike = entry("node /opt/other-tool/claude-hook.js");
        let mut settings = json!({ "hooks": { "Stop": [lookalike.clone()] } });
        assert!(!has_our_hooks(&settings));
        install(&mut settings).expect("裝得上");
        assert_eq!(settings["hooks"]["Stop"][0], lookalike);
        uninstall_entries(&mut settings);
        assert_eq!(settings["hooks"]["Stop"], json!([lookalike]));
    }

    #[test]
    fn partial_and_unlisted_installs_count_as_installed() {
        assert!(has_our_hooks(&json!({ "hooks": { "UserPromptSubmit": [entry(NODE_HOOK)] } })));
        assert!(has_our_hooks(&json!({ "hooks": { "Stop": [entry(&our_command())] } })));
        assert!(!has_our_hooks(&json!({ "hooks": [] })));
        assert!(!has_our_hooks(&json!({})));
    }

    #[test]
    fn dangling_entries_are_removed_but_live_and_user_ones_stay() {
        let missing = "node \"/gone/.pixel-agents/hooks/claude-hook.js\"";
        let present = our_command();
        let user_missing = "node /gone/user-tool.js";
        let mut settings = json!({
            "hooks": {
                "Stop": [entry(missing), entry(user_missing)],
                "SessionEnd": [entry(missing)],
                "PreToolUse": [entry(&present)],
            }
        });
        let exists = |path: &Path| !path.to_string_lossy().starts_with("/gone");
        assert!(remove_dangling_entries(RemoveDangling { settings: &mut settings, exists: &exists }));
        assert_eq!(settings["hooks"]["Stop"], json!([entry(user_missing)]));
        assert!(settings["hooks"].get("SessionEnd").is_none());
        assert_eq!(settings["hooks"]["PreToolUse"], json!([entry(&present)]));
        assert!(!remove_dangling_entries(RemoveDangling { settings: &mut settings, exists: &exists }));
    }

    #[test]
    fn status_line_wrap_restore_and_idempotence() {
        let user_command = "bash ~/.claude/statusline.sh | sed 's/a/\"b\"/' && echo $COLUMNS";
        let original = json!({ "statusLine": { "type": "command", "command": user_command, "padding": 0 }, "model": "opus" });
        let mut settings = original.clone();
        let wrap = |settings: &mut Value| install_status_line(InstallStatusLine { settings, binary: &bin(), policy: WrapPolicy::Wrap });
        assert!(wrap(&mut settings).expect("包得上"));
        assert_eq!(settings["statusLine"]["padding"], 0);
        let command = settings["statusLine"]["command"].as_str().expect("字串").to_owned();
        assert_eq!(wrapped_status_line_command(&command), Some(Some(user_command.to_owned())));
        assert!(!wrap(&mut settings).expect("第二次不改"));
        assert!(uninstall_status_line(&mut settings).expect("還原得了"));
        assert_eq!(settings, original);
    }

    #[test]
    fn status_line_bare_bridge_and_refusals() {
        let mut empty = json!({ "model": "opus" });
        let refuse = |settings: &mut Value| install_status_line(InstallStatusLine { settings, binary: &bin(), policy: WrapPolicy::RefuseCustom });
        assert!(refuse(&mut empty).expect("沒有狀態列時照樣裝"));
        assert!(crate::hooks::claude::statusline::is_bare_our_status_line(&empty["statusLine"]));
        assert!(uninstall_status_line(&mut empty).expect("移除"));
        assert_eq!(empty, json!({ "model": "opus" }));

        let mut custom = json!({ "statusLine": { "type": "command", "command": "echo hi" } });
        let error = refuse(&mut custom).expect_err("Windows 不包");
        assert_eq!(error.to_string(), STATUSLINE_WINDOWS_CUSTOM_MESSAGE);
        for value in [json!("echo hi"), Value::Null, json!({ "type": "static", "text": "hi" }), json!({ "type": "command", "command": "  " })] {
            let mut settings = json!({ "statusLine": value });
            let error = install_status_line(InstallStatusLine { settings: &mut settings, binary: &bin(), policy: WrapPolicy::Wrap }).expect_err("要拒絕");
            assert_eq!(error.to_string(), STATUSLINE_NOT_COMMAND_MESSAGE);
        }
        let mut edited = json!({ "statusLine": { "type": "command", "command": "node \"/h/.pixel-agents/hooks/claude-statusline.js\" --wrap not@base64!" } });
        assert_eq!(uninstall_status_line(&mut edited).expect_err("被改過").to_string(), STATUSLINE_EDITED_MESSAGE);
        let mut theirs = json!({ "statusLine": { "type": "command", "command": "echo theirs" } });
        assert!(!uninstall_status_line(&mut theirs).expect("不是我們的"));
    }

    #[test]
    fn node_status_line_is_migrated_keeping_the_wrapped_command() {
        let user_command = "echo \"hi\" && date";
        let node_wrapped = format!(
            "node \"/h/.pixel-agents/hooks/claude-statusline.js\" --wrap {}",
            base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, user_command)
        );
        let mut settings = json!({ "statusLine": { "type": "command", "command": node_wrapped, "refreshInterval": 5 } });
        assert!(migrate_status_line(MigrateStatusLine { settings: &mut settings, binary: &bin() }));
        let command = settings["statusLine"]["command"].as_str().expect("字串").to_owned();
        assert!(command.starts_with(&format!("\"{}\" statusline --wrap ", bin().display())), "{command}");
        assert_eq!(wrapped_status_line_command(&command), Some(Some(user_command.to_owned())));
        assert_eq!(settings["statusLine"]["refreshInterval"], 5);
        // 已經是 Rust 形式就不動
        assert!(!migrate_status_line(MigrateStatusLine { settings: &mut settings, binary: &bin() }));
        // 手動改過的 Node 指令不動
        let mut edited = json!({ "statusLine": { "type": "command", "command": "node \"/h/.pixel-agents/hooks/claude-statusline.js\" --x" } });
        assert!(!migrate_status_line(MigrateStatusLine { settings: &mut edited, binary: &bin() }));
    }

    #[test]
    fn dangling_status_line_is_restored_to_the_users_command() {
        let wrapped = make_status_line_command(Path::new("/gone/.pixel-agents/hooks/pixel-agents-hook"), Some("echo mine"));
        let mut settings = json!({ "statusLine": { "type": "command", "command": wrapped } });
        let exists = |path: &Path| !path.to_string_lossy().starts_with("/gone");
        assert!(restore_dangling_status_line(RestoreDanglingStatusLine { settings: &mut settings, exists: &exists }));
        assert_eq!(settings, json!({ "statusLine": { "type": "command", "command": "echo mine" } }));
    }

    #[test]
    fn startup_plan_follows_the_node_rules() {
        let facts = |hooks_enabled, consent| StartupFacts { hooks_enabled, consent };
        assert_eq!(hook_plan(facts(false, HooksConsent::Granted), true), HookPlan::Disabled);
        assert_eq!(hook_plan(facts(true, HooksConsent::Granted), false), HookPlan::Reinstall { grant: false });
        assert_eq!(hook_plan(facts(true, HooksConsent::Unanswered), true), HookPlan::Reinstall { grant: true });
        assert_eq!(hook_plan(facts(true, HooksConsent::Declined), true), HookPlan::Reinstall { grant: true });
        assert_eq!(hook_plan(facts(true, HooksConsent::Unanswered), false), HookPlan::AwaitConsent);
    }

    // ── 檔案（暫存家目錄；需要真的 hook 程式的放置與驗證在 tests/hook_program.rs）──

    #[test]
    fn malformed_files_are_never_rewritten() {
        let (_dir, paths) = temp_home();
        let malformed = r#"{ "permissions": { "allow": ["Bash(ls:*)"] }, }"#;
        write_raw(&paths, malformed);
        let error = uninstall_hooks_blocking(&paths).expect_err("要拒絕");
        assert_eq!(error.to_string(), "Couldn't parse ~/.claude/settings.json — hook entries left in place.");
        let error = uninstall_usage_bridge_blocking(&paths).expect_err("要拒絕");
        assert!(error.to_string().ends_with("— status line left in place."));
        assert!(!are_hooks_installed_blocking(&paths));
        assert!(!is_usage_bridge_installed_blocking(&paths));
        assert_eq!(read_raw_settings(&paths), malformed);
        assert!(!backup_path(&paths).exists());
    }

    #[test]
    fn a_missing_binary_source_changes_nothing() {
        let (_dir, paths) = temp_home();
        let original = r#"{"model":"opus"}"#;
        write_raw(&paths, original);
        let missing = paths.home().join("no-such-hook.exe");
        let error = install_hooks_blocking(HookInstall { paths: &paths, binary_source: &missing }).expect_err("沒有程式");
        assert!(error.to_string().ends_with("— hooks not installed."), "{error}");
        let error = install_usage_bridge_blocking(HookInstall { paths: &paths, binary_source: &missing }).expect_err("沒有程式");
        assert!(error.to_string().ends_with("— usage bars not connected."), "{error}");
        assert_eq!(read_raw_settings(&paths), original);
    }

    #[test]
    fn disabled_hooks_only_drop_entries_that_point_at_missing_files() {
        let (_dir, paths) = temp_home();
        let gone = paths.home().join(".pixel-agents").join("hooks").join("claude-hook.js");
        let user = json!({ "matcher": "", "hooks": [{ "type": "command", "command": "echo mine" }] });
        let settings = json!({ "theme": "dark", "hooks": { "Stop": [user.clone(), entry(&format!("node \"{}\"", gone.display()))] } });
        write_raw(&paths, &settings.to_string());
        let outcome = apply_startup(ApplyStartup {
            sync: StartupSync { paths: &paths, binary_source: None },
            facts: StartupFacts { hooks_enabled: false, consent: HooksConsent::Granted },
            grant_consent: &|| panic!("關著時不能記同意"),
        });
        assert_eq!(outcome, StartupHooks::Disabled);
        assert_eq!(read_json(&paths), json!({ "theme": "dark", "hooks": { "Stop": [user] } }));
    }

    #[test]
    fn disabled_hooks_leave_a_file_without_dangling_entries_byte_for_byte() {
        let (_dir, paths) = temp_home();
        fs::create_dir_all(paths.hooks_dir()).expect("建得了資料夾");
        let script = paths.hooks_dir().join("claude-hook.js");
        fs::write(&script, "// vs code 擴充套件的腳本").expect("寫得進去");
        let raw = json!({ "hooks": { "Stop": [entry(&format!("node \"{}\"", script.display()))] } }).to_string();
        write_raw(&paths, &raw);
        let outcome = apply_startup(ApplyStartup {
            sync: StartupSync { paths: &paths, binary_source: None },
            facts: StartupFacts { hooks_enabled: false, consent: HooksConsent::Declined },
            grant_consent: &|| panic!("關著時不能記同意"),
        });
        assert_eq!(outcome, StartupHooks::Disabled);
        assert_eq!(read_raw_settings(&paths), raw);
    }

    #[test]
    fn reinstall_without_a_binary_fails_without_touching_live_entries() {
        let (_dir, paths) = temp_home();
        fs::create_dir_all(paths.hooks_dir()).expect("建得了資料夾");
        let script = paths.hooks_dir().join("claude-hook.js");
        fs::write(&script, "// node 版").expect("寫得進去");
        let raw = json!({ "hooks": { "Stop": [entry(&format!("node \"{}\"", script.display()))] } }).to_string();
        write_raw(&paths, &raw);
        let granted = std::cell::Cell::new(false);
        let outcome = apply_startup(ApplyStartup {
            sync: StartupSync { paths: &paths, binary_source: None },
            facts: StartupFacts { hooks_enabled: true, consent: HooksConsent::Unanswered },
            grant_consent: &|| {
                granted.set(true);
                Ok(())
            },
        });
        assert!(matches!(outcome, StartupHooks::Failed(ref m) if m.ends_with("— hooks not installed.")), "{outcome:?}");
        assert!(granted.get(), "舊版裝過的 hook 視為同意");
        assert_eq!(read_raw_settings(&paths), raw);
    }

    #[test]
    fn awaiting_consent_touches_nothing() {
        let (_dir, paths) = temp_home();
        let raw = r#"{"statusLine":{"type":"command","command":"echo mine"}}"#;
        write_raw(&paths, raw);
        let outcome = apply_startup(ApplyStartup {
            sync: StartupSync { paths: &paths, binary_source: None },
            facts: StartupFacts { hooks_enabled: true, consent: HooksConsent::Unanswered },
            grant_consent: &|| panic!("沒裝過不能自動同意"),
        });
        assert_eq!(outcome, StartupHooks::AwaitingConsent);
        assert_eq!(read_raw_settings(&paths), raw);
    }
}
