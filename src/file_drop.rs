//! 終端機的檔案輸入（前端見 file-drop.js）：
//! - 作業系統的檔案拖放：Mac 由 Tauri 攔下（on_webview_event）；Windows 交給網頁收，檔案物件再用 listen_dropped_file_paths 換回路徑
//! - 貼上截圖：頁面把剪貼簿圖片的 PNG bytes 交給 `save_clipboard_image` 存成暫存檔

use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use tauri::{
    ipc::{InvokeBody, Request},
    DragDropEvent, Webview, WebviewEvent,
};

/// 貼上的截圖與頁面框選截圖都放在 <系統暫存>/這個資料夾；claude-settings.json 把它列為 Claude 可以讀的額外資料夾（見 main.rs）
pub(crate) const TEMP_DIR_NAME: &str = "pixel-agents-app";
const IMAGE_PREFIX: &str = "paste-";
const IMAGE_EXTENSION: &str = "png";
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
/// 截圖不會太大；擋掉誤傳的巨量資料
const MAX_IMAGE_BYTES: usize = 50 * 1024 * 1024;
/// 暫存截圖只留一週，避免越積越多
const IMAGE_MAX_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);

fn paths_json(paths: &[PathBuf]) -> serde_json::Value {
    paths
        .iter()
        .map(|path| path.to_string_lossy().into_owned())
        .collect::<Vec<_>>()
        .into()
}

fn notify_page(webview: &Webview, message: serde_json::Value) {
    // 頁面還沒載入完或沒有 file-drop.js 時 __paFileDrop 不存在，用 && 略過
    let _ = webview.eval(format!("window.__paFileDrop&&window.__paFileDrop({message})"));
}

/// 接在 `tauri::Builder::on_webview_event`
pub fn on_webview_event(webview: &Webview, event: &WebviewEvent) {
    let WebviewEvent::DragDrop(drag) = event else {
        return;
    };
    let message = match drag {
        DragDropEvent::Enter { paths, position } => {
            serde_json::json!({ "type": "enter", "paths": paths_json(paths), "x": position.x, "y": position.y })
        }
        DragDropEvent::Over { position } => {
            serde_json::json!({ "type": "over", "x": position.x, "y": position.y })
        }
        DragDropEvent::Drop { paths, position } => {
            serde_json::json!({ "type": "drop", "paths": paths_json(paths), "x": position.x, "y": position.y })
        }
        DragDropEvent::Leave => serde_json::json!({ "type": "leave" }),
        _ => return,
    };
    notify_page(webview, message);
}

fn is_old_paste_image(path: &Path) -> bool {
    let is_paste_image = path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with(IMAGE_PREFIX));
    is_paste_image
        && std::fs::metadata(path)
            .and_then(|meta| meta.modified())
            .ok()
            .and_then(|modified| modified.elapsed().ok())
            .is_some_and(|age| age > IMAGE_MAX_AGE)
}

fn remove_old_images(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    // 清不掉（被占用等）不影響這次貼上，下次再清
    entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| is_old_paste_image(path))
        .for_each(|path| {
            let _ = std::fs::remove_file(path);
        });
}

/// body 是 PNG 的原始 bytes（頁面直接傳 Uint8Array）；回傳存檔路徑
#[tauri::command]
pub async fn save_clipboard_image(request: Request<'_>) -> Result<String, String> {
    let InvokeBody::Raw(bytes) = request.body() else {
        return Err("沒有收到圖片資料".into());
    };
    if bytes.len() > MAX_IMAGE_BYTES {
        return Err("圖片太大".into());
    }
    if !bytes.starts_with(&PNG_SIGNATURE) {
        return Err("不是 PNG 圖片".into());
    }
    write_temp_png(bytes)
}

fn write_temp_png(bytes: &[u8]) -> Result<String, String> {
    let millis = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_millis();
    // Windows 是 %TEMP%，Mac 是 $TMPDIR
    let dir = std::env::temp_dir().join(TEMP_DIR_NAME);
    std::fs::create_dir_all(&dir).map_err(|e| format!("無法建立暫存資料夾：{e}"))?;
    remove_old_images(&dir);
    let path = dir.join(format!("{IMAGE_PREFIX}{millis}.{IMAGE_EXTENSION}"));
    std::fs::write(&path, bytes).map_err(|e| format!("無法寫入截圖：{e}"))?;
    Ok(path.to_string_lossy().into_owned())
}

/// 剪貼簿的文字（終端機面板的 Ctrl+V 用；原生剪貼簿不必跟網頁要權限）。沒有文字回空字串
#[tauri::command]
pub fn clipboard_text() -> String {
    arboard::Clipboard::new().and_then(|mut clipboard| clipboard.get_text()).unwrap_or_default()
}

