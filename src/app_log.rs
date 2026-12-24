//! 正式版的 log 檔與「複製診斷資訊」。
//!
//! 正式版沒有主控台（main.rs 的 windows_subsystem），`eprintln!` 印到哪都不存在，使用者那邊出事就查不到原因。
//! 這裡把整個程式的 stderr 接到一條管線，由一條執行緒加上時間寫進 `<app 資料夾>/workshop.log`（沒有輸出時阻塞著，不吃 CPU）。
//! 開發版照舊印在主控台；要在開發版試就設 `PIXEL_AGENTS_APP_LOG=1`。

use std::io::{BufRead, BufReader, PipeReader, PipeWriter, Write};
use std::path::{Path, PathBuf};

const LOG_FILE: &str = "workshop.log";
const OLD_LOG_FILE: &str = "workshop.old.log";
/// 超過就換檔，只留上一個：最多佔兩倍。
const MAX_LOG_BYTES: u64 = 1024 * 1024;
const REPORT_LOG_LINES: usize = 200;
const FORCE_ENV: &str = "PIXEL_AGENTS_APP_LOG";
const TOKEN_KEY: &str = "token=";

fn log_path() -> Option<PathBuf> {
    Some(crate::platform::app_dir()?.join(LOG_FILE))
}

/// 網址裡的 token 遮掉（純計算）：log 會被貼給別人看，拿到 token 就能控制這台的 agent。
fn without_tokens(line: &str) -> String {
    let mut parts = line.split(TOKEN_KEY);
    let first = parts.next().unwrap_or_default().to_owned();
    parts.fold(first, |text, part| {
        let rest = part.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        format!("{text}{TOKEN_KEY}***{rest}")
    })
}

fn timestamp() -> String {
    let now = time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
    let (date, hours) = (now.date(), now.offset().whole_hours());
    format!("{date} {:02}:{:02}:{:02}{hours:+03}", now.hour(), now.minute(), now.second())
}

/// 每次都重新開檔：可能同時開著好幾個工坊寫同一個檔，換檔時不會有人還寫在舊的上。
fn append(path: &Path, text: &str) -> std::io::Result<()> {
    if std::fs::metadata(path).is_ok_and(|file| file.len() > MAX_LOG_BYTES) {
        std::fs::rename(path, path.with_file_name(OLD_LOG_FILE))?;
    }
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(format!("{} [{}] {}\n", timestamp(), std::process::id(), without_tokens(text)).as_bytes())
}

/// 已經接過來、還沒開始寫檔的 stderr；這段時間的輸出留在管線裡。
pub struct CapturedStderr {
    reader: PipeReader,
    path: PathBuf,
}

#[cfg(windows)]
fn replace_stderr(writer: PipeWriter) -> std::io::Result<()> {
    use std::os::windows::io::IntoRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Console::{SetStdHandle, STD_ERROR_HANDLE};
    // SAFETY：handle 由 into_raw_handle 交出來，不會再被關掉；程式結束前都有效。
    unsafe { SetStdHandle(STD_ERROR_HANDLE, HANDLE(writer.into_raw_handle())) }.map_err(std::io::Error::other)
}

#[cfg(unix)]
fn replace_stderr(writer: PipeWriter) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    // SAFETY：兩個都是有效的 fd；dup2 之後 2 號自己持有一份，writer 可以關掉。
    let replaced = unsafe { libc::dup2(writer.as_raw_fd(), libc::STDERR_FILENO) };
    if replaced < 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

/// main 一開頭呼叫；不開執行緒（之後還要改環境變數，見 prepare_env_for_server）。開發版、寫不了時回 None，照舊印到 stderr。
pub fn capture_stderr() -> Option<CapturedStderr> {
    if cfg!(debug_assertions) && std::env::var_os(FORCE_ENV).is_none() {
        return None;
    }
    let path = log_path()?;
    std::fs::create_dir_all(path.parent()?).ok()?;
    let (reader, writer) = std::io::pipe().ok()?;
    replace_stderr(writer).ok()?;
    Some(CapturedStderr { reader, path })
}

