//! macOS 內建瀏覽器的截圖：WKWebView 的 takeSnapshot（browser.rs 的 capture_png 用）。

use std::ffi::c_void;

use block2::RcBlock;
use objc2::runtime::AnyObject;
use objc2::AnyThread;
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage};
use objc2_foundation::{NSDictionary, NSError};
use objc2_web_kit::WKWebView;

fn png_of(image: &NSImage) -> Option<Vec<u8>> {
    let tiff = image.TIFFRepresentation()?;
    let bitmap = NSBitmapImageRep::initWithData(NSBitmapImageRep::alloc(), &tiff)?;
    // SAFETY：沒有給任何屬性，不會有型別不對的值。
    let png = unsafe {
        bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::<_, AnyObject>::new())
    }?;
    Some(png.to_vec())
}

/// 截可視範圍，完成時在主執行緒呼叫 `done`。
///
/// # Safety
/// 要在主執行緒呼叫；`webview` 是還活著的 WKWebView（tauri 的 `PlatformWebview::inner`）。
pub unsafe fn take(webview: *mut c_void, done: impl Fn(Result<Vec<u8>, String>) + 'static) {
    // SAFETY：呼叫端保證。
    let Some(webview) = (unsafe { webview.cast::<WKWebView>().as_ref() }) else {
        return done(Err("找不到網頁".to_owned()));
    };
    let handler = RcBlock::new(move |image: *mut NSImage, error: *mut NSError| {
        // SAFETY：WebKit 給的是有效物件或 nil，在這個回呼期間都活著。
        let (image, error) = unsafe { (image.as_ref(), error.as_ref()) };
        done(match (image, error) {
            (Some(image), _) => png_of(image).ok_or_else(|| "截圖轉不成 PNG".to_owned()),
            (None, Some(error)) => Err(format!("截圖失敗：{}", error.localizedDescription())),
            (None, None) => Err("截圖失敗".to_owned()),
        });
    });
    // SAFETY：在主執行緒；沒給設定就是整個可視範圍。
    unsafe { webview.takeSnapshotWithConfiguration_completionHandler(None, &handler) };
}