/// 把文字放進剪貼簿（終端機面板選取後 Ctrl+C）
#[tauri::command]
pub fn clipboard_set_text(text: String) -> Result<(), String> {
    arboard::Clipboard::new().and_then(|mut clipboard| clipboard.set_text(text)).map_err(|e| format!("無法寫入剪貼簿：{e}"))
}

/// 剪貼簿現在是不是「只有圖片」（沒有文字）：Ctrl+V 要不要當成貼圖處理。
/// 用原生剪貼簿讀，不像網頁的剪貼簿 API 要權限、讀不到。
/// async＋背景執行緒：終端機裡每按一次 Ctrl+V 都會問，而確認「有圖片」要把整張圖解出來（螢幕截圖有幾十 MB 的像素），
/// 同步的 command 會在主執行緒做這件事，畫面會頓一下
#[tauri::command]
pub async fn clipboard_has_only_image() -> bool {
    tauri::async_runtime::spawn_blocking(has_only_image).await.unwrap_or(false)
}

fn has_only_image() -> bool {
    let Ok(mut clipboard) = arboard::Clipboard::new() else {
        return false;
    };
    let has_text = clipboard.get_text().is_ok_and(|text| !text.trim().is_empty());
    !has_text && clipboard.get_image().is_ok()
}

/// 把剪貼簿的圖片存成暫存 PNG 並回傳路徑（給普通終端機貼路徑用）；剪貼簿沒有圖片回 None
#[tauri::command]
pub async fn clipboard_image_to_file() -> Result<Option<String>, String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|e| format!("讀不到剪貼簿：{e}"))?;
    let Ok(image) = clipboard.get_image() else {
        return Ok(None);
    };
    let rgba = image::RgbaImage::from_raw(image.width as u32, image.height as u32, image.bytes.into_owned()).ok_or("剪貼簿圖片格式不對")?;
    let mut png = Vec::new();
    rgba.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).map_err(|e| format!("轉成 PNG 失敗：{e}"))?;
    write_temp_png(&png).map(Some)
}

/// 網頁用 `chrome.webview.postMessageWithAdditionalObjects` 送來的檔案物件 → 真實路徑。
/// 網頁基於安全拿不到拖進來的檔案路徑，WebView2 只把路徑交給宿主程式。
/// 這則訊息 Tauri 的 IPC 也會收到，它認不得格式只會在 console 印一行錯誤，不影響其他指令
#[cfg(windows)]
pub fn listen_dropped_file_paths(window: &tauri::WebviewWindow) {
    use webview2_com::{
        take_pwstr,
        Microsoft::Web::WebView2::Win32::{
            ICoreWebView2File, ICoreWebView2WebMessageReceivedEventArgs2,
        },
        WebMessageReceivedEventHandler,
    };
    use windows_core::{Interface, PWSTR};

    const MESSAGE_TYPE: &str = "pa-dropped-files";

    let page = window.clone();
    let result = window.with_webview(move |webview| {
        let page = page.clone();
        let handler = WebMessageReceivedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let Ok(args) = args.cast::<ICoreWebView2WebMessageReceivedEventArgs2>() else {
                return Ok(());
            };
            let message = unsafe {
                let mut raw = PWSTR::null();
                if args.TryGetWebMessageAsString(&mut raw).is_err() {
                    return Ok(());
                }
                take_pwstr(raw)
            };
            let Ok(message) = serde_json::from_str::<serde_json::Value>(&message) else {
                return Ok(());
            };
            if message["type"] != MESSAGE_TYPE {
                return Ok(());
            }
            let objects = unsafe { args.AdditionalObjects()? };
            let mut count = 0u32;
            unsafe { objects.Count(&mut count)? };
            let paths: Vec<PathBuf> = (0..count)
                .filter_map(|i| unsafe {
                    objects
                        .GetValueAtIndex(i)
                        .ok()?
                        .cast::<ICoreWebView2File>()
                        .ok()
                })
                .filter_map(|file| unsafe {
                    let mut raw = PWSTR::null();
                    file.Path(&mut raw).ok()?;
                    Some(PathBuf::from(take_pwstr(raw)))
                })
                .collect();
            let reply = serde_json::json!({ "id": message["id"], "paths": paths_json(&paths) });
            let _ = page.eval(format!(
                "window.__paDroppedPaths&&window.__paDroppedPaths({reply})"
            ));
            Ok(())
        }));
        let registered = unsafe {
            webview.controller().CoreWebView2().and_then(|core| {
                let mut token = Default::default();
                core.add_WebMessageReceived(&handler, &mut token)
            })
        };
        if let Err(e) = registered {
            eprintln!("拖放路徑通道註冊失敗：{e}");
        }
    });
    if let Err(e) = result {
        eprintln!("拖放路徑通道註冊失敗：{e}");
    }
}
