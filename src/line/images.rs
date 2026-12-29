//! LINE 傳來的圖片、影片存到小程式資料夾的 line-images，檔案路徑再交給 agent 去讀，收件匣面板也從這裡讀來顯示。
//! 舊檔在每次存新檔時、以及小程式啟動時清掉（不需要常駐計時器）。
//!
//! 面板在遠端網頁（http://127.0.0.1:3100）裡，讀不到本機檔案，所以用自訂協定 pa-line 提供：
//! Windows 是 http://pa-line.localhost/檔名，Mac 是 pa-line://localhost/檔名。影片要能拖時間軸，所以支援 Range。

use std::{
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use super::logic;

pub const MEDIA_SCHEME: &str = "pa-line";
const IMAGES_DIR: &str = "line-images";
/// 超過這麼久的檔案就刪掉：都是給 agent 看一次的東西（跟瀏覽器截圖一樣留一天）
const KEEP_FOR: Duration = Duration::from_secs(24 * 60 * 60);
/// 一次 Range 回應最多給多少（影片由播放器一段一段要，不用整支讀進記憶體）
const MAX_CHUNK_BYTES: u64 = 8 << 20;

fn images_dir() -> Result<PathBuf, String> {
    Ok(crate::mcp_bridge::app_dir().ok_or("找不到小程式資料夾")?.join(IMAGES_DIR))
}

fn file_name(FileName { received_at_ms, message_id, extension }: FileName) -> String {
    format!("{received_at_ms}-{message_id}.{extension}")
}

struct FileName<'a> {
    received_at_ms: u128,
    message_id: &'a str,
    extension: &'a str,
}

/// 存下檔案並回傳完整路徑；存完順手清掉過期的舊檔
pub fn save(Media { message_id, bytes }: Media) -> Result<String, String> {
    let dir = images_dir()?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("建不了資料夾：{e}"))?;
    let now = SystemTime::now();
    let received_at_ms = now.duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_millis());
    let path = dir.join(file_name(FileName { received_at_ms, message_id, extension: logic::media_extension(bytes) }));
    std::fs::write(&path, bytes).map_err(|e| format!("存不了檔案：{e}"))?;
    prune(&dir, now);
    Ok(path.to_string_lossy().into_owned())
}

/// 手機連線（lan.rs）傳上來的檔案：開一個新檔給它邊收邊寫，檔名同樣是「毫秒-數字.副檔名」，
/// 一天後跟 LINE 的檔案一起清掉。number 由呼叫端給（隨機數），同一毫秒傳兩個也不會撞名
pub(crate) fn create_upload(Upload { number, extension }: Upload) -> Result<(PathBuf, std::fs::File), String> {
    let dir = images_dir()?;
    std::fs::create_dir_all(&dir).map_err(|e| format!("建不了資料夾：{e}"))?;
    let now = SystemTime::now();
    prune(&dir, now);
    let received_at_ms = now.duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_millis());
    let path = dir.join(file_name(FileName { received_at_ms, message_id: &number.to_string(), extension }));
    let file = std::fs::File::create_new(&path).map_err(|e| format!("存不了檔案：{e}"))?;
    Ok((path, file))
}

pub(crate) struct Upload<'a> {
    pub number: u64,
    pub extension: &'a str,
}

pub struct Media<'a> {
    pub message_id: &'a str,
    pub bytes: &'a [u8],
}

/// 啟動時清一次：之後一直沒有新檔進來，舊的也不會留著
pub fn prune_expired() {
    if let Ok(dir) = images_dir() {
        prune(&dir, SystemTime::now());
    }
}

/// 清不掉不影響收檔，只記一筆 log
fn prune(dir: &Path, now: SystemTime) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    entries
        .filter_map(Result::ok)
        .filter(|entry| is_expired(entry, now))
        .for_each(|entry| {
            if let Err(e) = std::fs::remove_file(entry.path()) {
                eprintln!("[line] 清不掉舊檔案 {}：{e}", entry.path().display());
            }
        });
}

fn is_expired(entry: &std::fs::DirEntry, now: SystemTime) -> bool {
    entry
        .metadata()
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|modified| now.duration_since(modified).ok())
        .is_some_and(|age| age > KEEP_FOR)
}

// ---- 自訂協定 pa-line ----

/// 網址路徑 → 資料夾裡的檔名。只收「數字-數字.副檔名」這種自己存的檔名，擋掉 `..`、斜線、磁碟代號
fn served_file_name(path: &str) -> Option<&str> {
    let name = path.strip_prefix('/')?;
    let (stem, extension) = name.split_once('.')?;
    let is_stem_valid = !stem.is_empty() && stem.chars().all(|c| c.is_ascii_digit() || c == '-');
    let is_extension_valid = !extension.is_empty() && extension.len() <= 4 && extension.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit());
    (is_stem_valid && is_extension_valid).then_some(name)
}

