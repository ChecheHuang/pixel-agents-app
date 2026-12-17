//! 監看視窗或桌面（MCP 的 desktop_watch 走瀏覽器控制埠來這裡，見 desktop_ops.rs）：
//! 定時擷取，等到「畫面跟一開始比有變化」或「畫面上出現某段文字（Windows 內建 OCR）」就回傳那一刻的截圖，逾時也回傳說明。
//! 常駐成本：只在有人呼叫、而且還沒逾時的時候跑；有降頻（最快 1 秒一次）與逾時上限（10 分鐘）。
//! 純計算（縮圖、比對變化、文字比對）跟碰系統的部分（`ocr`）分開，前者有單元測試。

use serde_json::Value;
use std::time::{Duration, Instant};

use crate::desktop_capture::{self, Frame, WindowInfo};

const DEFAULT_TIMEOUT_SECS: u64 = 120;
const MAX_TIMEOUT_SECS: u64 = 600;
const MIN_INTERVAL_MS: u64 = 1000;
const MAX_INTERVAL_MS: u64 = 10_000;
const DEFAULT_INTERVAL_MS: u64 = 2000;
// 縮圖格數：把畫面分成這麼多格比亮度，不逐像素比（省 CPU，也不怕抗鋸齒的雜訊）
const GRID_WIDTH: usize = 64;
const GRID_HEIGHT: usize = 36;
// 一格的平均亮度差到這麼多才算「這格變了」
const CELL_CHANGE_THRESHOLD: u8 = 12;
const DEFAULT_CHANGE_PERCENT: f64 = 1.0;

/// 縮成 GRID_WIDTH×GRID_HEIGHT 的亮度圖（純計算）：每一格取範圍內像素亮度的平均
fn thumbnail(frame: &Frame) -> Vec<u8> {
    let (width, height) = (frame.width as usize, frame.height as usize);
    if width == 0 || height == 0 {
        return vec![0; GRID_WIDTH * GRID_HEIGHT];
    }
    (0..GRID_HEIGHT)
        .flat_map(|row| (0..GRID_WIDTH).map(move |column| (row, column)))
        .map(|(row, column)| {
            let (x0, x1) = (column * width / GRID_WIDTH, ((column + 1) * width / GRID_WIDTH).max(column * width / GRID_WIDTH + 1).min(width));
            let (y0, y1) = (row * height / GRID_HEIGHT, ((row + 1) * height / GRID_HEIGHT).max(row * height / GRID_HEIGHT + 1).min(height));
            let (sum, count) = (y0..y1).flat_map(|y| (x0..x1).map(move |x| (x, y))).fold((0u64, 0u64), |(sum, count), (x, y)| {
                let at = (y * width + x) * 4;
                let (blue, green, red) = (u64::from(frame.bgra[at]), u64::from(frame.bgra[at + 1]), u64::from(frame.bgra[at + 2]));
                (sum + (red * 299 + green * 587 + blue * 114) / 1000, count + 1)
            });
            (sum / count.max(1)) as u8
        })
        .collect()
}

/// 兩張縮圖有多少比例的格子變了（純計算）
fn changed_percent(before: &[u8], after: &[u8]) -> f64 {
    if before.is_empty() || before.len() != after.len() {
        return 0.0;
    }
    let changed = before.iter().zip(after).filter(|(a, b)| a.abs_diff(**b) >= CELL_CHANGE_THRESHOLD).count();
    changed as f64 * 100.0 / before.len() as f64
}

/// OCR 的結果常在字與字之間插空白，比對時兩邊都去掉空白、不分大小寫（純計算）
fn contains_text(recognized: &str, wanted: &str) -> bool {
    let squash = |text: &str| text.chars().filter(|ch| !ch.is_whitespace()).flat_map(char::to_lowercase).collect::<String>();
    let wanted = squash(wanted);
    !wanted.is_empty() && squash(recognized).contains(&wanted)
}

struct Watch {
    wanted_text: Option<String>,
    is_change_watched: bool,
    change_percent: f64,
    timeout: Duration,
    interval: Duration,
}

