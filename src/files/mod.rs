//! 「檔案」分頁的後端：唯讀地瀏覽資料夾（像 VS Code 的檔案總管）。
//! - 列出一層資料夾（懶載入）、哪些項目被 .gitignore 忽略（不隱藏，由前端用灰色顯示）
//! - 讀檔案：文字（附語法上色）、圖片、PDF（交給內建檢視器；PPT、Excel 先請 Office 轉成 PDF，見 office.rs）、Markdown（附安全的 HTML）、Word（.docx，轉成安全的 HTML）、二進位檔（只回大小與類型）
//! - 依檔名搜尋
//!
//! 安全：所有路徑都限制在使用者開啟的資料夾內（含符號連結指到外面也擋掉）；完全不寫入。

mod docx;
pub(crate) mod highlight;
mod markdown;
mod office;
pub(crate) mod pdf;
mod watch;
mod xlsx;

use crate::git::{git_command, is_safe_relative_path, run_git};
use base64::Engine;
use serde_json::{json, Value};
use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;

/// 一層資料夾最多列幾個項目（node_modules 這種動輒上萬個）
const MAX_ENTRIES: usize = 5000;
/// 文字檔最多讀多少；超過的只顯示前面並提示
const MAX_TEXT_BYTES: usize = 1_000_000;
/// 超過這麼多行的文字檔先回沒上色的內容讓畫面馬上出來，顏色由 files_highlight 補上
/// （上色是逐行解析，正式版兩千多行的 JS 約要半秒）
const HIGHLIGHT_LATER_LINES: usize = 400;
/// Markdown 轉 HTML 的上限（太大的 md 只看原始碼）
const MAX_MARKDOWN_BYTES: usize = 500_000;
/// 圖片最大多少（轉成 base64 傳進頁面）
const MAX_IMAGE_BYTES: u64 = 8_000_000;
/// Markdown 預覽內嵌的圖片：單張與整份文件的上限
const MAX_MARKDOWN_IMAGE_BYTES: u64 = 3_000_000;
const MAX_MARKDOWN_IMAGES_TOTAL_BYTES: u64 = 12_000_000;
/// 最多同時監看幾個資料夾（使用者展開很多層時的上限）
const MAX_WATCHED_FOLDERS: usize = 200;
/// Word、Excel 檔最大多少（都是 zip，太大的不解壓）
const MAX_OFFICE_BYTES: u64 = 30_000_000;
/// 判斷是不是二進位時看前多少位元組有沒有 NUL
const BINARY_SNIFF_BYTES: usize = 8000;
/// 搜尋結果最多回幾筆、最多掃幾個檔案（不是 git 專案時用走訪的）
const MAX_SEARCH_RESULTS: usize = 100;
const MAX_WALKED_FILES: usize = 30_000;

const IMAGE_TYPES: [(&str, &str); 9] = [
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("jpeg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
    ("bmp", "image/bmp"),
    ("ico", "image/x-icon"),
    ("svg", "image/svg+xml"),
    ("avif", "image/avif"),
];

/// 工作資料夾與要看的相對路徑 → 兩者的實際路徑（解開符號連結）。結果一定在資料夾裡面，否則回錯誤
fn resolve(dir: &str, relative: &str) -> Result<(PathBuf, PathBuf), String> {
    if !relative.is_empty() && !is_safe_relative_path(relative) {
        return Err(format!("路徑不合法：{relative}"));
    }
    let root = std::fs::canonicalize(dir).map_err(|e| format!("無法開啟資料夾 {dir}：{e}"))?;
    let target = std::fs::canonicalize(root.join(relative)).map_err(|e| format!("找不到 {relative}：{e}"))?;
    if !target.starts_with(&root) {
        return Err(format!("{relative} 在資料夾範圍外（符號連結指到外面），不顯示"));
    }
    Ok((root, target))
}

/// 目錄 \ 檔案的先後：資料夾在前，同類依名字（不分大小寫）
fn entry_order(a: &(String, bool), b: &(String, bool)) -> std::cmp::Ordering {
    b.1.cmp(&a.1).then_with(|| a.0.to_lowercase().cmp(&b.0.to_lowercase())).then_with(|| a.0.cmp(&b.0))
}

/// 問 git 哪些路徑被 .gitignore 忽略（路徑相對於 dir；資料夾要加結尾的 /，「xxx/」這種規則才認得）。
/// 不是 git 專案或 git 出錯就當作都沒忽略
pub(crate) fn ignored_paths(dir: &str, paths: &[String]) -> HashSet<String> {
    if paths.is_empty() {
        return HashSet::new();
    }
    let spawned = git_command(Path::new(dir)).args(["check-ignore", "-z", "--stdin"]).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
    let Ok(mut child) = spawned else { return HashSet::new() };
    let input: Vec<u8> = paths.iter().flat_map(|path| path.bytes().chain(std::iter::once(0))).collect();
    let Some(mut stdin) = child.stdin.take() else { return HashSet::new() };
    // 另開執行緒寫入，免得輸入、輸出的管道同時塞滿互相等
    let writer = std::thread::spawn(move || stdin.write_all(&input));
    let Ok(output) = child.wait_with_output() else { return HashSet::new() };
    let _ = writer.join();
    String::from_utf8_lossy(&output.stdout).split('\0').filter(|path| !path.is_empty()).map(str::to_string).collect()
}

/// 一層資料夾的內容（還沒問 .gitignore）：排好序、截斷，加上簽章。
/// 簽章只看畫面上看得出來的東西：有哪些項目、各是檔案還是資料夾，加上忽略規則（根目錄與這一層的 .gitignore）有沒有動。
/// 檔案的大小、修改時間不算：agent 一直在改檔案內容時，清單其實沒變，不必每次都重傳、重問 git、重畫
struct Listing {
    path: String,
    /// (名字, 是資料夾, 是符號連結)
    entries: Vec<(String, bool, bool)>,
    truncated: bool,
    signature: String,
}

const IGNORE_FILE: &str = ".gitignore";

fn modified_ms(metadata: &std::fs::Metadata) -> u128 {
    metadata.modified().ok().and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |since| since.as_millis())
}

