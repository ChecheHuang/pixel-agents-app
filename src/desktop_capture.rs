//! 桌面視窗清單與截圖（MCP 的 desktop_windows、desktop_screenshot 走瀏覽器控制埠來這裡，見 desktop_ops.rs）。
//! 只讀不動手：不點擊、不輸入、不改變視窗狀態。每次呼叫前 MCP 那邊已經請使用者確認過。
//! 純計算（縮放尺寸、色彩轉換、找視窗、整理成文字）跟碰系統的部分（`sys`）分開，前者有單元測試。
//! 常駐成本為 0：只在被呼叫時才抓一張。

use serde_json::Value;

/// 截圖預設長邊最多幾像素：agent 讀圖的 token 約跟像素數成正比，1280 比 2560 省約四分之三；
/// 要看小字用 region 放大那一塊，或用 max_side 明確要大圖
pub(crate) const DEFAULT_MAX_SIDE_PX: u32 = 1280;
/// max_side 能設的範圍：太小看不清楚，太大 OCR 與 token 都吃不消
const MIN_MAX_SIDE_PX: u32 = 320;
const MAX_MAX_SIDE_PX: u32 = 2560;

#[derive(Clone, Debug, PartialEq)]
pub struct WindowInfo {
    pub handle: i64,
    pub title: String,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
    pub is_minimized: bool,
}

/// 擷取到的畫面：BGRA，由上而下；origin 是這塊畫面左上角在螢幕上的座標（多螢幕時可能是負的）
pub struct Frame {
    pub origin: (i32, i32),
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// 縮到長邊不超過 max_side，維持比例（純計算）；不用縮就原尺寸
pub(crate) fn fit_size(width: u32, height: u32, max_side: u32) -> (u32, u32) {
    let longest = width.max(height);
    if longest <= max_side || longest == 0 {
        return (width, height);
    }
    let scale = f64::from(max_side) / f64::from(longest);
    (((f64::from(width) * scale).round() as u32).max(1), ((f64::from(height) * scale).round() as u32).max(1))
}

/// BGRA 轉 RGBA，並把透明度設成不透明（GDI 抓到的畫面 alpha 不可靠）（純計算）
pub(crate) fn bgra_to_rgba(mut pixels: Vec<u8>) -> Vec<u8> {
    pixels.chunks_exact_mut(4).for_each(|pixel| {
        pixel.swap(0, 2);
        pixel[3] = 255;
    });
    pixels
}

/// 標題含 wanted（不分大小寫）的所有視窗（純計算）
fn matches_by_title<'a>(windows: &'a [WindowInfo], wanted: &str) -> Vec<&'a WindowInfo> {
    let wanted = wanted.trim().to_lowercase();
    windows.iter().filter(|window| !wanted.is_empty() && window.title.to_lowercase().contains(&wanted)).collect()
}