fn parse_watch(args: &Value) -> Result<Watch, String> {
    let wanted_text = args.get("until_text").and_then(Value::as_str).filter(|text| !text.trim().is_empty()).map(str::to_owned);
    let is_change_watched = args.get("until_change").and_then(Value::as_bool).unwrap_or(false);
    if wanted_text.is_none() && !is_change_watched {
        return Err("要給 until_text（等這段文字出現）或 until_change: true（等畫面有變化）至少一個".to_string());
    }
    let timeout_secs = args.get("timeout_secs").and_then(Value::as_u64).unwrap_or(DEFAULT_TIMEOUT_SECS).clamp(1, MAX_TIMEOUT_SECS);
    let interval_ms = args.get("interval_ms").and_then(Value::as_u64).unwrap_or(DEFAULT_INTERVAL_MS).clamp(MIN_INTERVAL_MS, MAX_INTERVAL_MS);
    let change_percent = args.get("change_percent").and_then(Value::as_f64).unwrap_or(DEFAULT_CHANGE_PERCENT).clamp(0.1, 100.0);
    Ok(Watch { wanted_text, is_change_watched, change_percent, timeout: Duration::from_secs(timeout_secs), interval: Duration::from_millis(interval_ms) })
}

/// 這一輪有沒有達成條件；達成回原因說明
fn check(watch: &Watch, baseline: &[u8], frame: &Frame) -> Result<Option<String>, String> {
    if watch.is_change_watched {
        let percent = changed_percent(baseline, &thumbnail(frame));
        if percent >= watch.change_percent {
            return Ok(Some(format!("畫面有變化（約 {percent:.1}% 的區域跟剛開始不一樣）")));
        }
    }
    if let Some(wanted) = &watch.wanted_text {
        if contains_text(&ocr::recognize(frame)?, wanted) {
            return Ok(Some(format!("畫面上出現了「{wanted}」")));
        }
    }
    Ok(None)
}

/// desktop_watch：window／title 指定視窗（都不給是整個桌面）。阻塞到條件成立或逾時，回傳說明與那一刻的截圖路徑
pub fn run(args: &Value) -> Result<String, String> {
    let watch = parse_watch(args)?;
    let target = desktop_capture::resolve_target(args)?;
    let first = desktop_capture::capture_frame(&target)?;
    let baseline = thumbnail(&first);
    // 一開始就能用 OCR 的話，要先確認電腦有 OCR 語言，免得等了十分鐘才說不能用
    if watch.wanted_text.is_some() {
        ocr::recognize(&first)?;
    }
    let started = Instant::now();
    let mut latest = first;
    let mut last_problem: Option<String> = None;
    while started.elapsed() < watch.timeout {
        std::thread::sleep(watch.interval);
        let next = refresh_target(&target).and_then(|window| desktop_capture::capture_frame(&window));
        match next {
            Ok(frame) => {
                last_problem = None;
                latest = frame;
                if let Some(reason) = check(&watch, &baseline, &latest)? {
                    return finish(&latest, &format!("{reason}（等了 {} 秒）", started.elapsed().as_secs()), &target);
                }
            }
            // 視窗暫時最小化、換標題、重開：不當成失敗，繼續等到逾時
            Err(problem) => last_problem = Some(problem),
        }
    }
    let note = last_problem.map(|problem| format!("；最後一次擷取的狀況：{problem}")).unwrap_or_default();
    finish(&latest, &format!("逾時（{} 秒內條件沒成立）{note}", watch.timeout.as_secs()), &target)
}

/// 視窗可能在等的時候被搬動或縮放，每輪重查位置；桌面不用
fn refresh_target(target: &Option<WindowInfo>) -> Result<Option<WindowInfo>, String> {
    let Some(window) = target else { return Ok(None) };
    desktop_capture::resolve_target(&serde_json::json!({ "window": window.handle })).map_err(|e| e.to_string())
}

fn finish(frame: &Frame, reason: &str, target: &Option<WindowInfo>) -> Result<String, String> {
    let shot = desktop_capture::save_shot(frame, target)?;
    Ok(format!("{reason}。{shot}"))
}

