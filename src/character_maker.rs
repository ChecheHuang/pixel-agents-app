//! 「請 Claude 畫新角色」：讀 agent 在對話資料夾裡畫好的角色圖給預覽；收下時複製到固定的地方，
//! 對話之後被刪掉也不會讓角色跟著消失。

use std::path::{Path, PathBuf};

use base64::Engine;

use crate::{chats, platform, CHATS_DIR};

/// agent 要把圖畫在對話資料夾的這個位置
const SHEET: &str = "assets/characters/char_0.png";
/// 「只畫頭」模式畫的三顆頭；排成部件圖是前端的事
const HEADS: &str = "assets/characters/head.png";
/// 收下的角色放這裡，一隻一個素材資料夾（server 只會解碼新加的資料夾）
const CAST_DIR: &str = "characters";
const MAX_SHEET_BYTES: u64 = 512 * 1024;
const SHEET_HEIGHT: u32 = 96;
/// 7 格（沒有坐姿格，server 自己補）或 8 格
const SHEET_WIDTHS: [u32; 2] = [112, 128];

/// PNG 檔頭裡的寬高；不是 PNG 回 None
fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let header = bytes.get(..24)?;
    if &header[..8] != b"\x89PNG\r\n\x1a\n" || &header[12..16] != b"IHDR" {
        return None;
    }
    let number = |at: usize| u32::from_be_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]]);
    Some((number(16), number(20)))
}

fn check_sheet(bytes: &[u8]) -> Result<(), String> {
    match png_size(bytes) {
        Some((width, SHEET_HEIGHT)) if SHEET_WIDTHS.contains(&width) => Ok(()),
        Some((width, height)) => Err(format!("圖是 {width}×{height}，要 112×96 或 128×96")),
        None => Err("char_0.png 不是 PNG 圖檔".to_string()),
    }
}

fn app_dir() -> Result<PathBuf, String> {
    platform::app_dir().ok_or_else(|| "找不到小程式資料夾".to_string())
}

/// 只讀對話資料夾裡固定的那一張；還沒畫好回 None
fn read_sheet(folder: &Path) -> Result<Option<Vec<u8>>, String> {
    if !chats::is_chat_folder(&app_dir()?.join(CHATS_DIR), folder) {
        return Err("只能讀對話資料夾裡的角色圖".to_string());
    }
    let file = folder.join(SHEET);
    let Ok(meta) = std::fs::metadata(&file) else { return Ok(None) };
    if meta.len() > MAX_SHEET_BYTES {
        return Err("角色圖太大了".to_string());
    }
    let bytes = std::fs::read(&file).map_err(|e| format!("讀不到角色圖：{e}"))?;
    check_sheet(&bytes)?;
    Ok(Some(bytes))
}

/// 畫好的圖（data URL）；還沒畫好回 None，畫錯規格回錯誤說明
#[tauri::command]
pub async fn character_sheet(folder: String) -> Result<Option<String>, String> {
    let sheet = read_sheet(Path::new(&folder))?;
    Ok(sheet.map(|bytes| format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))))
}

/// 「只畫頭」畫好的圖（data URL）；還沒畫好回 None。尺寸由前端檢查
#[tauri::command]
pub async fn character_head(folder: String) -> Result<Option<String>, String> {
    let folder = PathBuf::from(folder);
    if !chats::is_chat_folder(&app_dir()?.join(CHATS_DIR), &folder) {
        return Err("只能讀對話資料夾裡的角色圖".to_string());
    }
    let file = folder.join(HEADS);
    let Ok(meta) = std::fs::metadata(&file) else { return Ok(None) };
    if meta.len() > MAX_SHEET_BYTES {
        return Err("角色圖太大了".to_string());
    }
    let bytes = std::fs::read(&file).map_err(|e| format!("讀不到角色圖：{e}"))?;
    png_size(&bytes).ok_or("head.png 不是 PNG 圖檔")?;
    Ok(Some(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))))
}

/// 收下：複製成一個素材資料夾，回傳它的路徑（前端再請 server 加進素材資料夾清單）
#[tauri::command]
pub async fn character_accept(folder: String) -> Result<String, String> {
    let folder = PathBuf::from(folder);
    let bytes = read_sheet(&folder)?.ok_or("還沒畫好")?;
    let name = folder.file_name().and_then(|name| name.to_str()).ok_or("資料夾名稱不對")?;
    add_to_cast(name, &bytes)
}

/// 收下從圖片轉好的角色（前端給 PNG 的 base64）
#[tauri::command]
pub async fn character_import(png_base64: String) -> Result<String, String> {
    if png_base64.len() as u64 > MAX_SHEET_BYTES * 2 {
        return Err("角色圖太大了".to_string());
    }
    let bytes = base64::engine::general_purpose::STANDARD.decode(png_base64).map_err(|e| format!("圖的資料壞了：{e}"))?;
    check_sheet(&bytes)?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_err(|e| e.to_string())?.as_millis();
    add_to_cast(&format!("image-{stamp}"), &bytes)
}

/// 收下的圖片角色匯出分享：回傳原圖（data URL）。只讀角色資料夾裡的
#[tauri::command]
pub async fn character_export(directory: String) -> Result<String, String> {
    let cast = app_dir()?.join(CAST_DIR).canonicalize().map_err(|e| format!("找不到角色資料夾：{e}"))?;
    let file = Path::new(&directory).join(SHEET).canonicalize().map_err(|e| format!("找不到角色圖：{e}"))?;
    if !file.starts_with(&cast) {
        return Err("只能匯出收下的圖片角色".to_string());
    }
    let bytes = std::fs::read(&file).map_err(|e| format!("讀不到角色圖：{e}"))?;
    check_sheet(&bytes)?;
    Ok(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

fn add_to_cast(name: &str, bytes: &[u8]) -> Result<String, String> {
    let target = app_dir()?.join(CAST_DIR).join(name);
    let file = target.join(SHEET);
    let parent = file.parent().ok_or("路徑不對")?;
    std::fs::create_dir_all(parent).map_err(|e| format!("建立角色資料夾失敗：{e}"))?;
    std::fs::write(&file, bytes).map_err(|e| format!("存角色圖失敗：{e}"))?;
    Ok(target.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR".to_vec();
        bytes.extend(width.to_be_bytes());
        bytes.extend(height.to_be_bytes());
        bytes
    }

    #[test]
    fn only_character_sheet_sizes_pass() {
        assert!(check_sheet(&png(112, 96)).is_ok());
        assert!(check_sheet(&png(128, 96)).is_ok());
        assert!(check_sheet(&png(128, 128)).is_err());
        assert!(check_sheet(b"not a png").is_err());
    }
}
