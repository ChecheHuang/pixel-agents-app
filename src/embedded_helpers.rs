//! Windows 單檔（免安裝）版：把輔助程式的位元組內嵌在主程式裡，啟動時解到使用者資料夾。
//!
//! 內嵌只在 `scripts/build-windows.sh` 設了 PA_EMBED_DIR 時才開（build.rs 會發出 `pa_embedded` cfg）；
//! 平常 `cargo build` 沒有內嵌，呼叫端要退回「輔助程式放在主程式旁邊」的舊做法。

use std::{
    fs,
    io::{self, ErrorKind},
    path::Path,
};

#[cfg(pa_embedded)]
const CLAUDE_SHIM_BYTES: Option<&[u8]> = Some(include_bytes!(concat!(
    env!("PA_EMBED_DIR_ABS"),
    "/claude-shim.exe"
)));
#[cfg(not(pa_embedded))]
const CLAUDE_SHIM_BYTES: Option<&[u8]> = None;

#[cfg(pa_embedded)]
const MCP_SERVER_BYTES: Option<&[u8]> = Some(include_bytes!(concat!(
    env!("PA_EMBED_DIR_ABS"),
    "/pixel-agents-mcp.exe"
)));
#[cfg(not(pa_embedded))]
const MCP_SERVER_BYTES: Option<&[u8]> = None;

pub const MCP_SERVER_FILE: &str = "pixel-agents-mcp.exe";

/// 內嵌的 claude 轉接程式；沒內嵌（開發版）回 None
pub fn claude_shim() -> Option<&'static [u8]> {
    CLAUDE_SHIM_BYTES
}

/// 內嵌的 MCP server；沒內嵌回 None
pub fn mcp_server() -> Option<&'static [u8]> {
    MCP_SERVER_BYTES
}

/// 內容不同才寫入。回傳 true 表示有寫。
/// 先寫成暫存檔再改名：目標被執行中的程式鎖住（例如 Claude Desktop 正開著 pixel-agents-mcp.exe）時
/// 改名會失敗，舊檔完整保留，不會留下寫到一半的 exe
pub fn write_if_changed(target: &Path, bytes: &[u8]) -> io::Result<bool> {
    let is_same = fs::read(target).is_ok_and(|existing| existing == bytes);
    if is_same {
        return Ok(false);
    }
    let parent = target
        .parent()
        .ok_or_else(|| io::Error::new(ErrorKind::InvalidInput, "目標路徑沒有上層資料夾"))?;
    fs::create_dir_all(parent)?;
    let temp = target.with_extension("exe.new");
    fs::write(&temp, bytes)?;
    replace_file(&temp, target).inspect_err(|_| {
        let _ = fs::remove_file(&temp);
    })?;
    Ok(true)
}

/// 目標被執行中的程式佔著時，Windows 不讓蓋掉它，但允許改名：先把舊檔挪成 .old-<序號>，新檔再補上去。
/// 這樣正在跑的 MCP 不用關，下一個 session 起來就是新版（以前直接改名失敗，舊版就一直留著）
fn replace_file(temp: &Path, target: &Path) -> io::Result<()> {
    if fs::rename(temp, target).is_ok() {
        return Ok(());
    }
    let aside = target.with_extension(format!("exe.old-{}", std::process::id()));
    fs::rename(target, &aside)?;
    fs::rename(temp, target).inspect_err(|_| {
        let _ = fs::rename(&aside, target);
    })
}

/// 清掉上次挪開的舊檔（還被佔著的刪不掉，下次啟動再清）
fn remove_old_files(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    entries
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().contains(".exe.old-"))
        .for_each(|entry| {
            let _ = fs::remove_file(entry.path());
        });
}

/// 啟動時把 MCP server 解到 app 資料夾，「安裝到 Claude Desktop」才有固定路徑可寫。
/// 失敗不擋啟動：沿用舊檔，只記一行
pub fn extract_mcp_server(app_dir: &Path) {
    let Some(bytes) = mcp_server() else {
        return;
    };
    let target = app_dir.join(MCP_SERVER_FILE);
    remove_old_files(app_dir);
    if let Err(e) = write_if_changed(&target, bytes) {
        eprintln!(
            "[embedded] 解出 {} 失敗，沿用現有檔案：{e}",
            target.display()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let dir =
            std::env::temp_dir().join(format!("pa-embedded-test-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn writes_only_when_content_differs() {
        let dir = temp_dir("write");
        let target = dir.join("x.exe");
        assert!(write_if_changed(&target, b"one").unwrap());
        assert!(!write_if_changed(&target, b"one").unwrap());
        assert!(write_if_changed(&target, b"two").unwrap());
        assert_eq!(fs::read(&target).unwrap(), b"two");
        assert!(!dir.join("x.exe.new").exists());
        let _ = fs::remove_dir_all(&dir);
    }
}
