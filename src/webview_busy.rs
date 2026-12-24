//! 上一個工坊被強制結束（工作管理員、當機、更新）後，它的 WebView2 程序會殘留十幾秒，這段時間同一個資料夾建不了新的
//! webview（ERROR_BUSY）。以前程式就直接結束，使用者看到的是「點了沒反應，再點一次才開」。
//! Tauri 的視窗產生器用過就不能再用，所以不在原地重試，而是等一下再把自己重開一次。這時內建 server 還沒開、
//! 自己也還沒進 kill-on-close 的 Job（見 backend.rs），新開的程序不會跟著結束。

use std::time::Duration;

/// Windows 的 ERROR_BUSY 包成 HRESULT；WebView2 的錯誤只拿得到文字
const BUSY_CODE: &str = "0x800700AA";
const RETRY_ENV: &str = "PA_WEBVIEW_RETRY";
/// 殘留實測十幾秒；留一點餘裕
const MAX_RETRIES: u32 = 25;
const RETRY_DELAY: Duration = Duration::from_secs(1);

/// 第幾次重開（純計算）：不是「使用中」、或已經試太多次就是 None
fn next_attempt(error: &str, previous: Option<&str>) -> Option<u32> {
    let tried = previous.and_then(|count| count.parse::<u32>().ok()).unwrap_or(0);
    (error.contains(BUSY_CODE) && tried < MAX_RETRIES).then_some(tried + 1)
}

/// 建視窗失敗時呼叫。能再試就等一下、重開自己並結束這個程序（不會回來）；會回來就是不能再試，由呼叫端照原本的錯誤處理
pub fn retry_later(error: &tauri::Error) {
    let Some(attempt) = next_attempt(&error.to_string(), std::env::var(RETRY_ENV).ok().as_deref()) else { return };
    std::thread::sleep(RETRY_DELAY);
    eprintln!("[main] 上一個工坊的 WebView2 還沒結束，重開（第 {attempt} 次）");
    let reopened = std::env::current_exe()
        .and_then(|exe| std::process::Command::new(exe).args(std::env::args_os().skip(1)).env(RETRY_ENV, attempt.to_string()).spawn());
    if let Err(e) = reopened {
        eprintln!("[main] 重開失敗：{e}");
        return;
    }
    crate::instances::unregister();
    std::process::exit(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_busy_webview_is_retried_and_not_forever() {
        let busy = "WebView2 error: WindowsError(Error { code: HRESULT(0x800700AA), message: \"使用中\" })";
        assert_eq!(next_attempt(busy, None), Some(1));
        assert_eq!(next_attempt(busy, Some("3")), Some(4));
        assert_eq!(next_attempt(busy, Some(&MAX_RETRIES.to_string())), None);
        assert_eq!(next_attempt("找不到 WebView2", None), None);
    }
}