#[cfg(windows)]
mod ocr {
    use super::Frame;
    use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
    use windows::Media::Ocr::OcrEngine;
    use windows::Storage::Streams::DataWriter;

    const NO_LANGUAGE: &str = "這台電腦沒有可用的 OCR 語言：到「設定 → 時間與語言 → 語言與區域」，替要辨識的語言（例如繁體中文）安裝「光學字元辨識」";

    pub fn recognize(frame: &Frame) -> Result<String, String> {
        let engine = OcrEngine::TryCreateFromUserProfileLanguages().map_err(|_| NO_LANGUAGE.to_string())?;
        let max_side = OcrEngine::MaxImageDimension().map_err(|e| e.to_string())?;
        if frame.width.max(frame.height) > max_side {
            return Err(format!("畫面太大（{}×{}），OCR 最大 {max_side}；請改指定一個視窗", frame.width, frame.height));
        }
        let as_error = |e: windows::core::Error| format!("OCR 失敗：{e}");
        let writer = DataWriter::new().map_err(as_error)?;
        writer.WriteBytes(&frame.bgra).map_err(as_error)?;
        let buffer = writer.DetachBuffer().map_err(as_error)?;
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Bgra8, frame.width as i32, frame.height as i32).map_err(as_error)?;
        let result = engine.RecognizeAsync(&bitmap).map_err(as_error)?.join().map_err(as_error)?;
        Ok(result.Text().map_err(as_error)?.to_string())
    }
}

#[cfg(not(windows))]
mod ocr {
    use super::Frame;

    pub fn recognize(_frame: &Frame) -> Result<String, String> {
        Err("OCR 目前只支援 Windows".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn solid(width: u32, height: u32, gray: u8) -> Frame {
        Frame { origin: (0, 0), width, height, bgra: vec![gray; (width * height * 4) as usize] }
    }

    #[test]
    fn identical_frames_have_no_change() {
        assert_eq!(changed_percent(&thumbnail(&solid(640, 360, 100)), &thumbnail(&solid(640, 360, 100))), 0.0);
    }

    #[test]
    fn a_small_bright_patch_is_counted_by_area() {
        let before = solid(640, 360, 20);
        let mut after = solid(640, 360, 20);
        // 左上角 320×180（四分之一）變白
        (0..180usize).for_each(|y| (0..320usize).for_each(|x| after.bgra[(y * 640 + x) * 4..(y * 640 + x) * 4 + 3].fill(255)));
        let percent = changed_percent(&thumbnail(&before), &thumbnail(&after));
        assert!((24.0..=26.0).contains(&percent), "{percent}");
    }

    #[test]
    fn faint_noise_below_the_cell_threshold_is_ignored() {
        assert_eq!(changed_percent(&thumbnail(&solid(320, 180, 100)), &thumbnail(&solid(320, 180, 105))), 0.0);
    }

    #[test]
    fn tiny_frames_do_not_panic() {
        assert_eq!(thumbnail(&solid(1, 1, 50)).len(), GRID_WIDTH * GRID_HEIGHT);
        assert_eq!(thumbnail(&solid(0, 0, 0)).len(), GRID_WIDTH * GRID_HEIGHT);
    }

    #[test]
    fn text_match_ignores_spaces_and_case() {
        assert!(contains_text("下 载 完 成 100%", "下载完成"));
        assert!(contains_text("Boot Success", "bootsuccess"));
        assert!(!contains_text("下载中", "下载完成"));
        assert!(!contains_text("anything", "  "));
    }

    #[test]
    fn watch_needs_a_condition_and_clamps_limits() {
        assert!(parse_watch(&json!({})).is_err());
        let watch = parse_watch(&json!({ "until_change": true, "timeout_secs": 99999, "interval_ms": 1 })).unwrap();
        assert_eq!((watch.timeout.as_secs(), watch.interval.as_millis()), (MAX_TIMEOUT_SECS, u128::from(MIN_INTERVAL_MS)));
    }
}
