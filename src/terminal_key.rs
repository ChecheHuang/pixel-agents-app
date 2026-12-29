//! PDF 檢視器（檔案面板的 .pdf 與轉成 PDF 的 Office 檔）是 WebView2 內建的跨來源畫面：焦點在裡面時
//! 按鍵網頁完全收不到。用 WebView2 的快速鍵事件攔 Ctrl+`（顯示／隱藏終端機），交給 git.js。

#[cfg(windows)]
pub fn listen(window: &tauri::WebviewWindow) {
    use webview2_com::{
        AcceleratorKeyPressedEventHandler,
        Microsoft::Web::WebView2::Win32::{COREWEBVIEW2_KEY_EVENT_KIND, COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN, COREWEBVIEW2_PHYSICAL_KEY_STATUS},
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyState, VIRTUAL_KEY, VK_CONTROL, VK_LWIN, VK_MENU, VK_OEM_3, VK_RWIN, VK_SHIFT};

    let page = window.clone();
    let result = window.with_webview(move |platform| {
        let handler = AcceleratorKeyPressedEventHandler::create(Box::new(move |_, args| {
            let Some(args) = args else { return Ok(()) };
            let mut kind = COREWEBVIEW2_KEY_EVENT_KIND::default();
            let mut key = 0u32;
            let mut status = COREWEBVIEW2_PHYSICAL_KEY_STATUS::default();
            unsafe {
                args.KeyEventKind(&mut kind)?;
                args.VirtualKey(&mut key)?;
                args.PhysicalKeyStatus(&mut status)?;
            }
            let is_down = |vk: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(vk.0)) } < 0;
            let is_toggle = key == u32::from(VK_OEM_3.0)
                && kind == COREWEBVIEW2_KEY_EVENT_KIND_KEY_DOWN
                && !status.WasKeyDown.as_bool()
                && is_down(VK_CONTROL)
                && ![VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN].into_iter().any(is_down);
            // 不 SetHandled：焦點在網頁上時按鍵照常進 DOM，git.js 只在焦點是 PDF 檢視器時才理這一下，不會切兩次
            if is_toggle {
                let _ = page.eval("window.__paPdfTerminalKey?.()");
            }
            Ok(())
        }));
        let mut token = 0i64;
        if let Err(error) = unsafe { platform.controller().add_AcceleratorKeyPressed(&handler, &mut token) } {
            eprintln!("[terminal-key] 註冊快速鍵事件失敗：{error}");
        }
    });
    if let Err(error) = result {
        eprintln!("[terminal-key] 拿不到主視窗的 webview：{error}");
    }
}