fn mime_of(name: &str) -> &'static str {
    match name.rsplit('.').next().unwrap_or_default() {
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "mp4" => "video/mp4",
        _ => "image/jpeg",
    }
}

/// `Range: bytes=START-END`（END 可省，也可以是 `-N` 表示最後 N 個位元組）→ 要回的（起, 迄）位元組，含頭尾；超出檔案或格式不對回 None
fn parse_range(header: &str, len: u64) -> Option<(u64, u64)> {
    let last = len.checked_sub(1)?;
    let (start, end) = header.trim().strip_prefix("bytes=")?.split_once('-')?;
    let (start, end) = match (start.trim(), end.trim()) {
        ("", suffix) => (len.saturating_sub(suffix.parse::<u64>().ok()?), last),
        (start, "") => (start.parse().ok()?, last),
        (start, end) => (start.parse().ok()?, end.parse::<u64>().ok()?.min(last)),
    };
    (start <= end && start <= last).then_some((start, end.min(start + MAX_CHUNK_BYTES - 1)))
}

type Response = tauri::http::Response<Vec<u8>>;

fn respond(status: u16) -> tauri::http::response::Builder {
    tauri::http::Response::builder().status(status)
}

pub struct Served<'a> {
    pub path: &'a str,
    pub range: Option<&'a str>,
}

/// 讀檔是阻塞的，要在 spawn_blocking 裡呼叫
pub fn serve(Served { path, range }: Served) -> Response {
    let not_found = || respond(404).body(Vec::new()).unwrap();
    let Some(name) = served_file_name(path) else { return not_found() };
    let Ok(file_path) = images_dir().map(|dir| dir.join(name)) else { return not_found() };
    let Ok(mut file) = std::fs::File::open(&file_path) else { return not_found() };
    let Ok(len) = file.metadata().map(|meta| meta.len()) else { return not_found() };
    let builder = |status| respond(status).header("Content-Type", mime_of(name)).header("Accept-Ranges", "bytes").header("Cache-Control", "private, max-age=3600");
    let Some(range) = range else {
        let mut bytes = Vec::with_capacity(len as usize);
        return match file.read_to_end(&mut bytes) {
            Ok(_) => builder(200).body(bytes).unwrap(),
            Err(_) => not_found(),
        };
    };
    let Some((start, end)) = parse_range(range, len) else {
        return respond(416).header("Content-Range", format!("bytes */{len}")).body(Vec::new()).unwrap();
    };
    let mut bytes = vec![0u8; (end - start + 1) as usize];
    match file.seek(SeekFrom::Start(start)).and_then(|_| file.read_exact(&mut bytes)) {
        Ok(()) => builder(206).header("Content-Range", format!("bytes {start}-{end}/{len}")).body(bytes).unwrap(),
        Err(_) => not_found(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_files_by_time_and_message_id() {
        assert_eq!(file_name(FileName { received_at_ms: 1700, message_id: "4567", extension: "png" }), "1700-4567.png");
    }

    #[test]
    fn only_our_own_file_names_are_served() {
        assert_eq!(served_file_name("/1797147222756-644775113715351723.jpg"), Some("1797147222756-644775113715351723.jpg"));
        assert_eq!(served_file_name("/1-2.mp4"), Some("1-2.mp4"));
        assert_eq!(served_file_name("/../line.json"), None);
        assert_eq!(served_file_name("/a/b.jpg"), None);
        assert_eq!(served_file_name(r"/..\x.jpg"), None);
        assert_eq!(served_file_name("/1-2.JPG"), None);
        assert_eq!(served_file_name("/1-2"), None);
        assert_eq!(served_file_name("/"), None);
        assert_eq!(served_file_name("1-2.jpg"), None);
    }

    #[test]
    fn parses_byte_ranges() {
        assert_eq!(parse_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_range("bytes=500-", 1000), Some((500, 999)));
        assert_eq!(parse_range("bytes=-100", 1000), Some((900, 999)));
        assert_eq!(parse_range("bytes=900-5000", 1000), Some((900, 999)));
        assert_eq!(parse_range("bytes=1000-", 1000), None);
        assert_eq!(parse_range("bytes=5-2", 1000), None);
        assert_eq!(parse_range("bytes=0-1", 0), None);
        assert_eq!(parse_range("items=0-1", 1000), None);
        assert_eq!(parse_range("bytes=a-b", 1000), None);
    }

    #[test]
    fn one_range_never_exceeds_the_chunk_limit() {
        let len = MAX_CHUNK_BYTES * 3;
        assert_eq!(parse_range("bytes=0-", len), Some((0, MAX_CHUNK_BYTES - 1)));
    }

    #[test]
    fn picks_mime_by_extension() {
        assert_eq!(mime_of("1-2.mp4"), "video/mp4");
        assert_eq!(mime_of("1-2.png"), "image/png");
        assert_eq!(mime_of("1-2.jpg"), "image/jpeg");
    }
}
