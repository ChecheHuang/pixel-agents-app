//! Claude 用 answer-me-with-html skill 產生的 HTML 頁面：列出與讀取，給「頁面」檢視顯示。
//! 頁面寫在 `<app 資料夾>/answer-me-with-html/pages`（claude-settings.json 的 env 把 AM_HOME 指到這裡，見 main.rs），
//! 所以只認這個資料夾裡的 .html，其他路徑一律拒絕。

//! 頁面是在哪個專案資料夾產生的：記在 `pages/.projects/<頁面檔名>.txt`（不寫進 HTML，分享、下載時不會帶出本機路徑）。
//! 新頁面由 skill（am.mjs 的 recordProject）產生時寫；以前的頁面由 pages_find_projects 到 Claude Code 的對話紀錄裡找。

use serde_json::{json, Value};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// skill 的資料夾名稱（AM_HOME 指到 <app 資料夾>/這個名字）
pub const AM_HOME_DIR: &str = "answer-me-with-html";
const PAGES_DIR: &str = "pages";
/// 清單最多列幾個（最新的在前面）
const MAX_LISTED: usize = 50;
const MAX_PAGE_BYTES: u64 = 8 * 1024 * 1024;
/// 從檔案開頭找 <title> 的範圍
const TITLE_SCAN_BYTES: usize = 8192;
/// 頁面的專案資料夾記錄放在 pages 底下的這個資料夾（跟 am.mjs 的 recordProject 一致）
const PROJECTS_DIR: &str = ".projects";
/// 對話紀錄裡找不到的頁面，產生超過這麼久才記成「不知道」：剛產生的頁面，Claude 可能還沒把那一段寫進紀錄
const UNKNOWN_AFTER: Duration = Duration::from_secs(10 * 60);

pub fn am_home(app_dir: &Path) -> PathBuf {
    app_dir.join(AM_HOME_DIR)
}

fn pages_root() -> Result<PathBuf, String> {
    crate::platform::app_dir()
        .map(|dir| am_home(&dir).join(PAGES_DIR))
        .ok_or_else(|| "找不到小程式資料夾".to_string())
}

/// 從 HTML 開頭抓 <title>；沒有就回空字串
fn title_of(html: &str) -> String {
    let head: String = html.chars().take(TITLE_SCAN_BYTES).collect();
    let lower = head.to_ascii_lowercase();
    let Some(start) = lower.find("<title").and_then(|at| lower[at..].find('>').map(|end| at + end + 1)) else {
        return String::new();
    };
    let Some(end) = lower[start..].find("</title>") else {
        return String::new();
    };
    head[start..start + end].trim().to_string()
}

/// path 必須是 root 底下的 .html；回傳正規化後的路徑。擋掉「..」與繞出去的符號連結
fn resolve_page(root: &Path, path: &str) -> Result<PathBuf, String> {
    let root = root.canonicalize().map_err(|_| "還沒有任何頁面".to_string())?;
    let page = Path::new(path).canonicalize().map_err(|_| "找不到這個頁面".to_string())?;
    let is_html = page.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("html"));
    if !page.starts_with(&root) || !is_html {
        return Err("只能開 Claude 在小程式裡產生的頁面".to_string());
    }
    Ok(page)
}

/// 給分享頁面（tunnels.rs）用：確認 path 是小程式產生的頁面，回傳正規化後的路徑
pub fn resolve(path: &str) -> Result<PathBuf, String> {
    resolve_page(&pages_root()?, path)
}

fn modified_ms(path: &Path) -> u64 {
    std::fs::metadata(path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |elapsed| elapsed.as_millis() as u64)
}

/// 讀檔案開頭一小段（找 <title> 用）；讀不到回空字串。截在 UTF-8 字元邊界，不會因為切斷中文而變成亂碼
fn read_head(path: &Path) -> String {
    use std::io::Read;
    let mut buffer = Vec::with_capacity(TITLE_SCAN_BYTES);
    let _ = std::fs::File::open(path).and_then(|file| file.take(TITLE_SCAN_BYTES as u64).read_to_end(&mut buffer));
    String::from_utf8_lossy(&buffer).into_owned()
}

