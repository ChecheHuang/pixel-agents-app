//! 手機即時取景：手機（https 頁）把相機畫面用 WebRTC 直接傳給小黑工作室的主視窗（WebView2 本身就是 Chromium，
//! 不需要在 Rust 裡放 WebRTC 函式庫），主視窗右下角的小窗即時顯示；Claude 要畫面時，是向小黑工作室要，
//! 由主視窗從正在播的影片擷取一張（見 lan.rs 的 camera_snapshot 與 phone-camera.js）。
//!
//! 這支只做「信箱」：WebRTC 連線前，雙方要交換各自的連線資訊（SDP，區網內不需要 STUN，ICE 候選位址都已經含在 SDP 裡）——
//! 1. 手機 POST /api/camera/offer → 存起來，同時通知主視窗（lan.rs）
//! 2. 主視窗回 answer（Tauri 指令 phone_camera_answer）→ 存起來
//! 3. 手機長輪詢 GET /api/camera/answer 拿到 answer，連線建立；之後影像直接在手機與主視窗之間走，不經過 Rust
//! 一次只有一個連線（session）：手機重開取景、任一邊停止都會換 session，舊的等待會被放走。

use std::{
    sync::{Condvar, LazyLock, Mutex, MutexGuard},
    time::Duration,
};

/// 手機每次長輪詢最多等這麼久；沒事就回「還沒」，手機立刻再問
pub(crate) const POLL_WAIT: Duration = Duration::from_secs(15);
/// 連線資訊（SDP）的長度上限；Chrome 的影片 offer 通常 5～10 KB
pub(crate) const MAX_SDP_BYTES: usize = 64 * 1024;

#[derive(Default)]
struct State {
    // 第幾次連線；0 是還沒有人開過。每次新的 offer、每次結束都加一
    session: u64,
    // 還沒有人回 answer 的 offer（主視窗剛載入時用來補問）
    offer: Option<String>,
    answer: Option<String>,
    is_open: bool,
}

pub(crate) struct Mailbox {
    state: Mutex<State>,
    changed: Condvar,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Waited {
    Ready(String),
    Pending,
    /// 這次連線已經結束或被新的取代了
    Gone,
}

pub(crate) static MAILBOX: LazyLock<Mailbox> = LazyLock::new(|| Mailbox { state: Mutex::new(State::default()), changed: Condvar::new() });

fn locked(mutex: &Mutex<State>) -> MutexGuard<'_, State> {
    // 持鎖的執行緒 panic 不代表資料壞了（只有簡單的欄位），繼續用
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// SDP 是文字格式，第一行固定是 "v=0"；不是就不收，免得把亂資料交給主視窗
pub(crate) fn is_sdp(text: &str) -> bool {
    text.len() <= MAX_SDP_BYTES && text.starts_with("v=0")
}

impl Mailbox {
    /// 手機開了新的取景：換一個新的 session，回傳它的編號；舊的連線與等待作廢
    pub(crate) fn offer(&self, sdp: String) -> u64 {
        let mut state = locked(&self.state);
        state.session += 1;
        state.offer = Some(sdp);
        state.answer = None;
        state.is_open = true;
        self.changed.notify_all();
        state.session
    }

    /// 還沒回 answer 的 offer（主視窗剛載入、錯過通知時補問）
    pub(crate) fn pending_offer(&self) -> Option<(u64, String)> {
        let state = locked(&self.state);
        state.offer.clone().filter(|_| state.is_open && state.answer.is_none()).map(|sdp| (state.session, sdp))
    }

    /// 主視窗回的 answer；對不上目前的 session（手機已經重開或結束）就拒絕
    pub(crate) fn answer(&self, session: u64, sdp: String) -> Result<(), String> {
        let mut state = locked(&self.state);
        if !state.is_open || state.session != session {
            return Err("這次取景已經結束了".into());
        }
        state.offer = None;
        state.answer = Some(sdp);
        self.changed.notify_all();
        Ok(())
    }

    /// 手機等主視窗的 answer（長輪詢）
    pub(crate) fn wait_answer(&self, session: u64, wait: Duration) -> Waited {
        let state = locked(&self.state);
        let (state, _) = self
            .changed
            .wait_timeout_while(state, wait, |state| state.is_open && state.session == session && state.answer.is_none())
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match (&state.answer, state.is_open && state.session == session) {
            (Some(answer), true) => Waited::Ready(answer.clone()),
            (_, true) => Waited::Pending,
            (_, false) => Waited::Gone,
        }
    }

