//! 終端機程序的平台細節：Windows 找執行檔（PATH＋PATHEXT）、整棵程序樹的結束（Windows 用 Job Object，
//! unix 用程序群組）、這台機器能不能開 PTY。
//!
//! 為什麼要自己找執行檔：portable-pty 在 Windows 會先試「沒有副檔名的同名檔」（npm 在 `claude.cmd` 旁邊放了一支
//! 沒副檔名的 sh 腳本 `claude`，CreateProcess 開不了它），而且不會把 `.cmd` 交給 cmd.exe。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[cfg(windows)]
use super::env::env_value;

/// 實際要交給 PTY 的程式與參數。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnCommand {
    pub program: String,
    pub args: Vec<String>,
}

/// 沒設 PATHEXT 時 Windows 的預設值。
#[cfg(windows)]
const DEFAULT_PATHEXT: &str = ".COM;.EXE;.BAT;.CMD";
/// 要經過 cmd.exe 才能執行的副檔名。
#[cfg(windows)]
const BATCH_EXTENSIONS: [&str; 2] = [".cmd", ".bat"];

#[cfg(windows)]
pub struct ResolveCommand<'a> {
    pub command: &'a str,
    pub args: &'a [String],
    /// 子程序的環境（PATH、PATHEXT、ComSpec 從這裡讀）。
    pub env: &'a BTreeMap<String, String>,
    /// 檔案存不存在（測試傳假的）。
    pub is_file: &'a dyn Fn(&Path) -> bool,
}

/// Windows 的命令解析（純計算，檔案是否存在由呼叫端判斷）：沒有路徑的名字照 PATH 逐一找、每個資料夾依 PATHEXT
/// 的順序試副檔名；本來就有可執行副檔名的直接找；`.cmd`／`.bat` 交給 `%ComSpec% /d /c`。找不到回 None。
#[cfg(windows)]
pub fn resolve_windows_command(request: ResolveCommand<'_>) -> Option<SpawnCommand> {
    let pathext = env_value(request.env, "PATHEXT").filter(|value| !value.is_empty()).unwrap_or(DEFAULT_PATHEXT);
    let extensions: Vec<String> =
        pathext.split(';').filter(|ext| !ext.is_empty()).map(str::to_ascii_lowercase).collect();
    let command_path = Path::new(request.command);
    let has_known_extension = command_path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| extensions.contains(&format!(".{}", ext.to_ascii_lowercase())));
    let candidates_in = |dir: &Path| -> Vec<PathBuf> {
        if has_known_extension {
            return vec![dir.join(request.command)];
        }
        extensions.iter().map(|ext| dir.join(format!("{}{ext}", request.command))).collect()
    };
    let has_dir = command_path.is_absolute() || request.command.contains(['\\', '/']);
    let found = if has_dir {
        let with_ext = if has_known_extension {
            vec![command_path.to_path_buf()]
        } else {
            extensions.iter().map(|ext| PathBuf::from(format!("{}{ext}", request.command))).collect()
        };
        with_ext.into_iter().find(|candidate| (request.is_file)(candidate))
    } else {
        env_value(request.env, "PATH")
            .unwrap_or("")
            .split(';')
            .map(|dir| dir.trim().trim_matches('"'))
            .filter(|dir| !dir.is_empty())
            .flat_map(|dir| candidates_in(Path::new(dir)))
            .find(|candidate| (request.is_file)(candidate))
    }?;
    let resolved = found.to_string_lossy().into_owned();
    let is_batch = found
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| BATCH_EXTENSIONS.contains(&format!(".{}", ext.to_ascii_lowercase()).as_str()));
    if !is_batch {
        return Some(SpawnCommand { program: resolved, args: request.args.to_vec() });
    }
    // /d：不跑使用者的 AutoRun。參數不能含空白或引號（cmd 的引號規則會吃掉頭尾引號）；Claude 的參數只有
    // session id 與旗標，所以沒問題。
    let comspec = env_value(request.env, "ComSpec").filter(|value| !value.is_empty()).unwrap_or("cmd.exe");
    let args = ["/d".to_owned(), "/c".to_owned(), resolved].into_iter().chain(request.args.iter().cloned()).collect();
    Some(SpawnCommand { program: comspec.to_owned(), args })
}

/// 依平台決定要交給 PTY 的命令。Windows 找不到執行檔時回錯誤字串。
pub fn spawn_command(request: SpawnRequest<'_>) -> Result<SpawnCommand, String> {
    #[cfg(windows)]
    {
        resolve_windows_command(ResolveCommand {
            command: request.command,
            args: request.args,
            env: request.env,
            is_file: &|path: &Path| path.is_file(),
        })
        .ok_or_else(|| format!("在 PATH 找不到 {}", request.command))
    }
    #[cfg(not(windows))]
    {
        // unix 的 portable-pty 會照子程序環境的 PATH 找（也會檢查可執行權限），不用自己做。
        let _ = request.env;
        Ok(SpawnCommand { program: request.command.to_owned(), args: request.args.to_vec() })
    }
}