fn list_pages(root: &Path) -> Vec<Value> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    // 先只看修改時間排序、取最新的幾個，再讀它們的標題：資料夾裡頁面多時不用每個都打開
    let mut recent: Vec<(u64, std::path::PathBuf)> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("html")))
        .map(|path| (modified_ms(&path), path))
        .collect();
    recent.sort_by(|a, b| b.0.cmp(&a.0));
    recent
        .into_iter()
        .take(MAX_LISTED)
        .map(|(modified, path)| {
            // 只讀開頭找 <title>：頁面動輒上百 KB
            let html = read_head(&path);
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let title = Some(title_of(&html)).filter(|t| !t.is_empty()).unwrap_or_else(|| name.clone());
            let project = read_project(root, &name);
            json!({
                "path": path.to_string_lossy(),
                "name": name,
                "title": title,
                "modified": modified,
                "project": project.as_deref().filter(|p| !p.is_empty()),
                "isProjectChecked": project.is_some(),
            })
        })
        .collect()
}

fn project_record(root: &Path, page_name: &str) -> PathBuf {
    root.join(PROJECTS_DIR).join(format!("{page_name}.txt"))
}

/// 頁面的專案資料夾：None＝還沒查過；Some("")＝查過但不知道
fn read_project(root: &Path, page_name: &str) -> Option<String> {
    std::fs::read_to_string(project_record(root, page_name)).ok().map(|text| text.trim().to_string())
}

/// 對話紀錄裡某一行提到頁面的時間與當時的工作資料夾
#[derive(Clone, Debug, PartialEq)]
struct Mention {
    timestamp: String,
    cwd: String,
}

/// 一行對話紀錄提到了哪幾個頁面（names 的索引）與這行的時間、工作資料夾；先用字串比對篩掉，提到了才解析 JSON
fn mentions_in_line(line: &str, names: &[String]) -> Vec<(usize, Mention)> {
    let hits: Vec<usize> = names.iter().enumerate().filter(|(_, name)| line.contains(name.as_str())).map(|(index, _)| index).collect();
    if hits.is_empty() {
        return Vec::new();
    }
    let Ok(entry) = serde_json::from_str::<Value>(line) else {
        return Vec::new();
    };
    let (Some(timestamp), Some(cwd)) = (entry["timestamp"].as_str(), entry["cwd"].as_str()) else {
        return Vec::new();
    };
    hits.into_iter().map(|index| (index, Mention { timestamp: timestamp.to_string(), cwd: cwd.to_string() })).collect()
}

/// 每個頁面最早被提到的那一行：產生頁面時 am 會印出它的路徑，之後別的 session 列清單、開來看都比它晚
fn earliest_mentions(lines: impl Iterator<Item = String>, names: &[String]) -> HashMap<usize, Mention> {
    lines.flat_map(|line| mentions_in_line(&line, names)).fold(HashMap::new(), |mut earliest, (index, mention)| {
        let is_earlier = earliest.get(&index).is_none_or(|known: &Mention| mention.timestamp < known.timestamp);
        if is_earlier {
            earliest.insert(index, mention);
        }
        earliest
    })
}

/// ~/.claude/projects/<專案>/*.jsonl 裡最後修改時間不早於 since_ms 的（更早的紀錄不可能提到之後才產生的頁面）
fn transcripts_since(projects: &Path, since_ms: u64) -> Vec<PathBuf> {
    let Ok(folders) = std::fs::read_dir(projects) else {
        return Vec::new();
    };
    folders
        .filter_map(Result::ok)
        .filter_map(|folder| std::fs::read_dir(folder.path()).ok())
        .flatten()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext == "jsonl") && modified_ms(path) >= since_ms)
        .collect()
}

fn lines_of(path: &Path) -> impl Iterator<Item = String> {
    std::fs::File::open(path).into_iter().flat_map(|file| BufReader::new(file).lines().map_while(Result::ok))
}

