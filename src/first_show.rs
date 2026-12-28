//! 主視窗第一次出現時不要「先小後大」閃一下（Windows）。
//! 底層（tao）建立最大化的視窗時，會先用一般大小露出來、十幾毫秒後才放大。先隱藏再顯示雖然不閃，
//! 但要等 WebView2 建好（慢的時候好幾秒）才看得到視窗，會像沒開起來。
//! 所以改成一開始就用整個工作區的大小建立，放大前後一樣大；「還原」時的大小另外補回去。

use tauri::{window::Monitor, WebviewWindow};
use windows::Win32::{
    Foundation::{HWND, RECT},
    UI::WindowsAndMessaging::{
        GetWindowPlacement, SetWindowPlacement, SetWindowPos, HWND_BOTTOM, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_SHOWWINDOW, WINDOWPLACEMENT,
    },
};

/// 視窗外框的大小（標題列、看不見的邊）：扣掉它，整個視窗才會剛好是工作區大小。差幾個像素看不出來
const FRAME_WIDTH: f64 = 16.0;
const FRAME_HEIGHT: f64 = 39.0;

/// 位置與內容大小（邏輯像素），給 WebviewWindowBuilder 用
#[derive(Debug, PartialEq)]
pub struct Bounds {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// 螢幕的工作區（扣掉工作列；實際像素）
#[derive(Clone, Copy)]
struct WorkArea {
    x: i32,
    y: i32,
    width: u32,
    height: u32,
}

fn work_area_of(monitor: &Monitor) -> WorkArea {
    let area = monitor.work_area();
    WorkArea { x: area.position.x, y: area.position.y, width: area.size.width, height: area.size.height }
}

fn filling(area: WorkArea, scale: f64) -> Bounds {
    Bounds { x: f64::from(area.x) / scale, y: f64::from(area.y) / scale, width: f64::from(area.width) / scale - FRAME_WIDTH, height: f64::from(area.height) / scale - FRAME_HEIGHT }
}

/// 還原後的視窗（實際像素，座標以工作區左上角為原點）：置中，比工作區大就縮到放得下
fn restored(area: WorkArea, scale: f64, (width, height): (f64, f64)) -> RECT {
    let fit = |wanted: f64, frame: f64, limit: u32| (((wanted + frame) * scale).round() as i32).min(limit as i32);
    let (width, height) = (fit(width, FRAME_WIDTH, area.width), fit(height, FRAME_HEIGHT, area.height));
    let (left, top) = ((area.width as i32 - width) / 2, (area.height as i32 - height) / 2);
    RECT { left, top, right: left + width, bottom: top + height }
}

pub fn full_bounds(monitor: &Monitor) -> Bounds {
    filling(work_area_of(monitor), monitor.scale_factor())
}

/// 把「還原」時的大小設回 size（邏輯像素）。失敗只影響還原後的大小，不擋啟動
pub fn set_restored_size(window: &WebviewWindow, monitor: &Monitor, size: (f64, f64)) {
    let Ok(handle) = window.hwnd() else { return };
    let handle = HWND(handle.0 as _);
    let mut placement = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    // SAFETY: handle 是剛建好的主視窗，placement 的 length 已填好
    unsafe {
        if let Err(e) = GetWindowPlacement(handle, &mut placement) {
            return eprintln!("[視窗] 讀不到還原大小：{e}");
        }
        placement.rcNormalPosition = restored(work_area_of(monitor), monitor.scale_factor(), size);
        if let Err(e) = SetWindowPlacement(handle, &placement) {
            eprintln!("[視窗] 設不了還原大小：{e}");
        }
    }
}

/// 把先隱藏著建好的視窗顯示在所有視窗後面，不搶焦點（開發版自動驗收用，見 dev_cdp.rs）。
/// 先顯示再往後排會在最上面閃一下，所以顯示與排到最後要在同一次呼叫裡做
pub fn show_behind(window: &WebviewWindow) {
    let Ok(handle) = window.hwnd() else { return };
    // SAFETY: handle 是剛建好的主視窗；只改顯示狀態與前後順序，不動位置與大小
    let shown = unsafe { SetWindowPos(HWND(handle.0 as _), Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW) };
    if let Err(e) = shown {
        eprintln!("[視窗] 沒辦法開在背景，改成一般顯示：{e}");
        let _ = window.show();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL_HD: WorkArea = WorkArea { x: 0, y: 0, width: 1920, height: 1032 };

    #[test]
    fn first_size_fills_the_work_area_in_logical_pixels() {
        assert_eq!(filling(FULL_HD, 1.0), Bounds { x: 0.0, y: 0.0, width: 1904.0, height: 993.0 });
        let scaled = filling(WorkArea { x: -2560, y: 0, width: 2560, height: 1380 }, 1.25);
        assert_eq!((scaled.x, scaled.width), (-2048.0, 2032.0));
    }

    #[test]
    fn restored_window_is_centered_and_never_larger_than_the_work_area() {
        assert_eq!(restored(FULL_HD, 1.0, (1100.0, 760.0)), RECT { left: 402, top: 116, right: 1518, bottom: 915 });
        let small = restored(WorkArea { x: 0, y: 0, width: 1024, height: 700 }, 1.0, (1100.0, 760.0));
        assert_eq!((small.left, small.top, small.right, small.bottom), (0, 0, 1024, 700));
    }
}