/// 開始寫檔。
pub fn start(captured: CapturedStderr) {
    let CapturedStderr { reader, path } = captured;
    // 當掉時直接寫檔：經過管線的話，程式可能在執行緒讀到之前就結束了
    let panic_path = path.clone();
    std::panic::set_hook(Box::new(move |info| {
        let _ = append(&panic_path, &info.to_string());
    }));
    std::thread::spawn(move || {
        eprintln!("[工坊] 啟動 {}", env!("CARGO_PKG_VERSION"));
        let mut reader = BufReader::new(reader);
        let mut line = Vec::new();
        // 一定要一直讀：停下來管線會滿，之後每個 eprintln! 都會卡住
        while reader.read_until(b'\n', &mut line).is_ok_and(|count| count > 0) {
            // 寫不進去（磁碟滿了、被鎖住）沒有別的地方可以說，下一行再試
            let _ = append(&path, String::from_utf8_lossy(&line).trim_end());
            line.clear();
        }
    });
}

/// 最後幾行；剛換過檔、新的還很短時從舊檔補（純計算）。
fn last_lines(old: &str, current: &str) -> String {
    let lines: Vec<&str> = old.lines().chain(current.lines()).collect();
    lines[lines.len().saturating_sub(REPORT_LOG_LINES)..].join("\n")
}

/// 家目錄換成 `~`（純計算）：路徑裡有使用者名稱，而診斷資訊是要貼給別人的。
fn without_home(text: &str, home: &str) -> String {
    if home.is_empty() {
        return text.to_owned();
    }
    text.replace(home, "~").replace(&home.replace('\\', "/"), "~")
}

#[cfg(windows)]
fn system_name() -> String {
    let build = windows_registry::LOCAL_MACHINE
        .open(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
        .and_then(|key| key.get_string("CurrentBuildNumber"))
        .unwrap_or_else(|_| "版本不明".to_owned());
    format!("Windows {build} {}", std::env::consts::ARCH)
}

#[cfg(not(windows))]
fn system_name() -> String {
    format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)
}

fn build_report() -> String {
    let app_dir = crate::platform::app_dir();
    let claude = crate::find_claude::find_claude(app_dir.as_ref().map(|dir| dir.join("bin")).as_deref())
        .map_or_else(|| "找不到（PATH 與 ~/.local/bin 都沒有）".to_owned(), |path| path.display().to_string());
    let read = |file: &str| {
        let bytes = app_dir.as_ref().and_then(|dir| std::fs::read(dir.join(file)).ok()).unwrap_or_default();
        String::from_utf8_lossy(&bytes).into_owned()
    };
    let log = last_lines(&read(OLD_LOG_FILE), &read(LOG_FILE));
    let log = if log.is_empty() { "（沒有紀錄）" } else { &log };
    let report = format!("工坊 {}\n系統：{}\nclaude：{claude}\n\n{log}\n", env!("CARGO_PKG_VERSION"), system_name());
    let home = std::env::home_dir().map(|home| home.to_string_lossy().into_owned()).unwrap_or_default();
    without_home(&report, &home)
}

/// 設定面板的「複製診斷資訊」：版本、系統、claude 在哪裡、最近的 log。
#[tauri::command]
pub async fn diagnostics_report() -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(build_report).await.map_err(|error| format!("整理不了診斷資訊：{error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_hidden() {
        assert_eq!(without_tokens("開 http://x/?token=ab-12_c&y=1 與 token=zz"), "開 http://x/?token=***&y=1 與 token=***");
        assert_eq!(without_tokens("沒有"), "沒有");
    }

    #[test]
    fn home_is_shortened_in_both_slash_styles() {
        assert_eq!(without_home(r"C:\Users\me\a C:/Users/me/b", r"C:\Users\me"), r"~\a ~/b");
        assert_eq!(without_home("a", ""), "a");
    }

    #[test]
    fn report_takes_the_last_lines_across_both_files() {
        let old: Vec<String> = (0..REPORT_LOG_LINES).map(|line| format!("old{line}")).collect();
        let tail = last_lines(&old.join("\n"), "new1\nnew2\n");
        assert_eq!(tail.lines().count(), REPORT_LOG_LINES);
        assert!(tail.starts_with("old2\n") && tail.ends_with("new2"));
    }

    #[test]
    fn a_full_log_is_rotated_and_only_one_old_file_is_kept() {
        let dir = std::env::temp_dir().join(format!("pa-app-log-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(LOG_FILE);
        std::fs::write(dir.join(OLD_LOG_FILE), "更舊的").unwrap();
        std::fs::write(&path, vec![b'x'; MAX_LOG_BYTES as usize + 1]).unwrap();
        append(&path, "換檔後第一行").unwrap();
        let current = std::fs::read_to_string(&path).unwrap();
        assert!(current.ends_with("換檔後第一行\n") && current.lines().count() == 1, "{current}");
        assert_eq!(std::fs::metadata(dir.join(OLD_LOG_FILE)).unwrap().len(), MAX_LOG_BYTES + 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