pub struct SpawnRequest<'a> {
    pub command: &'a str,
    pub args: &'a [String],
    pub env: &'a BTreeMap<String, String>,
}

/// 終端機固定用 Windows 內建的 ConPTY。程式一啟動、開任何終端機之前呼叫一次。
///
/// portable-pty 會先用檔名找 `conpty.dll`，找得到就用它：電腦裝了 Warp（它的資料夾在 PATH 上）用到的就是 Warp 附的版本，
/// 終端機的行為變成看使用者裝了什麼。這裡把整個程式用檔名載入 DLL 的範圍縮成系統資料夾，順便避免 PATH 或程式旁邊
/// （免安裝版常放在下載資料夾）被放進來的 DLL 被載入。只影響自己，不影響開出去的程式。
pub fn use_system_conpty() {
    #[cfg(windows)]
    if let Err(error) = windows::search_system_dlls_only() {
        eprintln!("[Pixel Agents] 限制不了 DLL 的載入位置，終端機可能用到別的軟體附的 ConPTY：{error}");
    }
}

/// 這台機器開不了 PTY 的原因；能開時回 None。
pub fn pty_unavailable_reason() -> Option<String> {
    #[cfg(windows)]
    {
        windows::conpty_missing_reason()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// 一個終端機的整棵程序樹。drop 時（Windows）關掉 Job，裡面還活著的程序全部結束。
pub struct ProcessTree {
    #[cfg(windows)]
    job: Option<windows::Job>,
    #[cfg(unix)]
    pid: Option<u32>,
}

impl ProcessTree {
    /// 程序一開好就呼叫（在它開出孫程序之前）。`handle` 是 Windows 的程序 handle。
    #[cfg(windows)]
    pub fn adopt(handle: Option<std::os::windows::io::RawHandle>) -> Self {
        let job = handle.and_then(|handle| match windows::Job::for_process(handle) {
            Ok(job) => Some(job),
            Err(error) => {
                // 少了 Job 只是結束時可能留下孫程序，終端機照樣能用
                eprintln!("[Pixel Agents] Terminal: 無法建立 Job Object，關閉時可能留下子程序：{error}");
                None
            }
        });
        Self { job }
    }

    #[cfg(unix)]
    pub fn adopt(pid: Option<u32>) -> Self {
        Self { pid }
    }

    /// 請整棵樹結束（unix：對程序群組送 SIGHUP）。Windows 的「請結束」是關掉 ConPTY，由呼叫端做。
    pub fn hang_up(&self) {
        #[cfg(unix)]
        self.signal_group(libc::SIGHUP);
    }

    /// 寬限時間過了還沒結束：強制結束整棵樹。
    pub fn force_kill(&self) {
        #[cfg(windows)]
        if let Some(job) = &self.job {
            job.terminate();
        }
        #[cfg(unix)]
        self.signal_group(libc::SIGKILL);
    }

    #[cfg(unix)]
    fn signal_group(&self, signal: libc::c_int) {
        let Some(pid) = self.pid.and_then(|pid| libc::pid_t::try_from(pid).ok()) else { return };
        // portable-pty 讓子程序當新 session 的 leader，所以 pid 就是程序群組 id；-pid 送給整個群組。
        // 失敗（已經結束，ESRCH）是正常的。
        // SAFETY：kill 只讀兩個整數參數。
        unsafe {
            libc::kill(-pid, signal);
        }
    }
}

#[cfg(windows)]
mod windows {
    use std::os::windows::io::RawHandle;

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::LibraryLoader::{
        GetModuleHandleW, GetProcAddress, SetDefaultDllDirectories, LOAD_LIBRARY_SEARCH_SYSTEM32, LOAD_LIBRARY_SEARCH_USER_DIRS,
    };

    /// 強制結束時給的結束碼（跟 libuv 的 TerminateProcess 一樣）。
    const FORCED_EXIT_CODE: u32 = 1;

    pub struct Job(HANDLE);

    // SAFETY：Job handle 可以在任何執行緒使用，Windows 的 handle 不綁執行緒。
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    impl Job {
        pub fn for_process(process: RawHandle) -> std::io::Result<Self> {
            // SAFETY：參數都是 null（預設安全性、沒有名字）；回傳值檢查過才使用。
            let handle = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if handle.is_null() {
                return Err(std::io::Error::last_os_error());
            }
            let job = Self(handle);
            // SAFETY：全零是這個 C 結構的合法初值。
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let size = u32::try_from(std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
                .map_err(|_| std::io::Error::other("結構太大"))?;
            // SAFETY：info 在呼叫期間有效，大小正確。
            let set = unsafe {
                SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, (&raw const info).cast(), size)
            };
            if set == 0 {
                return Err(std::io::Error::last_os_error());
            }
            // SAFETY：process 是 portable-pty 持有、還沒關閉的程序 handle。
            if unsafe { AssignProcessToJobObject(job.0, process as HANDLE) } == 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(job)
        }

        pub fn terminate(&self) {
            // SAFETY：handle 在 self 存活期間有效。失敗代表裡面已經沒有程序，不用處理。
            unsafe {
                TerminateJobObject(self.0, FORCED_EXIT_CODE);
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY：只關一次。KILL_ON_JOB_CLOSE：還活著的程序（例如 claude 留下的 MCP server）一起結束。
            unsafe {
                CloseHandle(self.0);
            }
        }
    }

    /// 用檔名載入 DLL 時只找系統資料夾（與程式自己明確加的資料夾），不找 PATH、目前資料夾、執行檔旁邊。
    pub fn search_system_dlls_only() -> std::io::Result<()> {
        // SAFETY：只改這個程序的設定，參數是合法的旗標組合。
        let is_set = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32 | LOAD_LIBRARY_SEARCH_USER_DIRS) };
        if is_set == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    /// kernel32 沒有 CreatePseudoConsole（Windows 10 1809 以前）時 portable-pty 會 panic，先檢查。
    pub fn conpty_missing_reason() -> Option<String> {
        let name: Vec<u16> = "kernel32.dll".encode_utf16().chain([0]).collect();
        // SAFETY：name 是以 0 結尾的寬字串；kernel32 一定已經載入，回傳的 handle 不用關。
        let module = unsafe { GetModuleHandleW(name.as_ptr()) };
        if module.is_null() {
            return Some("終端機無法使用：找不到 kernel32.dll".to_owned());
        }
        // SAFETY：函式名稱是以 0 結尾的 ASCII。
        let found = unsafe { GetProcAddress(module, c"CreatePseudoConsole".as_ptr().cast()) };
        found.is_none().then(|| "終端機無法使用：這版 Windows 沒有 ConPTY（需要 Windows 10 1809 以後）".to_owned())
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
    }

    fn resolve(command: &str, env: &BTreeMap<String, String>, files: &[&str]) -> Option<SpawnCommand> {
        let files: Vec<PathBuf> = files.iter().map(PathBuf::from).collect();
        let args = vec!["--session-id".to_owned(), "abc".to_owned()];
        resolve_windows_command(ResolveCommand { command, args: &args, env, is_file: &|path| files.iter().any(|f| f == path) })
    }

    #[test]
    fn skips_the_extensionless_npm_script_and_runs_cmd_through_comspec() {
        let env = env(&[("PATH", "C:\\npm;C:\\other"), ("ComSpec", "C:\\Windows\\cmd.exe")]);
        let found = resolve("claude", &env, &["C:\\npm\\claude", "C:\\npm\\claude.cmd"]).expect("找得到");
        assert_eq!(found.program, "C:\\Windows\\cmd.exe");
        assert_eq!(found.args, ["/d", "/c", "C:\\npm\\claude.cmd", "--session-id", "abc"]);
    }

    #[test]
    fn exe_wins_by_pathext_order_and_runs_directly() {
        let env = env(&[("PATH", "C:\\bin"), ("PATHEXT", ".COM;.EXE;.BAT;.CMD")]);
        let found = resolve("claude", &env, &["C:\\bin\\claude.cmd", "C:\\bin\\claude.exe"]).expect("找得到");
        assert_eq!(found, SpawnCommand { program: "C:\\bin\\claude.exe".into(), args: vec!["--session-id".into(), "abc".into()] });
    }

    #[test]
    fn earlier_path_entries_win_and_missing_commands_are_none() {
        let env = env(&[("PATH", "\"C:\\first\";C:\\second")]);
        let found = resolve("claude", &env, &["C:\\second\\claude.exe", "C:\\first\\claude.exe"]).expect("找得到");
        assert_eq!(found.program, "C:\\first\\claude.exe");
        assert_eq!(resolve("nope", &env, &[]), None);
    }

    #[test]
    fn explicit_paths_and_extensions_are_kept() {
        let env = env(&[("PATH", "C:\\bin")]);
        let found = resolve("C:\\tools\\claude.exe", &env, &["C:\\tools\\claude.exe"]).expect("找得到");
        assert_eq!(found.program, "C:\\tools\\claude.exe");
        let found = resolve("claude.exe", &env, &["C:\\bin\\claude.exe"]).expect("找得到");
        assert_eq!(found.program, "C:\\bin\\claude.exe");
    }
}