    /// 連線建立後，手機用這個等「電腦那邊停止了」；回傳 true＝已經結束
    pub(crate) fn wait_gone(&self, session: u64, wait: Duration) -> bool {
        let state = locked(&self.state);
        let (state, _) = self.changed.wait_timeout_while(state, wait, |state| state.is_open && state.session == session).unwrap_or_else(|poisoned| poisoned.into_inner());
        !(state.is_open && state.session == session)
    }

    /// 任一邊停止、或關掉手機連線：結束這次，等待中的都放走
    pub(crate) fn close(&self) {
        let mut state = locked(&self.state);
        state.session += 1;
        state.offer = None;
        state.answer = None;
        state.is_open = false;
        self.changed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::Arc, time::Instant};

    const SHORT: Duration = Duration::from_millis(200);
    const SDP: &str = "v=0\r\no=- 1 2 IN IP4 127.0.0.1\r\n";

    #[test]
    fn only_sdp_text_of_a_sane_size_is_accepted() {
        assert!(is_sdp(SDP));
        assert!(!is_sdp("hello"));
        assert!(!is_sdp(""));
        assert!(!is_sdp(&format!("v=0\r\n{}", "a".repeat(MAX_SDP_BYTES))));
    }

    #[test]
    fn an_answer_reaches_the_waiting_phone() {
        let mailbox = Arc::new(Mailbox { state: Mutex::new(State::default()), changed: Condvar::new() });
        let session = mailbox.offer(SDP.into());
        let phone = {
            let mailbox = mailbox.clone();
            std::thread::spawn(move || mailbox.wait_answer(session, Duration::from_secs(5)))
        };
        std::thread::sleep(Duration::from_millis(50));
        mailbox.answer(session, "v=0 answer".into()).unwrap();
        assert_eq!(phone.join().unwrap(), Waited::Ready("v=0 answer".into()));
    }

    #[test]
    fn waiting_without_an_answer_just_times_out() {
        let mailbox = Mailbox { state: Mutex::new(State::default()), changed: Condvar::new() };
        let session = mailbox.offer(SDP.into());
        assert_eq!(mailbox.wait_answer(session, SHORT), Waited::Pending);
    }

    #[test]
    fn a_pending_offer_can_be_picked_up_until_it_is_answered() {
        let mailbox = Mailbox { state: Mutex::new(State::default()), changed: Condvar::new() };
        assert_eq!(mailbox.pending_offer(), None);
        let session = mailbox.offer(SDP.into());
        assert_eq!(mailbox.pending_offer(), Some((session, SDP.to_string())));
        mailbox.answer(session, "v=0 answer".into()).unwrap();
        assert_eq!(mailbox.pending_offer(), None, "回過 answer 就不用再補問");
    }

    #[test]
    fn a_newer_offer_makes_the_old_session_stale() {
        let mailbox = Mailbox { state: Mutex::new(State::default()), changed: Condvar::new() };
        let old = mailbox.offer(SDP.into());
        let new = mailbox.offer(SDP.into());
        assert_ne!(old, new);
        assert!(mailbox.answer(old, "v=0 answer".into()).is_err(), "手機已經重開了，舊的 answer 不收");
        assert_eq!(mailbox.wait_answer(old, SHORT), Waited::Gone);
        assert!(mailbox.answer(new, "v=0 answer".into()).is_ok());
    }

    #[test]
    fn closing_releases_every_waiter_and_refuses_late_answers() {
        let mailbox = Arc::new(Mailbox { state: Mutex::new(State::default()), changed: Condvar::new() });
        let session = mailbox.offer(SDP.into());
        let watcher = {
            let mailbox = mailbox.clone();
            std::thread::spawn(move || mailbox.wait_gone(session, Duration::from_secs(10)))
        };
        std::thread::sleep(Duration::from_millis(100));
        let started = Instant::now();
        mailbox.close();
        assert!(watcher.join().unwrap());
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(mailbox.answer(session, "v=0 answer".into()).is_err());
        assert_eq!(mailbox.pending_offer(), None);
    }

    #[test]
    fn watching_a_live_session_times_out_as_not_gone() {
        let mailbox = Mailbox { state: Mutex::new(State::default()), changed: Condvar::new() };
        let session = mailbox.offer(SDP.into());
        assert!(!mailbox.wait_gone(session, SHORT));
    }
}