/// (名字, 是資料夾, 是符號連結, 這一層自己的 .gitignore 的大小與修改時間)
type FoundEntry = (String, bool, bool, Option<(u64, u128)>);

fn read_listing(dir: &str, path: &str) -> Result<Listing, String> {
    use std::hash::{Hash, Hasher};
    let (root, target) = resolve(dir, path)?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    // .gitignore 改了，灰色標記會變：一起算進簽章
    std::fs::metadata(root.join(IGNORE_FILE)).ok().map(|meta| (meta.len(), modified_ms(&meta))).hash(&mut hasher);
    let mut found: Vec<FoundEntry> = std::fs::read_dir(&target)
        .map_err(|e| format!("無法讀取資料夾：{e}"))?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name == ".git" {
                return None;
            }
            let is_symlink = entry.file_type().is_ok_and(|kind| kind.is_symlink());
            // 符號連結看它指到的東西是資料夾還是檔案
            let metadata = std::fs::metadata(entry.path()).ok()?;
            // 子資料夾自己的 .gitignore 也會改變這一層的灰色標記
            let rules = (name == IGNORE_FILE && !metadata.is_dir()).then(|| (metadata.len(), modified_ms(&metadata)));
            Some((name, metadata.is_dir(), is_symlink, rules))
        })
        .collect();
    // read_dir 的順序不固定：排好序再算簽章
    found.sort_by(|a, b| entry_order(&(a.0.clone(), a.1), &(b.0.clone(), b.1)));
    let truncated = found.len() > MAX_ENTRIES;
    found.truncate(MAX_ENTRIES);
    found.hash(&mut hasher);
    let entries = found.into_iter().map(|(name, is_dir, is_symlink, _)| (name, is_dir, is_symlink)).collect();
    Ok(Listing { path: path.to_string(), entries, truncated, signature: format!("{:x}", hasher.finish()) })
}

/// 要問 git 的路徑：相對於 dir，資料夾加結尾的 /
fn paths_to_check(listing: &Listing) -> Vec<String> {
    let prefix = if listing.path.is_empty() { String::new() } else { format!("{}/", listing.path) };
    listing.entries.iter().map(|(name, is_dir, ..)| format!("{prefix}{name}{}", if *is_dir { "/" } else { "" })).collect()
}

fn listing_json(Answer { listing, ignored }: Answer) -> Value {
    let items: Vec<Value> = listing
        .entries
        .iter()
        .zip(paths_to_check(listing))
        .map(|((name, is_dir, is_symlink), checked)| json!({ "name": name, "isDir": is_dir, "isSymlink": is_symlink, "isIgnored": ignored.contains(&checked) }))
        .collect();
    json!({ "entries": items, "truncated": listing.truncated, "signature": listing.signature })
}

struct Answer<'a> {
    listing: &'a Listing,
    ignored: &'a HashSet<String>,
}

/// 回傳 { entries: [{ name, isDir, isIgnored, isSymlink }], truncated, signature }；path 是相對於 dir 的資料夾（空字串＝最上層）。
/// 排序：資料夾在前。.git 資料夾本身不列出
#[tauri::command]
pub async fn files_list(dir: String, path: String) -> Result<Value, String> {
    // 使用者開了檔案分頁，多半很快就會點檔案：先在背景把常用語言的上色規則編好（只做一次）
    static WARMED: std::sync::Once = std::sync::Once::new();
    WARMED.call_once(|| {
        std::thread::spawn(highlight::warm_up);
    });
    let listing = read_listing(&dir, &path)?;
    let ignored = ignored_paths(&dir, &paths_to_check(&listing));
    Ok(listing_json(Answer { listing: &listing, ignored: &ignored }))
}

/// 一次重讀好幾個已展開的資料夾（檔案有變動時用）：known 是各資料夾上次的簽章，沒變的只回 { unchanged: true }；
/// 有變的合起來只問一次 git check-ignore（原本是每個資料夾各開一個 git）。讀不到的資料夾回 { error }
#[tauri::command]
pub async fn files_list_many(dir: String, paths: Vec<String>, known: std::collections::HashMap<String, String>) -> Result<Value, String> {
    let results: Vec<(String, Result<Listing, String>)> = paths.iter().map(|path| (path.clone(), read_listing(&dir, path))).collect();
    let changed: Vec<&Listing> = results
        .iter()
        .filter_map(|(path, result)| result.as_ref().ok().filter(|listing| known.get(path) != Some(&listing.signature)))
        .collect();
    let ignored = ignored_paths(&dir, &changed.iter().flat_map(|listing| paths_to_check(listing)).collect::<Vec<_>>());
    let listings: serde_json::Map<String, Value> = results
        .iter()
        .map(|(path, result)| {
            let answer = match result {
                Ok(listing) if known.get(path) == Some(&listing.signature) => json!({ "unchanged": true }),
                Ok(listing) => listing_json(Answer { listing, ignored: &ignored }),
                Err(error) => json!({ "entries": [], "truncated": false, "error": error }),
            };
            (path.clone(), answer)
        })
        .collect();
    Ok(json!({ "listings": listings }))
}

