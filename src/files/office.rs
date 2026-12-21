//! PowerPoint／Excel 預覽：請這台電腦裝的 Microsoft Office 在背景把檔案轉成 PDF，再交給 PDF 檢視器顯示（pdf.rs），
//! 版面、顏色、圖表跟原檔一樣。轉好的 PDF 依「路徑＋檔案簽章」快取，檔案沒動就不用再轉。
//! 沒裝 Office、轉檔失敗或逾時就回錯誤，由呼叫端退回別的顯示方式。只在 Windows 上做（用 PowerShell 呼叫 COM）。

use std::path::{Path, PathBuf};

/// 轉檔最久等多久；第一次啟動 Office 要幾秒，大簡報更久
#[cfg(windows)]
const CONVERT_TIMEOUT_SECS: u64 = 90;
/// 快取的 PDF 超過這麼久沒動就刪掉
#[cfg(windows)]
const KEEP_FOR_SECS: u64 = 7 * 24 * 60 * 60;

/// 哪些副檔名交給 Office 轉（純計算）
pub fn is_office_previewable(extension: &str) -> bool {
    matches!(extension, "pptx" | "ppt" | "pps" | "ppsx" | "xls" | "xlsx" | "xlsm")
}

fn is_presentation(extension: &str) -> bool {
    matches!(extension, "pptx" | "ppt" | "pps" | "ppsx")
}

/// 快取檔名：路徑加簽章的雜湊（純計算）。檔案內容變了簽章就變，會重轉
fn cache_name(path: &Path, signature: &str) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    path.to_string_lossy().to_lowercase().hash(&mut hasher);
    signature.hash(&mut hasher);
    format!("{:016x}.pdf", hasher.finish())
}

/// 簡報用 PowerPoint、試算表用 Excel。已經開著的 Office 不關（使用者可能正在用），自己開的才關；
/// 路徑一律用環境變數傳，不拼進腳本，免得檔名裡的引號變成指令
const PRESENTATION_SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
$created = $false
try { $app = [Runtime.InteropServices.Marshal]::GetActiveObject('PowerPoint.Application') } catch { $app = New-Object -ComObject PowerPoint.Application; $created = $true }
try {
  $presentation = $app.Presentations.Open($env:PA_IN, -1, -1, 0)
  try { $presentation.SaveAs($env:PA_OUT, 32) } finally { $presentation.Close() }
} finally { if ($created) { $app.Quit() } }
"#;

const SPREADSHEET_SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
$created = $false
try { $app = [Runtime.InteropServices.Marshal]::GetActiveObject('Excel.Application') } catch { $app = New-Object -ComObject Excel.Application; $created = $true; $app.Visible = $false; $app.DisplayAlerts = $false }
try {
  $book = $app.Workbooks.Open($env:PA_IN, 0, $true)
  try { $book.ExportAsFixedFormat(0, $env:PA_OUT) } finally { $book.Close($false) }
} finally { if ($created) { $app.Quit() } }
"#;

/// 轉成 PDF 並回傳 PDF 的路徑（有快取就直接回）。會阻塞，要在 spawn_blocking 裡呼叫
#[cfg(windows)]
pub fn to_pdf(source: &Path, signature: &str) -> Result<PathBuf, String> {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant, SystemTime};

    let extension = source.extension().and_then(|ext| ext.to_str()).unwrap_or_default().to_ascii_lowercase();
    let dir = crate::mcp_bridge::app_dir().ok_or("找不到小程式資料夾")?.join("office-pdf");
    std::fs::create_dir_all(&dir).map_err(|e| format!("建不了快取資料夾：{e}"))?;
    let output = dir.join(cache_name(source, signature));
    if output.is_file() {
        return Ok(output);
    }
    // 順手清掉過期的快取
    std::fs::read_dir(&dir).into_iter().flatten().flatten().for_each(|entry| {
        let is_old = entry.metadata().and_then(|meta| meta.modified()).ok().and_then(|time| SystemTime::now().duration_since(time).ok()).is_some_and(|age| age.as_secs() > KEEP_FOR_SECS);
        if is_old {
            let _ = std::fs::remove_file(entry.path());
        }
    });

    let script = if is_presentation(&extension) { PRESENTATION_SCRIPT } else { SPREADSHEET_SCRIPT };
    let mut child = Command::new("powershell")
        .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script])
        .env("PA_IN", source)
        .env("PA_OUT", &output)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .creation_flags(0x0800_0000)
        .spawn()
        .map_err(|e| format!("叫不起 PowerShell：{e}"))?;
    let deadline = Instant::now() + Duration::from_secs(CONVERT_TIMEOUT_SECS);
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = std::fs::remove_file(&output);
            return Err(format!("轉成 PDF 超過 {CONVERT_TIMEOUT_SECS} 秒，放棄"));
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    if status.success() && output.is_file() {
        return Ok(output);
    }
    let mut reason = String::new();
    if let Some(mut stderr) = child.stderr.take() {
        let _ = std::io::Read::read_to_string(&mut stderr, &mut reason);
    }
    let _ = std::fs::remove_file(&output);
    let first_line = reason.lines().find(|line| !line.trim().is_empty()).unwrap_or("沒有裝 Microsoft Office，或這個檔案開不了");
    Err(format!("轉成 PDF 失敗：{}", first_line.trim()))
}

#[cfg(not(windows))]
pub fn to_pdf(_source: &Path, _signature: &str) -> Result<PathBuf, String> {
    Err("只有 Windows 版能預覽 Office 文件".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_slides_and_sheets_go_through_office() {
        ["pptx", "ppt", "ppsx", "xls", "xlsx", "xlsm"].iter().for_each(|ext| assert!(is_office_previewable(ext), "{ext}"));
        ["docx", "pdf", "csv", ""].iter().for_each(|ext| assert!(!is_office_previewable(ext), "{ext}"));
        assert!(is_presentation("ppt") && !is_presentation("xls"));
    }

    #[test]
    fn cache_name_follows_path_and_signature() {
        let a = cache_name(Path::new("C:/a/x.pptx"), "10-1");
        assert_eq!(a, cache_name(Path::new("c:/A/X.PPTX"), "10-1"));
        assert_ne!(a, cache_name(Path::new("C:/a/x.pptx"), "10-2"));
        assert!(a.ends_with(".pdf"));
    }
}
