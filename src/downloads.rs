//! 內建瀏覽器的下載：網頁觸發的下載存到使用者的「下載」資料夾（檔名重複就加 (1)、(2)），
//! 完成時在畫面上跳提示（可在資料夾中顯示），並記下來讓 Claude 的瀏覽器工具在操作結果附上完整路徑。

use std::{
    path::{Path, PathBuf},
    sync::{Condvar, Mutex},
    time::Duration,
};

use tauri::{webview::DownloadEvent, AppHandle, Manager, Runtime, Webview};

// 操作期間開始的下載，最多等這麼久讓它完成，結果就能直接附上路徑；更久的請 Claude 之後用 browser_downloads 查
const WAIT_FOR_FINISH: Duration = Duration::from_secs(20);
// 點了下載連結，下載常在頁面「載入完成」之後才開始：操作結束後最多再等這麼久看有沒有下載（一開始就不等了）
const WAIT_FOR_START: Duration = Duration::from_millis(800);
// 下載紀錄只留最近這幾筆
const MAX_RECORDS: usize = 30;

#[derive(Clone, Copy, PartialEq)]
enum State {
    Downloading,
    Done,
    Failed,
}

#[derive(Clone)]
struct Record {
    seq: u64,
    url: String,
    path: PathBuf,
    state: State,
    // 已經在某次操作結果告訴過 Claude 了
    is_reported: bool,
}

struct Log {
    next_seq: u64,
    records: Vec<Record>,
}

static LOG: (Mutex<Log>, Condvar) = (Mutex::new(Log { next_seq: 1, records: Vec::new() }), Condvar::new());

/// 檔名重複就加 (1)、(2)…（exists 由外面給，方便測試）
pub(crate) fn unique_path(wanted: &Path, exists: impl Fn(&Path) -> bool) -> PathBuf {
    if !exists(wanted) {
        return wanted.to_path_buf();
    }
    let stem = wanted.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "download".to_string());
    let extension = wanted.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let parent = wanted.parent().unwrap_or(Path::new("."));
    (1..)
        .map(|n| parent.join(format!("{stem} ({n}){extension}")))
        .find(|candidate| !exists(candidate))
        .expect("無限序列一定找得到")
}

/// 可執行、點兩下就會跑的副檔名（不分大小寫）
const RISKY_EXTENSIONS: [&str; 22] = [
    "exe", "msi", "msix", "appx", "bat", "cmd", "com", "scr", "pif", "ps1", "psm1", "vbs", "vbe", "js", "jse", "wsf", "wsh", "hta", "lnk", "reg", "jar", "cpl",
];
/// 網站下載的可執行檔放這個子資料夾：免安裝版常放在「下載」資料夾，網站的檔案不能跟它（以及它會去找的輔助程式）放在一起
const RISKY_SUBFOLDER: &str = "工坊";

fn is_risky_download(name: &Path) -> bool {
    // Windows 建檔時會去掉檔名結尾的點與空白（`x.exe.` 實際落地成 `x.exe`），所以判斷前也要去掉
    let name = name.to_string_lossy();
    let name = Path::new(name.trim_end_matches(['.', ' ']));
    name.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| RISKY_EXTENSIONS.iter().any(|risky| extension.eq_ignore_ascii_case(risky)))
}

/// 存檔位置：「下載」資料夾＋網頁建議的檔名；可執行檔放到「下載\工坊」
fn destination_for<R: Runtime>(webview: &Webview<R>, suggested: &Path) -> Option<PathBuf> {
    let downloads = webview.app_handle().path().download_dir().ok()?;
    let name = suggested.file_name().map(PathBuf::from).unwrap_or_else(|| PathBuf::from("download"));
    let dir = if is_risky_download(&name) { downloads.join(RISKY_SUBFOLDER) } else { downloads };
    std::fs::create_dir_all(&dir).ok()?;
    Some(unique_path(&dir.join(name), Path::exists))
}

fn update(change: impl FnOnce(&mut Log)) {
    let (log, changed) = &LOG;
    if let Ok(mut log) = log.lock() {
        change(&mut log);
        changed.notify_all();
    }
}

/// 給 WebviewBuilder::on_download 用
pub fn handle<R: Runtime>(webview: Webview<R>, event: DownloadEvent<'_>) -> bool {
    match event {
        DownloadEvent::Requested { url, destination } => {
            if let Some(path) = destination_for(&webview, destination) {
                *destination = path;
            }
            let path = destination.clone();
            update(|log| {
                let seq = log.next_seq;
                log.next_seq += 1;
                log.records.push(Record { seq, url: url.to_string(), path, state: State::Downloading, is_reported: false });
                let overflow = log.records.len().saturating_sub(MAX_RECORDS);
                log.records.drain(..overflow);
            });
            true
        }
        DownloadEvent::Finished { url, path, success } => {
            let url = url.to_string();
            let state = if success { State::Done } else { State::Failed };
            let mut finished_path = None;
            update(|log| {
                // 完成時回報的網址可能跟開始時不同（轉址），先用存檔路徑對，再用網址，最後是最早還在下載的那一筆
                let index = log
                    .records
                    .iter()
                    .position(|r| r.state == State::Downloading && path.as_ref().is_some_and(|p| *p == r.path))
                    .or_else(|| log.records.iter().position(|r| r.state == State::Downloading && r.url == url))
                    .or_else(|| log.records.iter().position(|r| r.state == State::Downloading));
                if let Some(record) = index.map(|i| &mut log.records[i]) {
                    record.state = state;
                    if let Some(path) = path {
                        record.path = path;
                    }
                    finished_path = Some(record.path.clone());
                }
            });
            if let Some(path) = finished_path {
                notify_page(webview.app_handle(), &path, success);
            }
            true
        }
        _ => true,
    }
}