/// 開始（或更新）監看專案資料夾裡 paths（相對路徑，空字串＝最上層）這些資料夾：有新增、刪除、改名就向前端發出 `files-changed`（內容是呼叫時給的 dir）。
/// 不需要是 git 專案。路徑不存在或在資料夾外的略過；失敗（系統不給監看）時前端改用慢輪詢
#[tauri::command]
pub async fn files_watch(app: tauri::AppHandle, dir: String, paths: Vec<String>) -> Result<(), String> {
    use tauri::Emitter;
    tauri::async_runtime::spawn_blocking(move || {
        let folders: HashSet<PathBuf> = paths.iter().take(MAX_WATCHED_FOLDERS).filter_map(|path| resolve(&dir, path).ok()).map(|(_, target)| target).filter(|target| target.is_dir()).collect();
        let event_dir = dir.clone();
        watch::sync(watch::Watch { dir, folders, on_change: Box::new(move || drop(app.emit("files-changed", &event_dir))) })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 要刪除的項目的實際路徑：一定在資料夾裡面、不是資料夾本身、不是 .git。
/// 只解開「上層資料夾」的符號連結，項目本身不解開：刪的是連結本身，不會順著連結刪掉別處的檔案
fn deletable_path(dir: &str, relative: &str) -> Result<PathBuf, String> {
    if !is_safe_relative_path(relative) {
        return Err(format!("路徑不合法：{relative}"));
    }
    let (parent_relative, name) = relative.rsplit_once('/').unwrap_or(("", relative));
    if name == ".git" {
        return Err("不能刪除 .git".to_string());
    }
    let (_, parent) = resolve(dir, parent_relative)?;
    let candidate = parent.join(name);
    std::fs::symlink_metadata(&candidate).map_err(|e| format!("找不到 {relative}：{e}"))?;
    Ok(candidate)
}

/// 把檔案或資料夾（連同裡面所有內容）移到資源回收筒，可以從那裡還原。不會改成永久刪除：回收筒不能用時回錯誤
#[tauri::command]
pub async fn files_delete(dir: String, path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let target = deletable_path(&dir, &path)?;
        trash::delete(&target).map_err(|e| format!("移到資源回收筒失敗：{e}"))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 右鍵「在資料夾中顯示」：開檔案總管並選到這個檔案或資料夾；路徑一定在工作資料夾裡面
#[tauri::command]
pub async fn files_reveal(dir: String, path: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || crate::pages::reveal_in_folder(&resolve(&dir, &path)?.1))
        .await
        .map_err(|e| e.to_string())?
}

/// 用系統的檔案總管打開這個資料夾本身（files_reveal 是開上一層並選取）
#[tauri::command]
pub async fn files_open_folder(dir: String) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || crate::pages::open_folder(Path::new(&dir)))
        .await
        .map_err(|e| e.to_string())?
}

fn extension_of(name: &str) -> String {
    Path::new(name).extension().and_then(|ext| ext.to_str()).unwrap_or_default().to_ascii_lowercase()
}

fn image_mime(name: &str) -> Option<&'static str> {
    let extension = extension_of(name);
    IMAGE_TYPES.iter().find(|(known, _)| *known == extension).map(|(_, mime)| *mime)
}

/// 前面一段位元組是不是文字：沒有 NUL，且是合法的 UTF-8（結尾被截斷的多位元組字元不算錯）
fn looks_like_text(bytes: &[u8]) -> bool {
    let sniff = &bytes[..bytes.len().min(BINARY_SNIFF_BYTES)];
    if sniff.contains(&0) {
        return false;
    }
    match std::str::from_utf8(bytes) {
        Ok(_) => true,
        Err(error) => error.error_len().is_none(),
    }
}

/// 位元組轉成字串；結尾如果剛好切在多位元組字元中間就去掉那半個字
fn text_of(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(error) => String::from_utf8_lossy(&bytes[..error.valid_up_to()]).into_owned(),
    }
}

struct OfficeFile {
    name: String,
    size: u64,
    signature: String,
}