/// 還沒記錄專案資料夾的頁面，到對話紀錄裡找是哪個專案產生的並記下來；回傳這次記了幾個
fn find_and_record(root: &Path, projects: &Path, now_ms: u64) -> usize {
    let Ok(entries) = std::fs::read_dir(root) else {
        return 0;
    };
    let unchecked: Vec<(String, u64)> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("html")))
        .filter_map(|path| Some((path.file_name()?.to_string_lossy().into_owned(), modified_ms(&path))))
        .filter(|(name, _)| read_project(root, name).is_none())
        .collect();
    let Some(since_ms) = unchecked.iter().map(|(_, modified)| *modified).min() else {
        return 0;
    };
    let names: Vec<String> = unchecked.iter().map(|(name, _)| name.clone()).collect();
    let lines = transcripts_since(projects, since_ms).into_iter().flat_map(|path| lines_of(&path));
    let found = earliest_mentions(lines, &names);
    let is_old = |modified: u64| now_ms.saturating_sub(modified) > UNKNOWN_AFTER.as_millis() as u64;
    let _ = std::fs::create_dir_all(root.join(PROJECTS_DIR));
    unchecked
        .iter()
        .enumerate()
        .filter_map(|(index, (name, modified))| match found.get(&index) {
            Some(mention) => Some((name, mention.cwd.as_str())),
            None if is_old(*modified) => Some((name, "")),
            None => None,
        })
        .filter(|(name, cwd)| std::fs::write(project_record(root, name), cwd).is_ok())
        .count()
}

/// 「☰ 全部頁面」看到還沒記錄專案資料夾的頁面時呼叫：到 Claude Code 的對話紀錄裡找（紀錄可能有好幾百 MB，在背景執行緒跑）
#[tauri::command]
pub async fn pages_find_projects() -> Result<usize, String> {
    let root = pages_root()?;
    let projects = crate::chats::projects_dir().ok_or_else(|| "找不到 Claude Code 的對話紀錄資料夾".to_string())?;
    let now_ms = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_millis() as u64);
    tauri::async_runtime::spawn_blocking(move || find_and_record(&root, &projects, now_ms)).await.map_err(|e| e.to_string())
}

/// 監看頁面資料夾：有檔案新增、被改、被刪，等安靜下來後通知主畫面（page-view.js 的 __paPagesChanged）馬上重讀，
/// 不必每 2 秒列一次資料夾。監看建立失敗就算了，前端還有一個很慢的輪詢當保底
pub fn start_watch(app: tauri::AppHandle) {
    use notify::{recommended_watcher, RecursiveMode, Watcher};
    use tauri::Manager;
    const QUIET_PERIOD: std::time::Duration = std::time::Duration::from_millis(300);

    let Ok(root) = pages_root() else {
        return;
    };
    if std::fs::create_dir_all(&root).is_err() {
        return;
    }
    let (sender, receiver) = std::sync::mpsc::channel::<()>();
    let Ok(mut watcher) = recommended_watcher(move |event: notify::Result<notify::Event>| {
        if event.is_ok() {
            let _ = sender.send(());
        }
    }) else {
        return;
    };
    if watcher.watch(&root, RecursiveMode::NonRecursive).is_err() {
        return;
    }
    std::thread::spawn(move || {
        // watcher 要活著才會繼續監看，所以搬進這條執行緒
        let _watcher = watcher;
        while receiver.recv().is_ok() {
            while receiver.recv_timeout(QUIET_PERIOD).is_ok() {}
            if let Some(main) = app.get_webview(crate::MAIN_WINDOW) {
                let _ = main.eval("window.__paPagesChanged?.()");
            }
        }
    });
}

/// 最近產生的頁面（最新的在前面）；資料夾還不存在就回空清單。async：讀檔不佔主執行緒（同步的 command 會在主執行緒跑，畫面會卡一下）
#[tauri::command]
pub async fn pages_list() -> Result<Vec<Value>, String> {
    Ok(list_pages(&pages_root()?))
}

