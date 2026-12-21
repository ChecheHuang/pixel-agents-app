//! PDF 預覽：檔案面板不把整份 PDF 轉成 base64 塞進頁面（動輒十幾 MB），
//! 而是登記一個代號，由自訂協定 pa-pdf 把檔案交給 WebView2 內建的 PDF 檢視器（有翻頁、縮放、搜尋）。
//! 協定只認代號、不收路徑：能被讀的只有檔案面板（files_read，已限制在使用者開啟的資料夾內）登記過的檔案。

use std::{
    path::{Path, PathBuf},
    sync::Mutex,
};

pub const SCHEME: &str = "pa-pdf";
/// 超過就不預覽（整份讀進記憶體回給檢視器）
pub const MAX_PDF_BYTES: u64 = 100 * 1024 * 1024;
/// 同時記著幾份；最舊的先忘掉（忘掉的那份重新點開就會再登記）
const MAX_REGISTERED: usize = 16;

static REGISTERED: Mutex<Vec<(u64, PathBuf)>> = Mutex::new(Vec::new());

/// 登記一份 PDF 並回傳代號；同一個檔案重複登記回同一個代號
pub fn register(path: &Path) -> u64 {
    let Ok(mut registered) = REGISTERED.lock() else { return 0 };
    if let Some((token, _)) = registered.iter().find(|(_, known)| known == path) {
        return *token;
    }
    let token = registered.iter().map(|(token, _)| *token).max().unwrap_or(0) + 1;
    registered.push((token, path.to_path_buf()));
    if registered.len() > MAX_REGISTERED {
        registered.remove(0);
    }
    token
}

/// 網址路徑 "/12.pdf" 或 "/12" → 代號 12（純計算）
fn token_of(uri_path: &str) -> Option<u64> {
    uri_path.strip_prefix('/')?.trim_end_matches(".pdf").parse().ok()
}

fn path_of(token: u64) -> Option<PathBuf> {
    REGISTERED.lock().ok()?.iter().find(|(known, _)| *known == token).map(|(_, path)| path.clone())
}

/// 讀檔是阻塞的，要在 spawn_blocking 裡呼叫
pub fn serve(uri_path: &str) -> tauri::http::Response<Vec<u8>> {
    let respond = |status| tauri::http::Response::builder().status(status);
    let bytes = token_of(uri_path).and_then(path_of).and_then(|path| std::fs::read(path).ok());
    match bytes {
        Some(bytes) => respond(200).header("Content-Type", "application/pdf").header("Cache-Control", "no-store").body(bytes).unwrap(),
        None => respond(404).body(Vec::new()).unwrap(),
    }
}

pub fn serve_async(request: tauri::http::Request<Vec<u8>>, responder: tauri::UriSchemeResponder) {
    tauri::async_runtime::spawn_blocking(move || responder.respond(serve(request.uri().path())));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_is_read_from_the_url_path() {
        assert_eq!(token_of("/12.pdf"), Some(12));
        assert_eq!(token_of("/7"), Some(7));
        assert_eq!(token_of("/../secret"), None);
        assert_eq!(token_of("/C:/x.pdf"), None);
        assert_eq!(token_of("12"), None);
    }

    #[test]
    fn same_file_keeps_its_token_and_old_ones_are_forgotten() {
        let first = register(Path::new("C:/pdf-test/a.pdf"));
        assert_eq!(register(Path::new("C:/pdf-test/a.pdf")), first);
        (0..MAX_REGISTERED).for_each(|n| {
            register(Path::new(&format!("C:/pdf-test/more-{n}.pdf")));
        });
        assert!(path_of(first).is_none());
    }
}
