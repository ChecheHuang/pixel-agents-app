//! 彈到 app 外面的辦公室視窗：主畫面用 `window.open` 開，兩邊同一個 JavaScript 環境，
//! 畫面與互動都由主畫面的程式直接畫進去（OfficeWindow.tsx），子視窗自己不載入任何東西、也不能呼叫指令。
use tauri::webview::{NewWindowFeatures, NewWindowResponse};
use tauri::{AppHandle, Manager, Url, WebviewUrl, WebviewWindowBuilder, Wry};

const LABEL: &str = "office-window";

/// 主視窗要開新視窗：只接手辦公室那個空白頁，其他照 WebView2 原本的做法
pub fn on_new_window(app: &AppHandle, url: Url, features: NewWindowFeatures) -> NewWindowResponse<Wry> {
    if url.as_str() != "about:blank" || features.size().is_none() {
        return NewWindowResponse::Allow;
    }
    let builder = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::External(url))
        .window_features(features)
        .title("子母畫面 — 工坊")
        .always_on_top(true)
        // 最大化會破壞固定比例
        .maximizable(false)
        .on_navigation(|url| url.scheme() == "about");
    #[cfg(windows)]
    let builder = match crate::dev_cdp::browser_args() {
        Some(args) => builder.additional_browser_args(&args),
        None => builder,
    };
    match builder.build() {
        Ok(window) => {
            #[cfg(not(target_os = "macos"))]
            let _ = window.remove_menu();
            #[cfg(windows)]
            crate::browser::close_with_page(&window);
            NewWindowResponse::Create { window }
        }
        Err(error) => {
            eprintln!("[office-window] 開不了視窗：{error}");
            NewWindowResponse::Deny
        }
    }
}

/// 縮到比這還窄就點不到人了（實體像素）
#[cfg(windows)]
const MIN_WIDTH_PX: i32 = 240;

