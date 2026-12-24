//! 執行時下載的外部程式（cloudflared、devtunnel、ffmpeg）與工坊自己的更新檔（self_update.rs）：SHA-256 對得上才交給呼叫端。
//! 「最新版」網址或下載來源被換掉時，下載到的會是另一個程式，下次啟動就直接以使用者身分執行；
//! 固定版本＋雜湊讓這種替換只會變成「下載失敗」。外部程式要升級版本時，同時改網址與雜湊；更新檔的雜湊來自驗過的簽章。

use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;
use std::process::Command;

/// 一個固定版本的下載：網址＋發布檔的 SHA-256（小寫十六進位）
pub struct PinnedDownload<'a> {
    pub url: &'a str,
    pub sha256: &'a str,
}

const READ_CHUNK: usize = 64 * 1024;
// 不跳出主控台視窗（CREATE_NO_WINDOW）
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

/// 讀出整個內容的 SHA-256（小寫十六進位）
fn sha256_of(mut reader: impl Read) -> std::io::Result<String> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; READ_CHUNK];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hasher.finalize().iter().map(|byte| format!("{byte:02x}")).collect())
}

fn check_hash(HashCheck { actual, expected }: HashCheck) -> Result<(), String> {
    if actual.eq_ignore_ascii_case(expected) {
        return Ok(());
    }
    Err(format!("下載的檔案跟預期的版本不同（SHA-256 {actual}），為了安全沒有使用"))
}

struct HashCheck<'a> {
    actual: &'a str,
    expected: &'a str,
}

/// 用 curl 下載到 destination，雜湊不符就刪掉並回錯誤；成功時 destination 就是驗過的檔案
pub fn download(DownloadTo { pinned, destination }: DownloadTo) -> Result<(), String> {
    let mut command = Command::new("curl");
    command.args(["--fail", "--location", "--silent", "--show-error", "--output"]).arg(destination).arg(pinned.url);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
    let output = command.output().map_err(|e| format!("無法執行 curl：{e}"))?;
    if !output.status.success() {
        let _ = std::fs::remove_file(destination);
        return Err(format!("下載失敗：{}", String::from_utf8_lossy(&output.stderr).trim()));
    }
    let verified = std::fs::File::open(destination)
        .and_then(sha256_of)
        .map_err(|e| format!("讀不到下載的檔案：{e}"))
        .and_then(|actual| check_hash(HashCheck { actual: &actual, expected: pinned.sha256 }));
    if verified.is_err() {
        let _ = std::fs::remove_file(destination);
    }
    verified
}

pub struct DownloadTo<'a> {
    pub pinned: &'a PinnedDownload<'a>,
    pub destination: &'a Path,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_pinned_content_passes() {
        // "abc" 的 SHA-256（FIPS 180-2 範例）
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        let actual = sha256_of("abc".as_bytes()).unwrap();
        assert_eq!(actual, abc);
        assert!(check_hash(HashCheck { actual: &actual, expected: &abc.to_uppercase() }).is_ok());
        let other = sha256_of("abd".as_bytes()).unwrap();
        assert!(check_hash(HashCheck { actual: &other, expected: abc }).is_err());
    }
}