/// 主畫面與彈出視窗的工具列跳提示（browser.js、dist/browser-window.html 的 __paDownloadNotice）
fn notify_page<R: Runtime>(app: &AppHandle<R>, path: &Path, success: bool) {
    let payload = serde_json::json!({ "path": path.to_string_lossy(), "success": success });
    let script = format!("window.__paDownloadNotice?.({payload})");
    app.webviews()
        .into_iter()
        .filter(|(label, _)| label == crate::MAIN_WINDOW || label.starts_with(crate::browser::POP_BAR_PREFIX))
        .for_each(|(_, webview)| {
            let _ = webview.eval(&script);
        });
}

/// 操作開始前記下目前的序號；操作結束後用 report_since 看這段期間有沒有下載
pub fn mark() -> u64 {
    LOG.0.lock().map(|log| log.next_seq).unwrap_or(0)
}

fn describe(record: &Record) -> String {
    let path = record.path.to_string_lossy();
    match record.state {
        State::Done => format!("已下載：{path}"),
        State::Failed => format!("下載失敗：{path}"),
        State::Downloading => format!("下載中（還沒完成，之後用 browser_downloads 查）：{path}"),
    }
}

/// 操作結果要附的下載說明：等這次操作開始的下載完成（最多 WAIT_FOR_FINISH），再附上所有還沒告訴過 Claude 的已完成下載
pub fn report_since(mark: u64) -> String {
    let (log, changed) = &LOG;
    let Ok(guard) = log.lock() else {
        return String::new();
    };
    let Ok((guard, _)) = changed.wait_timeout_while(guard, WAIT_FOR_START, |log| log.next_seq == mark) else {
        return String::new();
    };
    let Ok((mut log, _)) = changed.wait_timeout_while(guard, WAIT_FOR_FINISH, |log| {
        log.records.iter().any(|r| r.seq >= mark && r.state == State::Downloading)
    }) else {
        return String::new();
    };
    let lines: Vec<String> = log
        .records
        .iter_mut()
        .filter(|r| !r.is_reported && (r.seq >= mark || r.state != State::Downloading))
        .map(|record| {
            record.is_reported = record.state != State::Downloading;
            describe(record)
        })
        .collect();
    if lines.is_empty() {
        return String::new();
    }
    format!("\n{}", lines.join("\n"))
}

/// browser_downloads：最近的下載
pub fn list_text() -> String {
    let Ok(mut log) = LOG.0.lock() else {
        return "讀不到下載紀錄".to_string();
    };
    if log.records.is_empty() {
        return "內建瀏覽器還沒有下載過檔案。".to_string();
    }
    let lines: Vec<String> = log
        .records
        .iter_mut()
        .rev()
        .map(|record| {
            record.is_reported = record.state != State::Downloading;
            format!("- {}（來源 {}）", describe(record), record.url)
        })
        .collect();
    format!("最近的下載（新的在前）：\n{}", lines.join("\n"))
}

/// 提示上的「在資料夾中顯示」：只收下載紀錄裡有的路徑（和錄好的影片），網頁不能拿它打開任意位置
#[tauri::command]
pub async fn download_reveal(path: String) -> Result<(), String> {
    let is_known = LOG.0.lock().map(|log| log.records.iter().any(|r| r.path.to_string_lossy() == path)).unwrap_or(false)
        || crate::recording::is_saved(&path);
    if !is_known {
        return Err("這不是內建瀏覽器下載的檔案".to_string());
    }
    crate::pages::reveal_in_folder(Path::new(&path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn executables_are_risky_and_documents_are_not() {
        ["pixel-agents-mcp.exe", "Setup.MSI", "run.bat", "x.ps1", "link.lnk", "a.HTA", "s.js"]
            .iter()
            .for_each(|name| assert!(is_risky_download(Path::new(name)), "{name} should be risky"));
        ["report.pdf", "photo.png", "data.zip", "notes.txt", "page.html", "no-extension"]
            .iter()
            .for_each(|name| assert!(!is_risky_download(Path::new(name)), "{name} should not be risky"));
    }

    #[test]
    fn duplicate_names_get_a_number() {
        let taken = [PathBuf::from("d/a.zip"), PathBuf::from("d/a (1).zip")];
        let exists = |p: &Path| taken.iter().any(|t| t == p);
        assert_eq!(unique_path(Path::new("d/b.zip"), exists), PathBuf::from("d/b.zip"));
        assert_eq!(unique_path(Path::new("d/a.zip"), exists), PathBuf::from("d/a (2).zip"));
        assert_eq!(unique_path(Path::new("d/README"), |p: &Path| p == Path::new("d/README")), PathBuf::from("d/README (1)"));
    }
}