/// 讀一個頁面。known 是上次拿到的簽章：檔案沒變就只回 unchanged，前端每隔幾秒問一次也不花什麼
#[tauri::command]
pub async fn page_read(path: String, known: Option<String>) -> Result<Value, String> {
    let page = resolve_page(&pages_root()?, &path)?;
    let size = std::fs::metadata(&page).map_err(|e| e.to_string())?.len();
    if size > MAX_PAGE_BYTES {
        return Err(format!("頁面太大（{} MB），不顯示", size / 1024 / 1024));
    }
    let signature = format!("{size}-{}", modified_ms(&page));
    if known.as_deref() == Some(signature.as_str()) {
        return Ok(json!({ "unchanged": true }));
    }
    let html = std::fs::read_to_string(&page).map_err(|e| e.to_string())?;
    let title = title_of(&html);
    Ok(json!({ "signature": signature, "title": title, "html": html }))
}

/// 把 PNG（請求的原始 bytes）放進系統剪貼簿。頁面裡按「複製成圖片」後由外層呼叫；
/// 用原生剪貼簿，不受網頁「文件要有焦點、要有使用者操作」的限制（點在 iframe 裡，外層頁面沒有焦點）
#[tauri::command]
pub fn copy_image_to_clipboard(request: tauri::ipc::Request<'_>) -> Result<(), String> {
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err("沒有收到圖片資料".into());
    };
    if bytes.len() > MAX_DOWNLOAD_BYTES {
        return Err("圖片太大".into());
    }
    let rgba = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
        .map_err(|e| format!("不是有效的 PNG：{e}"))?
        .to_rgba8();
    let (width, height) = rgba.dimensions();
    arboard::Clipboard::new()
        .and_then(|mut clipboard| {
            clipboard.set_image(arboard::ImageData { width: width as usize, height: height as usize, bytes: std::borrow::Cow::Owned(rgba.into_raw()) })
        })
        .map_err(|e| format!("無法寫入剪貼簿：{e}"))
}

/// 頁面內框選截圖用的 html-to-image（MIT）；頁面面板啟動時向這裡要一次，放進每個頁面的 iframe 裡
#[tauri::command]
pub fn html_to_image_source() -> &'static str {
    include_str!("vendor/html-to-image.min.js")
}

/// 頁面「下載」的檔案最大多少（base64 解開後）
const MAX_DOWNLOAD_BYTES: usize = 64 * 1024 * 1024;
const DEFAULT_DOWNLOAD_NAME: &str = "download";

/// 頁面給的檔名只取最後一段、換掉檔案系統不能用的字元；空的就用預設名稱
fn safe_file_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = last
        .chars()
        .map(|c| if c.is_control() || "<>:\"|?*".contains(c) { '_' } else { c })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() {
        DEFAULT_DOWNLOAD_NAME.to_string()
    } else {
        trimmed.to_string()
    }
}

/// 頁面裡的「下載 HTML／下載 PNG」：頁面在沙箱 iframe 裡不能自己下載，改由外層送來內容（base64），
/// 這裡叫出「另存新檔」視窗讓使用者選位置再寫入。取消回 None，成功回存檔路徑
#[tauri::command]
pub async fn save_page_download(name: String, data: String) -> Result<Option<String>, String> {
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| format!("內容不是有效的 base64：{e}"))?;
    if bytes.len() > MAX_DOWNLOAD_BYTES {
        return Err(format!("檔案太大（{} MB），不儲存", bytes.len() / 1024 / 1024));
    }
    let picked = rfd::AsyncFileDialog::new().set_title("儲存檔案").set_file_name(safe_file_name(&name)).save_file().await;
    let Some(file) = picked else {
        return Ok(None);
    };
    std::fs::write(file.path(), bytes).map_err(|e| format!("儲存失敗：{e}"))?;
    Ok(Some(file.path().to_string_lossy().into_owned()))
}