/// 用標題片段挑視窗：剛好一個才算數。找不到或符合好幾個都回說明（好幾個時列出來，請改用編號），
/// 不替使用者猜——點擊與打字落在錯的視窗比多問一次嚴重得多（純計算）
pub(crate) fn pick_by_title<'a>(windows: &'a [WindowInfo], wanted: &str) -> Result<&'a WindowInfo, String> {
    match matches_by_title(windows, wanted).as_slice() {
        [] => Err(format!("找不到標題含「{wanted}」的視窗（先用 desktop_windows 列出來）")),
        [only] => Ok(only),
        several => Err(format!("標題含「{wanted}」的視窗有 {} 個，請改用 window（編號）指定：
{}", several.len(), windows_text(&several.iter().map(|window| (*window).clone()).collect::<Vec<_>>()))),
    }
}

fn windows_text(windows: &[WindowInfo]) -> String {
    if windows.is_empty() {
        return "（沒有可見的視窗）".to_string();
    }
    let lines = windows.iter().map(|window| {
        let state = if window.is_minimized { "（已最小化）" } else { "" };
        format!("{}｜{}｜{}×{} 在 ({}, {}){state}", window.handle, window.title, window.width, window.height, window.left, window.top)
    });
    format!("編號｜標題｜大小與位置（由上而下，前面的在上層）\n{}", lines.collect::<Vec<_>>().join("\n"))
}

/// desktop_windows：列出可見的最上層視窗
pub fn windows_list() -> Result<String, String> {
    sys::list_windows().map(|windows| windows_text(&windows))
}

/// 指定的視窗（window 編號或 title 片段）；都沒給是 None＝整個桌面。找不到或已最小化就回錯誤說明
pub(crate) fn resolve_target(args: &Value) -> Result<Option<WindowInfo>, String> {
    let windows = sys::list_windows()?;
    let by_handle = args.get("window").and_then(Value::as_i64);
    let by_title = args.get("title").and_then(Value::as_str).filter(|title| !title.trim().is_empty());
    let target = match (by_handle, by_title) {
        (Some(handle), _) => Some(windows.iter().find(|window| window.handle == handle).ok_or_else(|| format!("找不到編號 {handle} 的視窗（先用 desktop_windows 列出來）"))?),
        (None, Some(title)) => Some(pick_by_title(&windows, title)?),
        (None, None) => None,
    };
    if let Some(window) = target.filter(|window| window.is_minimized) {
        return Err(format!("視窗「{}」已最小化，抓不到內容；請先用 desktop_input 的 focus 把它帶到前景", window.title));
    }
    Ok(target.cloned())
}

pub(crate) fn capture_frame(target: &Option<WindowInfo>) -> Result<Frame, String> {
    match target {
        Some(window) => sys::capture_window(window),
        None => sys::capture_desktop(),
    }
}

/// 最近一次截圖的座標對照：desktop_input 的 x、y 是「截圖上看到的像素」，要靠這個換算成螢幕座標
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Shot {
    pub window_handle: Option<i64>,
    pub desktop_origin: (i32, i32),
    pub scale: f64,
    /// 只截視窗的一塊區域時，這塊在視窗裡的位置（視窗被搬動後要靠它找回圖的左上角）；桌面截圖的 desktop_origin 已經包含位移，這裡是 (0, 0)
    pub crop_offset: (i32, i32),
}

static LAST_SHOT: std::sync::Mutex<Option<Shot>> = std::sync::Mutex::new(None);

pub(crate) fn last_shot() -> Option<Shot> {
    LAST_SHOT.lock().ok().and_then(|shot| shot.clone())
}

fn remember_shot(shot: Shot) {
    if let Ok(mut last) = LAST_SHOT.lock() {
        *last = Some(shot);
    }
}

/// 截圖上的點換成螢幕座標（純計算）：origin 是畫面左上角的螢幕座標，scale 是截圖縮小的比例
pub(crate) fn to_screen(point: (f64, f64), origin: (i32, i32), scale: f64) -> (i32, i32) {
    (origin.0 + (point.0 / scale).round() as i32, origin.1 + (point.1 / scale).round() as i32)
}

/// 目前這個目標的畫面左上角在螢幕上的座標（視窗可能在截圖後被搬動，所以每次重查）
pub(crate) fn current_origin(shot: &Shot) -> Result<(i32, i32), String> {
    match shot.window_handle {
        Some(handle) => sys::list_windows()?
            .iter()
            .find(|window| window.handle == handle)
            .map(|window| (window.left + shot.crop_offset.0, window.top + shot.crop_offset.1))
            .ok_or_else(|| "上次截圖的視窗已經不在了，請重新截圖".to_string()),
        None => Ok(shot.desktop_origin),
    }
}

/// 存下來的圖怎麼呈現：crop_offset 是這塊畫面在視窗裡的位置（沒裁切是 (0, 0)），zoom 是放大倍數（1＝原尺寸）
pub(crate) struct View {
    pub crop_offset: (i32, i32),
    pub zoom: f64,
    pub max_side: u32,
}

/// 把擷取到的畫面存成 PNG（太大會縮小）、記下座標對照，回傳給 agent 的說明
pub(crate) fn save_shot(frame: &Frame, target: &Option<WindowInfo>) -> Result<String, String> {
    save_shot_with(frame, target, View { crop_offset: (0, 0), zoom: 1.0, max_side: DEFAULT_MAX_SIDE_PX })
}

/// 不存圖，只記下座標對照（scale 1、沒裁切）：desktop_read 給的座標是原尺寸像素，之後 desktop_input 的 x、y 就照它換算
pub(crate) fn remember_native_shot(frame: &Frame, target: &Option<WindowInfo>) {
    remember_shot(Shot { window_handle: target.as_ref().map(|window| window.handle), desktop_origin: frame.origin, scale: 1.0, crop_offset: (0, 0) });
}

/// max_side 參數：沒給用預設，給了夾在合理範圍（純計算）
fn parse_max_side(args: &Value) -> u32 {
    args.get("max_side").and_then(Value::as_u64).map_or(DEFAULT_MAX_SIDE_PX, |side| side.clamp(u64::from(MIN_MAX_SIDE_PX), u64::from(MAX_MAX_SIDE_PX)) as u32)
}

/// 同 save_shot，但可以是裁切過的一塊（放大看小字）：之後 desktop_input 的座標照這張圖算，要把裁切與放大一起換算回螢幕
pub(crate) fn save_shot_with(frame: &Frame, target: &Option<WindowInfo>, View { crop_offset, zoom, max_side }: View) -> Result<String, String> {
    let what = match target {
        Some(window) => format!("視窗「{}」，原本在螢幕座標 ({}, {})", window.title, window.left, window.top),
        None => "整個桌面（所有螢幕）".to_string(),
    };
    let zoomed = (((f64::from(frame.width) * zoom).round() as u32).max(1), ((f64::from(frame.height) * zoom).round() as u32).max(1));
    let (shown_width, shown_height) = fit_size(zoomed.0, zoomed.1, max_side);
    let path = save_png(frame, (shown_width, shown_height))?;
    let scale = f64::from(shown_width) / f64::from(frame.width);
    remember_shot(Shot { window_handle: target.as_ref().map(|window| window.handle), desktop_origin: frame.origin, scale, crop_offset });
    let resized = if (shown_width, shown_height) == (frame.width, frame.height) { String::new() } else { format!("，圖片大小 {shown_width}×{shown_height}（比例 {scale:.3}）") };
    let region = if crop_offset == (0, 0) && zoom == 1.0 { String::new() } else { "的一塊區域".to_string() };
    Ok(format!("已擷取{what}{region}，原尺寸 {}×{}{resized}，存在：{}\n（用 Read 看；desktop_input 的 x、y 直接用圖上的像素座標）", frame.width, frame.height, path.to_string_lossy()))
}

/// 把畫面存成 PNG（太大會縮小）但不動座標對照：給「操作前」的存證用，不能蓋掉 agent 目前依據的那張圖
pub(crate) fn save_frame(frame: &Frame) -> Result<std::path::PathBuf, String> {
    save_png(frame, fit_size(frame.width, frame.height, DEFAULT_MAX_SIDE_PX))
}

/// 要截的區域（視窗或桌面的原尺寸像素）：x、y、寬、高
pub(crate) type Area = (i32, i32, u32, u32);

fn parse_area(args: &Value) -> Result<Option<Area>, String> {
    let Some(region) = args.get("region") else { return Ok(None) };
    let number = |key: &str| region.get(key).and_then(Value::as_f64).ok_or_else(|| format!("region 要有 {key}（數字）"));
    let (x, y, width, height) = (number("x")?, number("y")?, number("width")?, number("height")?);
    if width < 1.0 || height < 1.0 {
        return Err("region 的 width、height 要大於 0".to_string());
    }
    Ok(Some((x.round() as i32, y.round() as i32, width.round() as u32, height.round() as u32)))
}

/// 沒指定 zoom 時自動放大：區域越小放越大，讓長邊約 1200 像素，最多 4 倍、不縮小（純計算）
fn auto_zoom(width: u32, height: u32) -> f64 {
    (1200.0 / f64::from(width.max(height).max(1))).clamp(1.0, 4.0)
}

/// 從整張畫面裁出一塊（純計算）：超出邊界的部分切掉；完全在外面就回錯誤。回傳裁出來的畫面與它在原畫面裡的左上角
pub(crate) fn crop_frame(frame: &Frame, (x, y, width, height): Area) -> Result<(Frame, (i32, i32)), String> {
    let left = x.clamp(0, frame.width as i32) as u32;
    let top = y.clamp(0, frame.height as i32) as u32;
    let right = (i64::from(x) + i64::from(width)).clamp(0, i64::from(frame.width)) as u32;
    let bottom = (i64::from(y) + i64::from(height)).clamp(0, i64::from(frame.height)) as u32;
    if right <= left || bottom <= top {
        return Err(format!("region 在畫面外面（畫面大小 {}×{}）", frame.width, frame.height));
    }
    let (cropped_width, cropped_height) = (right - left, bottom - top);
    let bgra = (top..bottom).flat_map(|row| {
        let from = (row as usize * frame.width as usize + left as usize) * 4;
        frame.bgra[from..from + cropped_width as usize * 4].iter().copied()
    });
    let cropped = Frame { origin: (frame.origin.0 + left as i32, frame.origin.1 + top as i32), width: cropped_width, height: cropped_height, bgra: bgra.collect() };
    Ok((cropped, (left as i32, top as i32)))
}

/// desktop_screenshot：window（編號）或 title（標題片段）指定視窗；都沒給就是整個桌面（所有螢幕）。存成 PNG 並回傳說明。
/// 有 region 時只截那一塊並放大（zoom 可指定，沒給自動），看小字用
pub fn screenshot(args: &Value) -> Result<String, String> {
    let target = resolve_target(args)?;
    let frame = capture_frame(&target)?;
    let max_side = parse_max_side(args);
    let Some(area) = parse_area(args)? else { return save_shot_with(&frame, &target, View { crop_offset: (0, 0), zoom: 1.0, max_side }) };
    let (cropped, offset) = crop_frame(&frame, area)?;
    let zoom = args.get("zoom").and_then(Value::as_f64).map_or_else(|| auto_zoom(cropped.width, cropped.height), |zoom| zoom.clamp(1.0, 8.0));
    // 桌面截圖的 origin 已經包含裁切位移；視窗截圖要另外記，視窗被搬動後才找得回來
    let crop_offset = if target.is_some() { offset } else { (0, 0) };
    save_shot_with(&cropped, &target, View { crop_offset, zoom, max_side })
}

pub(crate) fn save_png(frame: &Frame, (width, height): (u32, u32)) -> Result<std::path::PathBuf, String> {
    use std::io::{Cursor, Write};
    let full = image::RgbaImage::from_raw(frame.width, frame.height, bgra_to_rgba(frame.bgra.clone())).ok_or("畫面資料大小不對")?;
    let shown = if (width, height) == (frame.width, frame.height) { full } else { image::imageops::resize(&full, width, height, image::imageops::FilterType::Triangle) };
    let mut png = Vec::new();
    shown.write_to(&mut Cursor::new(&mut png), image::ImageFormat::Png).map_err(|e| format!("轉成 PNG 失敗：{e}"))?;
    let mut random = [0u8; 8];
    getrandom::fill(&mut random).map_err(|e| e.to_string())?;
    let number = u64::from_le_bytes(random) % 1_000_000_000;
    let (path, mut file) = crate::line::images::create_upload(crate::line::images::Upload { number, extension: "png" })?;
    file.write_all(&png).map_err(|e| format!("存不了畫面：{e}"))?;
    Ok(path)
}

#[cfg(windows)]
pub(crate) mod sys {
    use super::{Frame, WindowInfo};
    use std::ffi::c_void;
    use windows::core::BOOL;
    use windows::Win32::Foundation::{HWND, LPARAM, RECT};
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    use windows::Win32::Graphics::Gdi::{
        BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, CAPTUREBLT,
        DIB_RGB_COLORS, HDC, SRCCOPY,
    };
    use windows::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetSystemMetrics, GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW, IsIconic, IsWindowVisible, GWL_EXSTYLE, SM_CXVIRTUALSCREEN,
        SM_CYVIRTUALSCREEN, SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, WS_EX_TOOLWINDOW,
    };

    // PrintWindow 的 PW_RENDERFULLCONTENT：連被別的視窗擋住、用 DirectX 畫的內容也抓得到
    const PW_RENDERFULLCONTENT: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(2);

    unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> BOOL {
        // SAFETY：lparam 是 list_windows 傳進來的 Vec 指標，EnumWindows 回來之前一直有效
        let list = unsafe { &mut *(lparam.0 as *mut Vec<WindowInfo>) };
        list.extend(window_info(hwnd));
        BOOL(1)
    }

    fn window_info(hwnd: HWND) -> Option<WindowInfo> {
        // SAFETY：hwnd 是 EnumWindows 剛給的；以下都是只讀的查詢，失敗就當成不列
        unsafe {
            if !IsWindowVisible(hwnd).as_bool() || GetWindowLongPtrW(hwnd, GWL_EXSTYLE) & WS_EX_TOOLWINDOW.0 as isize != 0 {
                return None;
            }
            // 被系統隱藏的視窗（其他虛擬桌面、沒顯示的 UWP）也是「可見」，要用 cloaked 排除
            let mut cloaked = 0u32;
            let is_cloaked = DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED, &mut cloaked as *mut u32 as *mut c_void, size_of::<u32>() as u32).is_ok() && cloaked != 0;
            let title_len = GetWindowTextLengthW(hwnd);
            if is_cloaked || title_len == 0 {
                return None;
            }
            let mut buffer = vec![0u16; title_len as usize + 1];
            let copied = GetWindowTextW(hwnd, &mut buffer);
            let title = String::from_utf16_lossy(&buffer[..copied.max(0) as usize]);
            let mut rect = RECT::default();
            GetWindowRect(hwnd, &mut rect).ok()?;
            Some(WindowInfo {
                handle: hwnd.0 as i64,
                title,
                left: rect.left,
                top: rect.top,
                width: rect.right - rect.left,
                height: rect.bottom - rect.top,
                is_minimized: IsIconic(hwnd).as_bool(),
            })
        }
    }

    pub fn list_windows() -> Result<Vec<WindowInfo>, String> {
        let mut windows: Vec<WindowInfo> = Vec::new();
        // SAFETY：collect 只在 EnumWindows 執行期間用這個指標
        unsafe { EnumWindows(Some(collect), LPARAM(&mut windows as *mut Vec<WindowInfo> as isize)) }.map_err(|e| format!("列不出視窗：{e}"))?;
        Ok(windows)
    }

    pub fn capture_window(window: &WindowInfo) -> Result<Frame, String> {
        let hwnd = HWND(window.handle as *mut c_void);
        capture(Region { left: window.left, top: window.top, width: window.width, height: window.height }, |memory| {
            // SAFETY：memory 是剛建好的相容 DC；PrintWindow 失敗就退回從螢幕複製
            if unsafe { PrintWindow(hwnd, memory, PW_RENDERFULLCONTENT) }.as_bool() {
                Ok(())
            } else {
                Err(())
            }
        })
    }

    pub fn capture_desktop() -> Result<Frame, String> {
        // SAFETY：只讀系統度量
        let region = unsafe { Region { left: GetSystemMetrics(SM_XVIRTUALSCREEN), top: GetSystemMetrics(SM_YVIRTUALSCREEN), width: GetSystemMetrics(SM_CXVIRTUALSCREEN), height: GetSystemMetrics(SM_CYVIRTUALSCREEN) } };
        capture(region, |_| Err(()))
    }

    struct Region {
        left: i32,
        top: i32,
        width: i32,
        height: i32,
    }

    /// 先試 draw_directly（直接畫進記憶體 DC），不行就從螢幕 DC 複製那塊區域（被擋住的部分會是別的視窗的內容）
    fn capture(region: Region, draw_directly: impl Fn(HDC) -> Result<(), ()>) -> Result<Frame, String> {
        let Region { left, top, width, height } = region;
        if width <= 0 || height <= 0 {
            return Err("視窗或螢幕的大小是 0，抓不到畫面".to_string());
        }
        // SAFETY：所有 GDI 物件都在這個函式內建立、用完釋放；buffer 大小是 寬×高×4，跟 GetDIBits 要的一致
        unsafe {
            let screen = GetDC(None);
            let memory = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, width, height);
            let previous = SelectObject(memory, bitmap.into());
            let is_drawn = draw_directly(memory).is_ok() || BitBlt(memory, 0, 0, width, height, Some(screen), left, top, SRCCOPY | CAPTUREBLT).is_ok();
            let mut info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: width, biHeight: -height, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() }, ..Default::default() };
            let mut bgra = vec![0u8; width as usize * height as usize * 4];
            let lines = if is_drawn { GetDIBits(memory, bitmap, 0, height as u32, Some(bgra.as_mut_ptr() as *mut c_void), &mut info, DIB_RGB_COLORS) } else { 0 };
            SelectObject(memory, previous);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(memory);
            ReleaseDC(None, screen);
            if lines == 0 {
                return Err("抓不到畫面（系統不讓擷取，或視窗剛關掉）".to_string());
            }
            Ok(Frame { origin: (left, top), width: width as u32, height: height as u32, bgra })
        }
    }
}