/// 寬 ÷ 高（f64 的位元）；0 代表還不知道、先不限制
#[cfg(windows)]
static ASPECT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// 視窗只能照這個長寬比縮放（畫面部分，不含標題列與邊框）
#[tauri::command]
pub async fn office_window_aspect(app: AppHandle, aspect: f64) {
    #[cfg(windows)]
    {
        let Some(window) = app.get_webview_window(LABEL) else {
            return;
        };
        if !aspect.is_finite() || aspect <= 0.0 {
            return;
        }
        ASPECT.store(aspect.to_bits(), std::sync::atomic::Ordering::SeqCst);
        // 現在的大小先調成這個比例
        if let Ok(size) = window.inner_size() {
            let height = (f64::from(size.width) / aspect).round() as u32;
            let _ = window.set_size(tauri::PhysicalSize::new(size.width, height));
        }
        // 掛鉤要在視窗自己的執行緒上掛
        let target = window.clone();
        if let Err(error) = app.run_on_main_thread(move || lock_resize(&target)) {
            eprintln!("[office-window] 鎖不住長寬比：{error}");
        }
    }
    #[cfg(target_os = "macos")]
    {
        let Some(window) = app.get_webview_window(LABEL) else {
            return;
        };
        if !aspect.is_finite() || aspect <= 0.0 {
            return;
        }
        // NSWindow 只能在主執行緒上動
        let target = window.clone();
        if let Err(error) = app.run_on_main_thread(move || lock_aspect_mac(&target, aspect)) {
            eprintln!("[office-window] 鎖不住長寬比：{error}");
        }
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = (app, aspect);
}

/// NSSize 的編碼（兩個 f64 的結構）。自己宣告，免得為了一個結構多開 objc2-foundation 的 feature
#[cfg(target_os = "macos")]
#[repr(C)]
struct AspectSize {
    width: f64,
    height: f64,
}

#[cfg(target_os = "macos")]
unsafe impl objc2::Encode for AspectSize {
    const ENCODING: objc2::Encoding = objc2::Encoding::Struct("CGSize", &[objc2::Encoding::Double, objc2::Encoding::Double]);
}

/// 請 macOS 把視窗的畫面部分（不含標題列）鎖成這個長寬比，現在的大小也先調成這個比例
#[cfg(target_os = "macos")]
fn lock_aspect_mac(window: &tauri::WebviewWindow<Wry>, aspect: f64) {
    let Ok(ns_window) = window.ns_window() else { return };
    let size = AspectSize { width: aspect * 1000.0, height: 1000.0 };
    // SAFETY: ns_window 是這個視窗的 NSWindow 指標，在主執行緒上呼叫；setContentAspectRatio 只吃一個 NSSize
    unsafe {
        let ns_window = &*(ns_window as *const objc2::runtime::AnyObject);
        let _: () = objc2::msg_send![ns_window, setContentAspectRatio: size];
    }
    if let (Ok(size), Ok(scale)) = (window.inner_size(), window.scale_factor()) {
        let logical = size.to_logical::<f64>(scale);
        let _ = window.set_size(tauri::LogicalSize::new(logical.width, (logical.width / aspect).round()));
    }
}

/// 拖邊框時的外框（左、上、右、下）
#[cfg(windows)]
#[derive(Debug, Clone, Copy, PartialEq)]
struct Frame {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

/// 把使用者正在拉的外框修成指定比例。`edge` 是 Windows 的 WMSZ_*：拉上下邊時以高度為準，其他以寬度為準；
/// `chrome` 是外框比畫面多出的寬高（標題列與邊框）。
#[cfg(windows)]
fn constrain(frame: Frame, edge: u32, chrome: (i32, i32), aspect: f64) -> Frame {
    const TOP: u32 = 3;
    const TOP_LEFT: u32 = 4;
    const TOP_RIGHT: u32 = 5;
    const BOTTOM: u32 = 6;
    let is_height_driven = edge == TOP || edge == BOTTOM;
    let wanted = if is_height_driven {
        (f64::from(frame.bottom - frame.top - chrome.1) * aspect).round() as i32
    } else {
        frame.right - frame.left - chrome.0
    };
    let width = wanted.max(MIN_WIDTH_PX);
    let height = (f64::from(width) / aspect).round() as i32;
    let (outer_width, outer_height) = (width + chrome.0, height + chrome.1);
    // 沒被拉的那一邊不動
    let is_from_left = matches!(edge, 1 | TOP_LEFT | 7);
    let is_from_top = matches!(edge, TOP | TOP_LEFT | TOP_RIGHT);
    let left = if is_from_left { frame.right - outer_width } else { frame.left };
    let top = if is_from_top { frame.bottom - outer_height } else { frame.top };
    Frame { left, top, right: left + outer_width, bottom: top + outer_height }
}

#[cfg(windows)]
fn lock_resize(window: &tauri::WebviewWindow<Wry>) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Shell::SetWindowSubclass;
    let Ok(hwnd) = window.hwnd() else { return };
    // 同一個函式與編號重複掛只是更新，不會疊
    let _ = unsafe { SetWindowSubclass(HWND(hwnd.0), Some(on_message), 1, 0) };
}

#[cfg(windows)]
unsafe extern "system" fn on_message(
    hwnd: windows::Win32::Foundation::HWND,
    message: u32,
    wparam: windows::Win32::Foundation::WPARAM,
    lparam: windows::Win32::Foundation::LPARAM,
    _id: usize,
    _data: usize,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::Foundation::{LRESULT, RECT};
    use windows::Win32::UI::Shell::{DefSubclassProc, RemoveWindowSubclass};
    use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, GetWindowRect, WM_NCDESTROY, WM_SIZING};

    let aspect = f64::from_bits(ASPECT.load(std::sync::atomic::Ordering::SeqCst));
    if message == WM_SIZING && aspect > 0.0 {
        let (mut outer, mut client) = (RECT::default(), RECT::default());
        if GetWindowRect(hwnd, &mut outer).is_ok() && GetClientRect(hwnd, &mut client).is_ok() {
            let chrome = (outer.right - outer.left - client.right, outer.bottom - outer.top - client.bottom);
            let dragged = &mut *(lparam.0 as *mut RECT);
            let next = constrain(
                Frame { left: dragged.left, top: dragged.top, right: dragged.right, bottom: dragged.bottom },
                wparam.0 as u32,
                chrome,
                aspect,
            );
            *dragged = RECT { left: next.left, top: next.top, right: next.right, bottom: next.bottom };
            return LRESULT(1);
        }
    }
    if message == WM_NCDESTROY {
        let _ = RemoveWindowSubclass(hwnd, Some(on_message), 1);
    }
    DefSubclassProc(hwnd, message, wparam, lparam)
}

/// 主視窗關掉時一起關：畫面是主畫面畫的，留著只會是一個不會動的空殼
pub fn close(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LABEL) {
        let _ = window.close();
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::{constrain, Frame};

    const CHROME: (i32, i32) = (16, 40);

    #[test]
    fn dragging_a_side_keeps_the_ratio_and_the_opposite_edge() {
        let dragged = Frame { left: 100, top: 100, right: 916, bottom: 500 };
        // 右邊拉寬到畫面 800：高度跟著變 400，左上不動
        assert_eq!(constrain(dragged, 2, CHROME, 2.0), Frame { left: 100, top: 100, right: 916, bottom: 540 });
        // 左上角拉：右下不動
        assert_eq!(constrain(dragged, 4, CHROME, 2.0), Frame { left: 100, top: 60, right: 916, bottom: 500 });
    }

    #[test]
    fn dragging_top_or_bottom_follows_the_height_and_stops_at_a_minimum() {
        let dragged = Frame { left: 0, top: 0, right: 316, bottom: 340 };
        assert_eq!(constrain(dragged, 6, CHROME, 2.0), Frame { left: 0, top: 0, right: 616, bottom: 340 });
        let tiny = Frame { left: 0, top: 0, right: 50, bottom: 50 };
        assert_eq!(constrain(tiny, 2, CHROME, 2.0), Frame { left: 0, top: 0, right: 256, bottom: 160 });
    }
}