/// 右鍵「刪除」：移到資源回收筒（刪錯了還拿得回來）；只動頁面資料夾裡的 .html
#[tauri::command]
pub fn page_delete(path: String) -> Result<(), String> {
    let root = pages_root()?;
    let page = resolve_page(&root, &path)?;
    trash::delete(&page).map_err(|e| format!("移到資源回收筒失敗：{e}"))?;
    // 專案資料夾的記錄跟著刪（只是小檔案，不必進回收筒；刪不掉也不影響）
    if let Some(name) = page.file_name() {
        let _ = std::fs::remove_file(project_record(&root, &name.to_string_lossy()));
    }
    Ok(())
}

/// 右鍵「在資料夾中顯示」：開檔案總管（Mac 是 Finder）並選到這個檔案
#[tauri::command]
pub fn page_reveal(path: String) -> Result<(), String> {
    reveal_in_folder(&resolve_page(&pages_root()?, &path)?)
}

/// 開檔案總管（Mac 是 Finder）並選到這個檔案
pub(crate) fn reveal_in_folder(page: &Path) -> Result<(), String> {
    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt;
        let mut command = std::process::Command::new("explorer");
        // explorer 的 /select 要整段寫在同一個參數裡，路徑也要用反斜線（canonicalize 會帶 \? 前綴，拿掉）
        command.raw_arg(format!("/select,\"{}\"", page.to_string_lossy().trim_start_matches(r"\\?\")));
        command
    };
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut command = std::process::Command::new("open");
        command.arg("-R").arg(page);
        command
    };
    #[cfg(all(not(windows), not(target_os = "macos")))]
    let mut command = {
        let mut command = std::process::Command::new("xdg-open");
        command.arg(page.parent().unwrap_or(page));
        command
    };
    command.spawn().map(|_| ()).map_err(|e| format!("無法開啟：{e}"))
}

/// 用預設瀏覽器開這個頁面（頁面在沙箱裡不能列印成 PDF，請瀏覽器代勞）；只開頁面資料夾裡的 .html
#[tauri::command]
pub fn page_open_external(path: String) -> Result<(), String> {
    resolve_page(&pages_root()?, &path)?;
    // 用呼叫端給的原路徑（canonicalize 後的 Windows 路徑帶 \? 前綴，系統開啟指令不一定認得）
    crate::git::open_url(&path)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("pa-pages-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        root
    }

    #[test]
    fn download_name_is_sanitized() {
        assert_eq!(safe_file_name("報告.html"), "報告.html");
        assert_eq!(safe_file_name("..\\..\\evil/../a:b?.png"), "a_b_.png");
        assert_eq!(safe_file_name("  "), "download");
        assert_eq!(safe_file_name("..."), "download");
        assert_eq!(safe_file_name("C:\\Users\\x\\y.html"), "y.html");
    }

    #[test]
    fn title_is_read_from_head() {
        assert_eq!(title_of("<html><head><TITLE> 測試 頁面 </TITLE></head>"), "測試 頁面");
        assert_eq!(title_of("<html><head><title lang=\"zh\">A</title>"), "A");
    }

    #[test]
    fn title_missing_is_empty() {
        assert_eq!(title_of("<p>沒有標題</p>"), "");
        assert_eq!(title_of("<title>沒有結尾"), "");
    }

    #[test]
    fn only_html_inside_root_is_allowed() {
        let root = temp_root("resolve");
        let inside = root.join("a.html");
        std::fs::write(&inside, "<title>x</title>").unwrap();
        let text = root.join("a.txt");
        std::fs::write(&text, "x").unwrap();
        let outside_root = temp_root("resolve-outside");
        let outside = outside_root.join("b.html");
        std::fs::write(&outside, "x").unwrap();

        assert!(resolve_page(&root, inside.to_str().unwrap()).is_ok());
        assert!(resolve_page(&root, text.to_str().unwrap()).is_err(), "不是 .html");
        assert!(resolve_page(&root, outside.to_str().unwrap()).is_err(), "在資料夾外面");
        let dotdot = root.join("..").join(outside_root.file_name().unwrap()).join("b.html");
        assert!(resolve_page(&root, dotdot.to_str().unwrap()).is_err(), "用 .. 繞出去");
        assert!(resolve_page(&root, root.join("missing.html").to_str().unwrap()).is_err());
    }

    #[test]
    fn list_is_newest_first_and_uses_title() {
        let root = temp_root("list");
        std::fs::write(root.join("old.html"), "<title>舊的</title>").unwrap();
        std::thread::sleep(std::time::Duration::from_millis(30));
        std::fs::write(root.join("new.html"), "<p>沒有標題</p>").unwrap();
        std::fs::write(root.join("ignore.txt"), "x").unwrap();

        let pages = list_pages(&root);
        let titles: Vec<&str> = pages.iter().map(|p| p["title"].as_str().unwrap()).collect();
        assert_eq!(titles, vec!["new.html", "舊的"]);
    }

    #[test]
    fn list_shows_recorded_project() {
        let root = temp_root("project");
        std::fs::write(root.join("a.html"), "<title>A</title>").unwrap();
        std::fs::write(root.join("b.html"), "<title>B</title>").unwrap();
        std::fs::write(root.join("c.html"), "<title>C</title>").unwrap();
        std::fs::create_dir_all(root.join(PROJECTS_DIR)).unwrap();
        std::fs::write(project_record(&root, "a.html"), "C:\\work\\demo-webapp\n").unwrap();
        std::fs::write(project_record(&root, "b.html"), "").unwrap();

        let pages = list_pages(&root);
        let of = |name: &str| pages.iter().find(|p| p["name"] == name).unwrap().clone();
        assert_eq!(of("a.html")["project"], "C:\\work\\demo-webapp");
        assert_eq!(of("a.html")["isProjectChecked"], true);
        assert!(of("b.html")["project"].is_null(), "查過但不知道");
        assert_eq!(of("b.html")["isProjectChecked"], true);
        assert_eq!(of("c.html")["isProjectChecked"], false, "還沒查過");
    }

    #[test]
    fn earliest_mention_wins() {
        let names = vec!["a-1.html".to_string(), "b-2.html".to_string()];
        let line = |time: &str, cwd: &str, text: &str| json!({ "timestamp": time, "cwd": cwd, "message": text }).to_string();
        let lines = vec![
            line("2026-12-12T08:00:00.000Z", "C:\\later", "看一下 a-1.html"),
            line("2026-12-12T07:00:00.000Z", "C:\\maker", "✓ C:\\pages\\a-1.html"),
            line("2026-12-12T06:00:00.000Z", "C:\\other", "沒提到頁面"),
            "不是 JSON 但提到 b-2.html".to_string(),
        ];
        let found = earliest_mentions(lines.into_iter(), &names);
        assert_eq!(found.get(&0).map(|m| m.cwd.as_str()), Some("C:\\maker"));
        assert!(!found.contains_key(&1));
    }

    #[test]
    fn find_and_record_writes_found_and_old_unknown_only() {
        let root = temp_root("find-pages");
        let projects = temp_root("find-transcripts");
        std::fs::write(root.join("found.html"), "x").unwrap();
        std::fs::write(root.join("missing.html"), "x").unwrap();
        std::fs::create_dir_all(projects.join("C--work-app")).unwrap();
        let entry = json!({ "timestamp": "2026-12-12T07:00:00.000Z", "cwd": "C:\\work\\app", "message": "✓ found.html" });
        std::fs::write(projects.join("C--work-app").join("s.jsonl"), format!("{entry}\n")).unwrap();
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as u64;

        // 剛產生的頁面找不到：先不記，之後再查
        assert_eq!(find_and_record(&root, &projects, now), 1);
        assert_eq!(read_project(&root, "found.html").as_deref(), Some("C:\\work\\app"));
        assert_eq!(read_project(&root, "missing.html"), None);
        // 很久以前的頁面找不到：記成「不知道」，不再每次都去翻紀錄
        let later = now + UNKNOWN_AFTER.as_millis() as u64 + 1;
        assert_eq!(find_and_record(&root, &projects, later), 1);
        assert_eq!(read_project(&root, "missing.html").as_deref(), Some(""));
        assert_eq!(find_and_record(&root, &projects, later), 0);
    }
}