#[cfg(not(windows))]
pub(crate) mod sys {
    use super::{Frame, WindowInfo};

    const UNSUPPORTED: &str = "桌面截圖目前只支援 Windows";

    pub fn list_windows() -> Result<Vec<WindowInfo>, String> {
        Err(UNSUPPORTED.to_string())
    }

    pub fn capture_window(_window: &WindowInfo) -> Result<Frame, String> {
        Err(UNSUPPORTED.to_string())
    }

    pub fn capture_desktop() -> Result<Frame, String> {
        Err(UNSUPPORTED.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(handle: i64, title: &str, size: (i32, i32)) -> WindowInfo {
        WindowInfo { handle, title: title.to_string(), left: 0, top: 0, width: size.0, height: size.1, is_minimized: false }
    }

    fn gray_frame(width: u32, height: u32) -> Frame {
        // 每個像素的藍色分量記它的位置，裁切後才認得出拿到哪一塊
        let bgra = (0..width * height).flat_map(|at| [(at % 251) as u8, 0, 0, 255]).collect();
        Frame { origin: (100, 200), width, height, bgra }
    }

    #[test]
    fn crop_takes_the_right_block_and_shifts_the_origin() {
        let frame = gray_frame(10, 10);
        let (cropped, offset) = crop_frame(&frame, (2, 3, 4, 2)).unwrap();
        assert_eq!((cropped.width, cropped.height, offset, cropped.origin), (4, 2, (2, 3), (102, 203)));
        assert_eq!(cropped.bgra[0], (3 * 10 + 2) as u8);
        assert_eq!(cropped.bgra.len(), 4 * 2 * 4);
    }

    #[test]
    fn crop_is_clamped_to_the_frame_and_rejects_outside_regions() {
        let frame = gray_frame(10, 10);
        let (cropped, offset) = crop_frame(&frame, (-5, 8, 100, 100)).unwrap();
        assert_eq!((cropped.width, cropped.height, offset), (10, 2, (0, 8)));
        assert!(crop_frame(&frame, (20, 20, 5, 5)).is_err());
        assert!(crop_frame(&frame, (-9, 0, 5, 5)).is_err());
    }

    #[test]
    fn max_side_defaults_small_and_is_clamped() {
        assert_eq!(parse_max_side(&serde_json::json!({})), 1280);
        assert_eq!(parse_max_side(&serde_json::json!({ "max_side": 2000 })), 2000);
        assert_eq!(parse_max_side(&serde_json::json!({ "max_side": 99999 })), 2560);
        assert_eq!(parse_max_side(&serde_json::json!({ "max_side": 10 })), 320);
        // 預設把 4K 桌面縮到 1280 長邊
        assert_eq!(fit_size(3840, 2160, DEFAULT_MAX_SIDE_PX), (1280, 720));
    }

    #[test]
    fn region_args_and_auto_zoom() {
        assert_eq!(parse_area(&serde_json::json!({})), Ok(None));
        assert_eq!(parse_area(&serde_json::json!({ "region": { "x": 1.4, "y": 2, "width": 30, "height": 40 } })), Ok(Some((1, 2, 30, 40))));
        assert!(parse_area(&serde_json::json!({ "region": { "x": 1, "y": 2, "width": 0, "height": 40 } })).is_err());
        assert!(parse_area(&serde_json::json!({ "region": { "x": 1 } })).is_err());
        assert_eq!(auto_zoom(300, 100), 4.0);
        assert_eq!(auto_zoom(2000, 100), 1.0);
        assert_eq!(auto_zoom(600, 200), 2.0);
    }

    #[test]
    fn crop_and_zoom_convert_back_to_the_same_screen_point() {
        // 視窗在 (50, 60)，裁切從視窗內 (10, 20) 開始，放大 2 倍：圖上 (30, 40) → 螢幕 (50+10+15, 60+20+20)
        let origin = (50 + 10, 60 + 20);
        assert_eq!(to_screen((30.0, 40.0), origin, 2.0), (75, 100));
    }

    #[test]
    fn fit_size_keeps_ratio_and_only_shrinks() {
        assert_eq!(fit_size(1920, 1080, 2560), (1920, 1080));
        assert_eq!(fit_size(5120, 2880, 2560), (2560, 1440));
        assert_eq!(fit_size(1000, 5000, 2500), (500, 2500));
        assert_eq!(fit_size(0, 0, 2560), (0, 0));
    }

    #[test]
    fn screenshot_points_convert_back_to_screen_points() {
        assert_eq!(to_screen((100.0, 50.0), (10, 20), 1.0), (110, 70));
        assert_eq!(to_screen((100.0, 50.0), (-1920, 0), 0.5), (-1720, 100));
    }

    #[test]
    fn bgra_becomes_opaque_rgba() {
        assert_eq!(bgra_to_rgba(vec![1, 2, 3, 0, 10, 20, 30, 7]), vec![3, 2, 1, 255, 30, 20, 10, 255]);
    }

    #[test]
    fn title_must_match_exactly_one_window() {
        let windows = [window(1, "RKDevTool v3.18", (300, 200)), window(2, "rkdevtool 記錄", (800, 600)), window(3, "裝置管理員", (500, 500))];
        assert_eq!(pick_by_title(&windows, "裝置").map(|w| w.handle), Ok(3));
        assert_eq!(pick_by_title(&windows, "V3.18").map(|w| w.handle), Ok(1));
        let several = pick_by_title(&windows, "RKDEVTOOL").unwrap_err();
        assert!(several.contains("有 2 個") && several.contains("1｜RKDevTool") && several.contains("2｜rkdevtool"), "{several}");
        assert!(pick_by_title(&windows, "不存在").unwrap_err().contains("找不到"));
        assert!(pick_by_title(&windows, "  ").is_err());
    }

    #[test]
    fn window_list_marks_minimized_ones() {
        let minimized = WindowInfo { is_minimized: true, ..window(9, "Notepad", (10, 10)) };
        let text = windows_text(&[window(1, "A", (100, 50)), minimized]);
        assert!(text.contains("1｜A｜100×50 在 (0, 0)"));
        assert!(text.contains("9｜Notepad｜10×10 在 (0, 0)（已最小化）"));
        assert_eq!(windows_text(&[]), "（沒有可見的視窗）");
    }
}
