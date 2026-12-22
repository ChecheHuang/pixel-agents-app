//! Rust 擁有的狀態變了，通知主畫面「重新來問」：在主畫面 eval 一個 `window.__paXxxChanged?.()`，頁面收到後自己呼叫對應的查詢指令。
//! 跟 pages.rs 的 `__paPagesChanged` 同一套做法，只是把「合併」收成共用的：
//! 狀態常常一次變好幾下（開一個分頁＝建立、載入完、標題變），頁面只要重問一次，所以同一種通知在 COALESCE 內只送一次。
//! 頁面當下沒在聽（還在載入、重新整理中）也沒關係：每支頁面腳本載入時都會先問一次目前的狀態，不靠通知補資料。

use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tauri::{AppHandle, Manager};

/// 等多久再送：夠把同一瞬間的好幾次變動併成一次，又短到人看不出延遲
const COALESCE: Duration = Duration::from_millis(50);

pub struct PageNotice {
    script: &'static str,
    is_pending: AtomicBool,
}

impl PageNotice {
    pub const fn new(script: &'static str) -> Self {
        Self { script, is_pending: AtomicBool::new(false) }
    }

    /// 排一次通知；已經排了還沒送出就不再排
    pub fn send(&'static self, app: &AppHandle) {
        if !self.claim() {
            return;
        }
        let app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(COALESCE);
            // 先放開再送：送出之後才發生的變動要能再排一次，頁面才不會漏掉最後的狀態
            self.release();
            if let Some(main) = app.get_webview(crate::MAIN_WINDOW) {
                let _ = main.eval(self.script);
            }
        });
    }

    /// 回傳這次要不要真的排（純狀態操作，給測試）
    fn claim(&self) -> bool {
        !self.is_pending.swap(true, Ordering::SeqCst)
    }

    fn release(&self) {
        self.is_pending.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_in_a_burst_are_sent_once() {
        let notice = PageNotice::new("window.__paTest?.()");
        assert!(notice.claim(), "第一次要排");
        assert!(!notice.claim(), "還沒送出前再來的併進同一次");
        assert!(!notice.claim());
        notice.release();
        assert!(notice.claim(), "送出之後的變動要再排一次");
    }
}
