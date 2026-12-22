//! 伺服器 token：`server/src/serverToken.ts`。
//!
//! token 是唯一讓瀏覽器連線拿到權限（開 agent、接終端機、開關 hook）的東西。存在
//! `~/.pixel-agents/standalone-token`，重開後沿用——工坊本體（`src/main.rs`）與 MCP
//! （`src/bin/pixel-agents-mcp/office.rs`）都直接讀這個檔，檔名與格式（UUID＋換行）不能變。
//!
//! 寫不進去（家目錄唯讀）時退回「這次執行專用」的 token：server 照樣能用，只是重開後網址會變。
//! 沒搬的：`--rotate-token`（工坊不用；要撤銷就刪掉檔案重開）。

use std::fs;
use std::io;
use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;

use super::paths::AppPaths;

/// 我們自己寫的 token 是 UUID；檔案裡是別的東西就當作損壞、換新的，不交給驗證關卡。
static USABLE_TOKEN: LazyLock<Regex> = LazyLock::new(|| {
    // 常數 pattern，測試涵蓋。
    Regex::new(r"^[A-Za-z0-9-]{16,128}$").expect("token 格式的 regex 是常數")
});

pub fn is_usable_token(token: &str) -> bool {
    USABLE_TOKEN.is_match(token)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StandaloneToken {
    pub token: String,
    /// 寫檔失敗、改用這次執行專用的 token 時，失敗的原因（給啟動 log 用）。
    pub persist_error: Option<String>,
}

/// 讀既有的 token，沒有或壞掉就產生新的並寫入（tmp＋rename，權限 0600）。
/// 同步讀寫小檔：在啟動時呼叫一次，呼叫端放進 `spawn_blocking`。
pub fn load_or_create_standalone_token(paths: &AppPaths) -> StandaloneToken {
    let file = paths.standalone_token_file();
    let existing = fs::read_to_string(&file).ok().map(|text| text.trim().to_owned()).filter(|t| is_usable_token(t));
    if let Some(token) = existing {
        return StandaloneToken { token, persist_error: None };
    }
    let token = uuid::Uuid::new_v4().to_string();
    let persist_error = write_private_file(PrivateFile { path: &file, contents: &format!("{token}\n") }).err().map(|e| e.to_string());
    if let Some(error) = &persist_error {
        eprintln!("[Pixel Agents] 無法保存伺服器 token（{error}），改用這次執行專用的 token。");
    }
    StandaloneToken { token, persist_error }
}

#[derive(Debug, Clone, Copy)]
pub struct PrivateFile<'a> {
    pub path: &'a Path,
    pub contents: &'a str,
}

/// 原子寫入只有自己讀得到的檔案：資料夾 0700、檔案 0600（unix），先寫 `.tmp` 再 rename，
/// 讀的人永遠看不到寫一半的內容；新檔一定是 0600，即使舊檔權限比較寬。
/// token 與伺服器登記檔共用。
pub fn write_private_file(file: PrivateFile<'_>) -> io::Result<()> {
    if let Some(dir) = file.path.parent() {
        create_private_dir(dir)?;
    }
    let tmp = file.path.with_file_name(format!(
        "{}.tmp",
        file.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
    ));
    // 上次留下的 .tmp（當機）先清掉；不存在是正常的。
    match fs::remove_file(&tmp) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    write_new_private(&tmp, file.contents)?;
    fs::rename(&tmp, file.path)
}

#[cfg(unix)]
fn create_private_dir(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    // 已存在的資料夾不會被收緊（跟 Node 的 mkdirSync 一樣）；保護靠檔案自己的 0600。
    fs::DirBuilder::new().recursive(true).mode(0o700).create(dir)
}

#[cfg(not(unix))]
fn create_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)
}

#[cfg(unix)]
fn write_new_private(path: &Path, contents: &str) -> io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let mut file = fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(path)?;
    file.write_all(contents.as_bytes())
}

#[cfg(not(unix))]
fn write_new_private(path: &Path, contents: &str) -> io::Result<()> {
    // Windows：使用者設定檔資料夾本來就只有本人（與系統管理員）讀得到，Node 版的 mode 在這裡也沒有作用。
    fs::write(path, contents)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_paths() -> (tempfile::TempDir, AppPaths) {
        let dir = tempfile::tempdir().expect("建得了暫存資料夾");
        let paths = AppPaths::new(dir.path().to_path_buf());
        (dir, paths)
    }

    #[test]
    fn usable_token_shape() {
        assert!(is_usable_token("123e4567-e89b-12d3-a456-426614174000"));
        assert!(!is_usable_token("short"));
        assert!(!is_usable_token("has spaces in it, not a token"));
        assert!(!is_usable_token(&"a".repeat(129)));
    }

    #[test]
    fn mints_and_persists_then_reuses() {
        let (_dir, paths) = temp_paths();
        let first = load_or_create_standalone_token(&paths);
        assert_eq!(first.persist_error, None);
        assert!(is_usable_token(&first.token));
        let on_disk = fs::read_to_string(paths.standalone_token_file()).expect("寫進去了");
        assert_eq!(on_disk, format!("{}\n", first.token));
        assert_eq!(load_or_create_standalone_token(&paths).token, first.token);
    }

    #[test]
    fn replaces_a_damaged_token_file() {
        let (_dir, paths) = temp_paths();
        write_private_file(PrivateFile { path: &paths.standalone_token_file(), contents: "not a token!\n" }).expect("寫得進去");
        let token = load_or_create_standalone_token(&paths).token;
        assert_ne!(token, "not a token!");
        assert!(is_usable_token(&token));
    }

    #[test]
    fn accepts_a_token_with_surrounding_whitespace() {
        let (_dir, paths) = temp_paths();
        let token = "abcdef0123456789-abcdef";
        write_private_file(PrivateFile { path: &paths.standalone_token_file(), contents: &format!("  {token}\r\n") }).expect("寫得進去");
        assert_eq!(load_or_create_standalone_token(&paths).token, token);
    }

    #[test]
    fn falls_back_to_a_process_token_when_home_is_unwritable() {
        let (dir, _) = temp_paths();
        // 讓「家目錄」是一個檔案：底下建不了資料夾。
        let blocker = dir.path().join("home-is-a-file");
        fs::write(&blocker, "x").expect("寫得進去");
        let result = load_or_create_standalone_token(&AppPaths::new(blocker));
        assert!(result.persist_error.is_some());
        assert!(is_usable_token(&result.token));
    }

    #[cfg(unix)]
    #[test]
    fn token_file_is_private() {
        use std::os::unix::fs::PermissionsExt;
        let (_dir, paths) = temp_paths();
        load_or_create_standalone_token(&paths);
        let mode = fs::metadata(paths.standalone_token_file()).expect("存在").permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