/// Word 檔轉成 HTML。解壓縮與轉換是 CPU 工作，放到 blocking 執行緒，不卡住其他指令；讀不了就回 binary 並說明原因
async fn read_docx(target: &Path, OfficeFile { name, size, signature }: OfficeFile) -> Result<Value, String> {
    let unreadable = |note: &str| json!({ "kind": "binary", "name": name, "size": size, "extension": "docx", "note": note, "signature": signature });
    if size > MAX_OFFICE_BYTES {
        return Ok(unreadable("文件太大，不預覽"));
    }
    let path = target.to_path_buf();
    let converted = tauri::async_runtime::spawn_blocking(move || {
        let bytes = std::fs::read(&path).map_err(|e| format!("無法讀取：{e}"))?;
        docx::to_safe_html(&bytes)
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(match converted {
        Ok(html) => json!({ "kind": "docx", "name": name, "size": size, "html": html, "signature": signature }),
        Err(reason) => unreadable(&reason),
    })
}

/// 一張工作表的畫面資料
fn sheet_json(view: xlsx::SheetView) -> Value {
    json!({ "html": view.html, "rowCount": view.row_count, "columnCount": view.column_count, "isTruncated": view.is_truncated, "maxRows": xlsx::MAX_ROWS, "maxColumns": xlsx::MAX_COLUMNS })
}

/// Excel 檔：回工作表名稱與第一張的表格（其他張切換時再用 files_sheet 讀）；讀不了就回 binary 並說明原因
async fn read_xlsx(target: &Path, OfficeFile { name, size, signature }: OfficeFile) -> Result<Value, String> {
    let unreadable = |note: &str| json!({ "kind": "binary", "name": name, "size": size, "extension": "xlsx", "note": note, "signature": signature });
    if size > MAX_OFFICE_BYTES {
        return Ok(unreadable("檔案太大，不預覽"));
    }
    let path = target.to_path_buf();
    let converted = tauri::async_runtime::spawn_blocking(move || {
        let bytes = std::fs::read(&path).map_err(|e| format!("無法讀取：{e}"))?;
        Ok::<_, String>((xlsx::sheet_names(&bytes)?, xlsx::sheet_view(&bytes, 0)?))
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(match converted {
        Ok((sheets, first)) => {
            let mut answer = sheet_json(first);
            answer["kind"] = json!("xlsx");
            answer["name"] = json!(name);
            answer["size"] = json!(size);
            answer["signature"] = json!(signature);
            answer["sheets"] = json!(sheets);
            answer["sheetIndex"] = json!(0);
            answer
        }
        Err(reason) => unreadable(&reason),
    })
}

/// Excel 檔的第 index 張工作表（照 files_read 回的 sheets 順序）：回 { html, rowCount, columnCount, isTruncated, … }
#[tauri::command]
pub async fn files_sheet(dir: String, path: String, index: usize) -> Result<Value, String> {
    let (_, target) = resolve(&dir, &path)?;
    if extension_of(&path) != "xlsx" {
        return Err("不是 Excel 檔".to_string());
    }
    let size = std::fs::metadata(&target).map_err(|e| e.to_string())?.len();
    if size > MAX_OFFICE_BYTES {
        return Err("檔案太大，不預覽".to_string());
    }
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = std::fs::read(&target).map_err(|e| format!("無法讀取：{e}"))?;
        Ok(sheet_json(xlsx::sheet_view(&bytes, index)?))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// Markdown 預覽用：專案裡相對路徑的圖片 → data URL。讀不到（找不到、跑出專案、不是圖片、太大）回 None，預覽就顯示替代文字。
/// 一份文件內嵌的圖片總量有上限，免得一份圖很多的文件把畫面資料撐到幾十 MB
fn markdown_image_loader(dir: &str) -> impl FnMut(&str) -> Option<String> + '_ {
    let mut remaining_bytes = MAX_MARKDOWN_IMAGES_TOTAL_BYTES;
    move |relative| {
        let mime = image_mime(relative)?;
        let (_, target) = resolve(dir, relative).ok()?;
        if std::fs::metadata(&target).ok()?.len() > MAX_MARKDOWN_IMAGE_BYTES.min(remaining_bytes) {
            return None;
        }
        let bytes = std::fs::read(&target).ok()?;
        remaining_bytes = remaining_bytes.saturating_sub(bytes.len() as u64);
        Some(format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
    }
}

/// 讀一個檔案給畫面顯示，回傳 { kind, name, size, … }：
/// - `kind: "text"`：lines（每行是 [文字, 顏色或 null, 樣式位元] 的片段）、language、lineCount、truncated、
///   highlightPending（大檔案先不上色，見 files_highlight）；
///   Markdown 檔另外附 html（已清理過，可安全放進頁面）
/// - `kind: "image"`：mime、data（base64）；`kind: "pdf"`：token（pa-pdf 協定用，見 pdf.rs）；`kind: "docx"`：html（已清理過，可安全放進頁面）；
///   `kind: "binary"`：size、extension（讀不了的 Word 檔也是它，note 說明原因）
/// palette：程式碼配色（dark、light、dracula，見 highlight::Palette）；known：上次拿到的簽章，檔案沒動就只回 { unchanged: true }
#[tauri::command]
pub async fn files_read(dir: String, path: String, palette: String, known: Option<String>) -> Result<Value, String> {
    let (_, target) = resolve(&dir, &path)?;
    let metadata = std::fs::metadata(&target).map_err(|e| e.to_string())?;
    if metadata.is_dir() {
        return Err("這是資料夾".to_string());
    }
    let size = metadata.len();
    let signature = signature_of(&metadata);
    if known.as_deref() == Some(signature.as_str()) {
        return Ok(json!({ "unchanged": true }));
    }
    let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    if let Some(mime) = image_mime(&name) {
        if size > MAX_IMAGE_BYTES {
            return Ok(json!({ "kind": "binary", "name": name, "size": size, "extension": extension_of(&name), "note": "圖片太大，不預覽", "signature": signature }));
        }
        let bytes = std::fs::read(&target).map_err(|e| format!("無法讀取：{e}"))?;
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        return Ok(json!({ "kind": "image", "name": name, "size": size, "mime": mime, "data": data, "signature": signature }));
    }
    if extension_of(&name) == "pdf" {
        if size > pdf::MAX_PDF_BYTES {
            return Ok(json!({ "kind": "binary", "name": name, "size": size, "extension": "pdf", "note": "PDF 太大，不預覽", "signature": signature }));
        }
        return Ok(json!({ "kind": "pdf", "name": name, "size": size, "token": pdf::register(&target), "signature": signature }));
    }
    // PowerPoint／Excel：請 Office 轉成 PDF 看，版面與原檔一樣；沒有 Office 或轉失敗，Excel 退回簡易表格，其他說明原因
    if office::is_office_previewable(&extension_of(&name)) {
        let source = target.clone();
        let signature_for_convert = signature.clone();
        let converted = tauri::async_runtime::spawn_blocking(move || office::to_pdf(&source, &signature_for_convert)).await.map_err(|e| e.to_string())?;
        match converted {
            Ok(pdf_path) if std::fs::metadata(&pdf_path).is_ok_and(|meta| meta.len() <= pdf::MAX_PDF_BYTES) => {
                return Ok(json!({ "kind": "pdf", "name": name, "size": size, "token": pdf::register(&pdf_path), "viaOffice": true, "signature": signature }));
            }
            Ok(_) => return Ok(json!({ "kind": "binary", "name": name, "size": size, "extension": extension_of(&name), "note": "轉成 PDF 後太大，不預覽", "signature": signature })),
            Err(reason) if extension_of(&name) != "xlsx" => {
                return Ok(json!({ "kind": "binary", "name": name, "size": size, "extension": extension_of(&name), "note": reason, "signature": signature }));
            }
            Err(_) => {}
        }
    }
    if extension_of(&name) == "xlsx" {
        return read_xlsx(&target, OfficeFile { name, size, signature }).await;
    }
    if extension_of(&name) == "docx" {
        return read_docx(&target, OfficeFile { name, size, signature }).await;
    }
    let (bytes, is_truncated) = read_text_bytes(&target)?;
    if !looks_like_text(&bytes) {
        return Ok(json!({ "kind": "binary", "name": name, "size": size, "extension": extension_of(&name), "signature": signature }));
    }
    let text = text_of(&bytes);
    let palette = highlight::Palette::from_name(&palette);
    let is_highlight_later = text.lines().count() > HIGHLIGHT_LATER_LINES;
    let (language, lines) = if is_highlight_later { highlight::without_colors(&text, &name) } else { highlight::highlight(&text, &name, palette) };
    let rendered: Vec<Value> = lines
        .iter()
        .map(|line| highlight::line_json(line))
        .collect();
    let is_markdown = matches!(extension_of(&name).as_str(), "md" | "markdown" | "mdx");
    let html = (is_markdown && !is_truncated && text.len() <= MAX_MARKDOWN_BYTES)
        .then(|| markdown::to_safe_html(&text, markdown::Rendering { palette, markdown_path: &path, load_image: &mut markdown_image_loader(&dir) }));
    Ok(json!({
        "kind": "text",
        "name": name,
        "size": size,
        "language": language,
        "lineCount": lines.len(),
        "truncated": is_truncated,
        "lines": rendered,
        "html": html,
        "signature": signature,
        // true：lines 還沒上色，前端接著呼叫 files_highlight 拿有顏色的版本
        "highlightPending": is_highlight_later && language != highlight::PLAIN_TEXT,
    }))
}

/// 簽章＝大小＋修改時間：前端帶上次的來，檔案沒動就只回 unchanged，不必重讀、重新上色
fn signature_of(metadata: &std::fs::Metadata) -> String {
    let modified = metadata.modified().ok().and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_millis());
    format!("{}-{modified}", metadata.len())
}

/// 讀文字檔的前 MAX_TEXT_BYTES 位元組；回傳（內容，是否被截斷）
fn read_text_bytes(target: &Path) -> Result<(Vec<u8>, bool), String> {
    let mut bytes = Vec::new();
    std::fs::File::open(target)
        .and_then(|file| file.take(MAX_TEXT_BYTES as u64 + 1).read_to_end(&mut bytes))
        .map_err(|e| format!("無法讀取：{e}"))?;
    let is_truncated = bytes.len() > MAX_TEXT_BYTES;
    bytes.truncate(MAX_TEXT_BYTES);
    Ok((bytes, is_truncated))
}

/// Markdown 預覽畫 ```mermaid 區塊用的 mermaid（MIT，3 MB 多）；前端遇到 mermaid 區塊才第一次要，不是每個視窗啟動都載
#[tauri::command]
pub async fn files_mermaid_source() -> &'static str {
    include_str!("../vendor/mermaid/mermaid.min.js")
}

/// files_read 回了 highlightPending 的大檔案：上色後的 lines（格式同 files_read）。
/// signature 是 files_read 給的；檔案在這之間改過就回 { stale: true }（前端會重新讀檔）。上色要幾百毫秒，放到 blocking 執行緒
#[tauri::command]
pub async fn files_highlight(dir: String, path: String, palette: String, signature: String) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let (_, target) = resolve(&dir, &path)?;
        let metadata = std::fs::metadata(&target).map_err(|e| e.to_string())?;
        if signature_of(&metadata) != signature {
            return Ok(json!({ "stale": true }));
        }
        let name = target.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let (bytes, _) = read_text_bytes(&target)?;
        let (_, lines) = highlight::highlight(&text_of(&bytes), &name, highlight::Palette::from_name(&palette));
        Ok(json!({ "lines": lines.iter().map(|line| highlight::line_json(line)).collect::<Vec<Value>>() }))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 路徑的相似度：檔名完全一樣＞檔名開頭＞檔名包含＞路徑包含＞依序出現的子序列；沒對上回 None。分數越小越前面
fn rank_of(path: &str, needle: &str) -> Option<(u8, usize)> {
    let lowered = path.to_lowercase();
    let file_name = lowered.rsplit('/').next().unwrap_or(&lowered);
    let tier = if file_name == needle {
        0
    } else if file_name.starts_with(needle) {
        1
    } else if file_name.contains(needle) {
        2
    } else if lowered.contains(needle) {
        3
    } else {
        // 子序列：需要的字元依序出現就算（輸入 gsx 找到 git-style.js）
        let mut chars = needle.chars();
        let mut wanted = chars.next();
        for ch in file_name.chars() {
            if Some(ch) == wanted {
                wanted = chars.next();
            }
        }
        if wanted.is_some() {
            return None;
        }
        4
    };
    Some((tier, path.len()))
}

/// 多個字（空白分開，像 VS Code 的「router m708」）：每個字都要對上這個路徑，分數是各字的分數加總
fn rank_of_words(path: &str, words: &[String]) -> Option<(u8, usize)> {
    let tiers = words.iter().map(|word| rank_of(path, word).map(|(tier, _)| tier)).collect::<Option<Vec<u8>>>()?;
    Some((tiers.iter().sum(), path.len()))
}

/// 依檔名搜尋：同分時路徑短的在前，最多 limit 筆
fn rank_paths(paths: &[String], query: &str, limit: usize) -> Vec<String> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    if words.is_empty() {
        return Vec::new();
    }
    let mut ranked: Vec<((u8, usize), &String)> = paths.iter().filter_map(|path| rank_of_words(path, &words).map(|rank| (rank, path))).collect();
    ranked.sort();
    ranked.into_iter().take(limit).map(|(_, path)| path.clone()).collect()
}

/// 資料夾裡的所有檔案（相對路徑）：git 專案用 git 列（追蹤的＋沒被忽略的未追蹤檔），不是 git 專案就自己走訪
fn all_files(dir: &str, root: &Path) -> Vec<String> {
    if let Ok(output) = run_git(Path::new(dir), &["ls-files", "-z", "--cached", "--others", "--exclude-standard"]) {
        if output.code == Some(0) {
            return String::from_utf8_lossy(&output.stdout).split('\0').filter(|path| !path.is_empty()).map(str::to_string).collect();
        }
    }
    let mut found = Vec::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(folder) = pending.pop() {
        let Ok(read) = std::fs::read_dir(&folder) else { continue };
        for entry in read.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            let path = entry.path();
            if name == ".git" || name == "node_modules" || name == "target" {
                continue;
            }
            match entry.file_type() {
                Ok(kind) if kind.is_dir() => pending.push(path),
                Ok(kind) if kind.is_file() => {
                    if let Ok(relative) = path.strip_prefix(root) {
                        found.push(relative.to_string_lossy().replace('\\', "/"));
                    }
                }
                _ => {}
            }
            if found.len() >= MAX_WALKED_FILES {
                return found;
            }
        }
    }
    found
}

/// 依檔名搜尋整個資料夾，回傳相對路徑清單（最多 MAX_SEARCH_RESULTS 筆）；被 .gitignore 忽略的檔案不搜
#[tauri::command]
pub async fn files_search(dir: String, query: String) -> Result<Vec<String>, String> {
    let (root, _) = resolve(&dir, "")?;
    Ok(rank_paths(&all_files(&dir, &root), &query, MAX_SEARCH_RESULTS))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("pa-files-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn git(dir: &Path, args: &[&str]) {
        assert!(git_command(dir).args(args).status().unwrap().success());
    }

    fn block_on<T>(future: impl std::future::Future<Output = T>) -> T {
        tauri::async_runtime::block_on(future)
    }

    #[test]
    fn listing_many_skips_unchanged_folders_and_marks_ignored_entries() {
        let folder = temp_folder("many");
        git(&folder, &["init", "-q"]);
        std::fs::create_dir_all(folder.join("src")).unwrap();
        std::fs::write(folder.join(".gitignore"), "*.log\n").unwrap();
        std::fs::write(folder.join("src/a.rs"), "a").unwrap();
        std::fs::write(folder.join("src/debug.log"), "x").unwrap();
        let dir = folder.to_string_lossy().into_owned();
        let paths = vec![String::new(), "src".to_string()];
        let first = block_on(files_list_many(dir.clone(), paths.clone(), Default::default())).unwrap();
        let signature_of = |path: &str| first["listings"][path]["signature"].as_str().unwrap().to_string();
        let src_entries = first["listings"]["src"]["entries"].as_array().unwrap();
        assert!(src_entries.iter().any(|entry| entry["name"] == "debug.log" && entry["isIgnored"] == true), "被 .gitignore 忽略的要標出來");
        assert!(src_entries.iter().any(|entry| entry["name"] == "a.rs" && entry["isIgnored"] == false));
        // 簽章跟單獨列一層的一樣
        assert_eq!(block_on(files_list(dir.clone(), "src".to_string())).unwrap()["signature"], first["listings"]["src"]["signature"]);

        // 都沒變：兩個都只回 unchanged
        let known: std::collections::HashMap<String, String> = paths.iter().map(|path| (path.clone(), signature_of(path))).collect();
        let same = block_on(files_list_many(dir.clone(), paths.clone(), known.clone())).unwrap();
        assert_eq!(same["listings"][""]["unchanged"], true);
        assert_eq!(same["listings"]["src"]["unchanged"], true);

        // 只改檔案內容（agent 一直在寫檔）：清單看起來沒變，一樣只回 unchanged
        std::fs::write(folder.join("src/a.rs"), "a much longer file now").unwrap();
        let edited = block_on(files_list_many(dir.clone(), paths.clone(), known.clone())).unwrap();
        assert_eq!(edited["listings"]["src"]["unchanged"], true);

        // 子資料夾自己的 .gitignore 改了：那一層的灰色標記會變，要回新內容
        std::fs::write(folder.join("src/.gitignore"), "a.rs\n").unwrap();
        let with_rules = block_on(files_list_many(dir.clone(), paths.clone(), known.clone())).unwrap();
        let known_rules = with_rules["listings"]["src"]["signature"].as_str().unwrap().to_string();
        std::fs::write(folder.join("src/.gitignore"), "a.rs\n*.tmp\n").unwrap();
        let rules_edited = block_on(files_list_many(dir.clone(), vec!["src".to_string()], [("src".to_string(), known_rules)].into())).unwrap();
        assert!(rules_edited["listings"]["src"]["entries"].as_array().unwrap().iter().any(|entry| entry["name"] == "a.rs" && entry["isIgnored"] == true));
        std::fs::remove_file(folder.join("src/.gitignore")).unwrap();

        // src 多一個檔案：只有 src 回新內容
        std::fs::write(folder.join("src/b.rs"), "b").unwrap();
        let changed = block_on(files_list_many(dir.clone(), paths, known)).unwrap();
        assert_eq!(changed["listings"][""]["unchanged"], true);
        assert!(changed["listings"]["src"]["entries"].as_array().unwrap().iter().any(|entry| entry["name"] == "b.rs"));

        // 資料夾不見了：回 error，不影響其他
        let gone = block_on(files_list_many(dir, vec!["missing".to_string()], Default::default())).unwrap();
        assert!(gone["listings"]["missing"]["error"].is_string());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn detects_text_and_binary() {
        assert!(looks_like_text("你好 hello\n".as_bytes()));
        assert!(looks_like_text(b""));
        assert!(!looks_like_text(&[0x89, b'P', b'N', b'G', 0, 1, 2]));
        // 結尾被截斷的多位元組字元（「你」的前兩個位元組）不算二進位
        assert!(looks_like_text(&"你".as_bytes()[..2]));
        // 中間夾著不合法的位元組才是二進位
        assert!(!looks_like_text(&[b'a', 0xff, 0xfe, b'b']));
    }

    #[test]
    fn truncated_utf8_loses_only_the_broken_character() {
        assert_eq!(text_of(&"ab你".as_bytes()[..4]), "ab");
        assert_eq!(text_of("ab你".as_bytes()), "ab你");
    }

    #[test]
    fn ranks_filenames_before_paths_before_subsequences() {
        let paths: Vec<String> = ["src/git-style.js", "src/git.js", "docs/gitignore-notes.md", "src/main.rs", "a/b/g/s/x.js"].iter().map(|s| s.to_string()).collect();
        // 檔名開頭是 git 的在前（短路徑優先），再來是檔名包含
        assert_eq!(rank_paths(&paths, "git", 10)[..3], ["src/git.js", "src/git-style.js", "docs/gitignore-notes.md"]);
        assert_eq!(rank_paths(&paths, "main.rs", 10), ["src/main.rs"]);
        // 依序出現的子序列：gsx 找到 git-style.js（g…s…x：不對，沒有 x）→ 改用 gsj
        assert!(rank_paths(&paths, "gsj", 10).contains(&"src/git-style.js".to_string()));
        assert!(rank_paths(&paths, "zzz", 10).is_empty());
        assert!(rank_paths(&paths, "  ", 10).is_empty());
        assert_eq!(rank_paths(&paths, "git", 1).len(), 1);
    }

    #[test]
    fn every_space_separated_word_must_match_somewhere_in_the_path() {
        let paths: Vec<String> = ["apps/M708/src/router.tsx", "apps/M900/src/router.tsx", "packages/m708/useKB.test.ts"].iter().map(|s| s.to_string()).collect();
        // router 對檔名、m708 對資料夾；M900 那個 m708 對不上，要被排除
        assert_eq!(rank_paths(&paths, "router m708", 10), ["apps/M708/src/router.tsx"]);
        assert_eq!(rank_paths(&paths, "  m708   router ", 10), ["apps/M708/src/router.tsx"]);
        assert!(rank_paths(&paths, "router zzz", 10).is_empty());
    }

    #[test]
    fn rejects_paths_outside_the_folder() {
        let folder = temp_folder("escape");
        std::fs::write(folder.join("a.txt"), "x").unwrap();
        let dir = folder.to_string_lossy().to_string();
        assert!(block_on(files_read(dir.clone(), "../secret".into(), "dark".into(), None)).is_err());
        assert!(block_on(files_list(dir.clone(), "/etc".into())).is_err());
        assert!(block_on(files_read(dir.clone(), "a.txt".into(), "dark".into(), None)).is_ok());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn lists_folders_first_hides_dot_git_and_marks_ignored() {
        let folder = temp_folder("list");
        git(&folder, &["init", "-q"]);
        std::fs::create_dir_all(folder.join("src")).unwrap();
        std::fs::create_dir_all(folder.join("dist-windows")).unwrap();
        std::fs::create_dir_all(folder.join("Zeta")).unwrap();
        std::fs::write(folder.join(".gitignore"), "dist-windows/\n*.log\n").unwrap();
        std::fs::write(folder.join("b.rs"), "fn b() {}\n").unwrap();
        std::fs::write(folder.join("A.md"), "# a\n").unwrap();
        std::fs::write(folder.join("debug.log"), "x").unwrap();
        std::fs::write(folder.join("dist-windows/app.exe"), "x").unwrap();
        let dir = folder.to_string_lossy().to_string();

        let root = block_on(files_list(dir.clone(), String::new())).unwrap();
        let names: Vec<&str> = root["entries"].as_array().unwrap().iter().map(|e| e["name"].as_str().unwrap()).collect();
        // 資料夾在前（dist-windows、src、Zeta，不分大小寫），再來檔案；.git 不列出
        assert_eq!(names, vec!["dist-windows", "src", "Zeta", ".gitignore", "A.md", "b.rs", "debug.log"]);
        let ignored: Vec<&str> = root["entries"].as_array().unwrap().iter().filter(|e| e["isIgnored"] == true).map(|e| e["name"].as_str().unwrap()).collect();
        assert_eq!(ignored, vec!["dist-windows", "debug.log"]);

        // 被忽略的資料夾裡面的東西也是被忽略的
        let inner = block_on(files_list(dir.clone(), "dist-windows".into())).unwrap();
        assert_eq!(inner["entries"][0]["isIgnored"], true);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn reads_text_with_highlight_markdown_images_and_binary() {
        let folder = temp_folder("read");
        std::fs::write(folder.join("main.rs"), "fn main() {}\n").unwrap();
        std::fs::write(folder.join("README.md"), "# 標題\n\n<script>x</script>\n").unwrap();
        std::fs::write(folder.join("pic.png"), [0x89, b'P', b'N', b'G']).unwrap();
        std::fs::write(folder.join("data.bin"), [1u8, 0, 2, 0, 3]).unwrap();
        let dir = folder.to_string_lossy().to_string();

        let code = block_on(files_read(dir.clone(), "main.rs".into(), "dark".into(), None)).unwrap();
        assert_eq!((code["kind"].clone(), code["language"].clone(), code["lineCount"].clone()), ("text".into(), "Rust".into(), 1.into()));
        assert!(code["html"].is_null());
        // 檔案沒動：帶上次的簽章就只回 unchanged
        let signature = code["signature"].as_str().unwrap().to_string();
        assert_eq!(block_on(files_read(dir.clone(), "main.rs".into(), "dark".into(), Some(signature))).unwrap(), json!({ "unchanged": true }));

        let markdown = block_on(files_read(dir.clone(), "README.md".into(), "dark".into(), None)).unwrap();
        let html = markdown["html"].as_str().unwrap();
        assert!(html.contains("<h1 id=\"md-標題\">標題</h1>") && !html.contains("<script"));

        let image = block_on(files_read(dir.clone(), "pic.png".into(), "dark".into(), None)).unwrap();
        assert_eq!((image["kind"].clone(), image["mime"].clone()), ("image".into(), "image/png".into()));
        assert_eq!(image["data"], "iVBORw==");

        let binary = block_on(files_read(dir.clone(), "data.bin".into(), "dark".into(), None)).unwrap();
        assert_eq!((binary["kind"].clone(), binary["extension"].clone()), ("binary".into(), "bin".into()));
        assert!(block_on(files_read(dir, "".into(), "dark".into(), None)).is_err());
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn reads_word_files_as_html_and_explains_unreadable_ones() {
        let folder = temp_folder("docx");
        std::fs::write(folder.join("broken.docx"), "not a zip").unwrap();
        let dir = folder.to_string_lossy().to_string();
        let broken = block_on(files_read(dir.clone(), "broken.docx".into(), "dark".into(), None)).unwrap();
        assert_eq!((broken["kind"].clone(), broken["extension"].clone()), ("binary".into(), "docx".into()));
        assert!(broken["note"].as_str().unwrap().contains("不是有效的 .docx"));

        let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        writer.start_file("word/document.xml", zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored)).unwrap();
        writer
            .write_all("<w:document xmlns:w=\"http://schemas.openxmlformats.org/wordprocessingml/2006/main\"><w:body><w:p><w:r><w:t>你好</w:t></w:r></w:p></w:body></w:document>".as_bytes())
            .unwrap();
        std::fs::write(folder.join("ok.docx"), writer.finish().unwrap().into_inner()).unwrap();
        std::fs::write(folder.join("broken.xlsx"), "not a zip").unwrap();
        let broken_sheet = block_on(files_read(dir.clone(), "broken.xlsx".into(), "dark".into(), None)).unwrap();
        assert_eq!((broken_sheet["kind"].clone(), broken_sheet["extension"].clone()), ("binary".into(), "xlsx".into()));
        assert!(block_on(files_sheet(dir.clone(), "ok.docx".into(), 0)).is_err());
        let ok = block_on(files_read(dir, "ok.docx".into(), "dark".into(), None)).unwrap();
        assert_eq!((ok["kind"].clone(), ok["html"].clone()), ("docx".into(), "<p>你好</p>".into()));
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn only_entries_inside_the_folder_can_be_deleted() {
        let folder = temp_folder("delete");
        std::fs::create_dir_all(folder.join("sub")).unwrap();
        std::fs::create_dir_all(folder.join(".git")).unwrap();
        std::fs::write(folder.join("sub/a.txt"), "x").unwrap();
        let dir = folder.to_string_lossy().to_string();
        let canonical = std::fs::canonicalize(&folder).unwrap();
        assert_eq!(deletable_path(&dir, "sub/a.txt").unwrap(), canonical.join("sub").join("a.txt"));
        assert_eq!(deletable_path(&dir, "sub").unwrap(), canonical.join("sub"));
        // 不能刪專案資料夾本身、.git、資料夾外的、不存在的
        for bad in ["", "..", "../x", "/etc/passwd", "sub/../..", ".git", "sub/missing.txt"] {
            assert!(deletable_path(&dir, bad).is_err(), "{bad} 不該能刪");
        }
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn large_text_is_truncated() {
        let folder = temp_folder("large");
        std::fs::write(folder.join("big.txt"), "x".repeat(MAX_TEXT_BYTES + 500)).unwrap();
        let dir = folder.to_string_lossy().to_string();
        let result = block_on(files_read(dir, "big.txt".into(), "dark".into(), None)).unwrap();
        assert_eq!(result["truncated"], true);
        assert_eq!(result["size"], (MAX_TEXT_BYTES + 500) as u64);
        let _ = std::fs::remove_dir_all(&folder);
    }

    #[test]
    fn search_skips_ignored_files_in_a_git_repo() {
        let folder = temp_folder("search");
        git(&folder, &["init", "-q"]);
        std::fs::create_dir_all(folder.join("src")).unwrap();
        std::fs::create_dir_all(folder.join("node_modules")).unwrap();
        std::fs::write(folder.join(".gitignore"), "node_modules/\n").unwrap();
        std::fs::write(folder.join("src/app.ts"), "x").unwrap();
        std::fs::write(folder.join("node_modules/app.js"), "x").unwrap();
        let dir = folder.to_string_lossy().to_string();
        let found = block_on(files_search(dir, "app".into())).unwrap();
        assert_eq!(found, vec!["src/app.ts"]);
        let _ = std::fs::remove_dir_all(&folder);
    }
}
