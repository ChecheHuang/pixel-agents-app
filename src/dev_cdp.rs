//! 開發版的 CDP 除錯埠（自動驗收、量效能用）：設 `PIXEL_AGENTS_CDP_PORT=9333` 再開開發版。
//!
//! 以前是用環境變數 `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS` 帶 `--remote-debugging-port`。新版 WebView2 不認了
//! （2026-12-28 實測 runtime 159：參數有帶到瀏覽器程序，但埠沒有開），只有建 webview 時由程式給的參數才算數。
//! 同一個 WebView2 資料夾裡每個 webview 的參數要一樣，不然後建的會建不起來，所以建 webview 的地方都要套 `browser_args`。
//!
//! 只在開發版有作用：正式版開著除錯埠，等於讓這台電腦上任何程式都能操控工坊。
//!
//! 另外 `PIXEL_AGENTS_DEV_BACKGROUND=1`：開發版開在所有視窗後面、不搶焦點（見 `first_show::show_behind`），
//! 自動驗收反覆重開時才不會打斷使用者手上的事。

pub const PORT_ENV: &str = "PIXEL_AGENTS_CDP_PORT";
pub const BACKGROUND_ENV: &str = "PIXEL_AGENTS_DEV_BACKGROUND";

/// wry 自己會帶的參數（wry 0.58 的 webview2/mod.rs）。我們一給參數就整組取代它的，所以要照抄，行為才不會變
const WRY_DEFAULT_ARGS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required";

/// 埠號不是 1～65535 的數字就當作沒設
fn browser_args_for(port: &str) -> Option<String> {
    let port = port.trim().parse::<u16>().ok().filter(|port| *port != 0)?;
    Some(format!("{WRY_DEFAULT_ARGS} --remote-debugging-port={port}"))
}

/// 要給每個 webview 的瀏覽器參數；沒設除錯埠、或不是開發版時是 None（照 wry 的預設）
pub fn browser_args() -> Option<String> {
    if !cfg!(debug_assertions) {
        return None;
    }
    std::env::var(PORT_ENV).ok().and_then(|port| browser_args_for(&port))
}

/// 開發版要不要開在背景（不跳到前面）
pub fn opens_in_background() -> bool {
    cfg!(debug_assertions) && std::env::var(BACKGROUND_ENV).is_ok_and(|value| value == "1")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 有埠號就在_wry_預設參數後面加上除錯埠() {
        assert_eq!(
            browser_args_for("9333").as_deref(),
            Some("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required --remote-debugging-port=9333")
        );
        assert!(browser_args_for(" 9333 ").is_some());
    }

    #[test]
    fn 不是埠號就當作沒設_不會把別的參數帶進去() {
        assert_eq!(browser_args_for(""), None);
        assert_eq!(browser_args_for("0"), None);
        assert_eq!(browser_args_for("70000"), None);
        assert_eq!(browser_args_for("9333 --no-sandbox"), None);
    }
}
