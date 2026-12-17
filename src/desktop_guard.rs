//! 桌面操作的安全機制：agent 執行 desktop_input／desktop_watch 期間，使用者隨時能叫停。
//! - Esc 連按兩下：中止這一批（agent 自己送的 Esc 不算，見 `mark_self_input`）
//! - 使用者自己動了滑鼠（游標不在 agent 上一步放的位置）：中止這一批，免得兩邊搶同一支滑鼠
//! - 同一時間只准一批會動滑鼠鍵盤的操作（兩個 agent 同時開車會互相打架）
//! 常駐成本為 0：只在批次執行期間開一條 25 毫秒一次的偵測執行緒，批次結束（Guard 被丟掉）就停。
//! 純計算（連按判斷、游標位移判斷）跟碰系統的部分（`sys`）分開，前者有單元測試。

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

const POLL_INTERVAL: Duration = Duration::from_millis(25);
// 兩次按下 Esc 相隔多久內算「連按兩下」
const DOUBLE_PRESS_WINDOW: Duration = Duration::from_millis(700);
// agent 自己送完按鍵後的這段時間內，Esc 不算使用者按的（送出去的按鍵要一小段時間才在系統按鍵狀態裡消失）
const SELF_INPUT_GRACE_MS: u64 = 250;
// 游標位置跟 agent 放的位置差幾像素內算同一點（縮放換算會有四捨五入的誤差）
const CURSOR_TOLERANCE_PX: i32 = 4;

pub(crate) const STOPPED_BY_ESC: &str = "使用者按了 Esc 兩下，已中止";

static IS_BUSY: AtomicBool = AtomicBool::new(false);
static SELF_INPUT_UNTIL_MS: AtomicU64 = AtomicU64::new(0);
static CLOCK_START: OnceLock<Instant> = OnceLock::new();

fn now_ms() -> u64 {
    CLOCK_START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// agent 要送按鍵（可能是 Esc）之前呼叫：接下來一小段時間內的 Esc 是 agent 自己的，不算使用者按的
pub(crate) fn mark_self_input() {
    SELF_INPUT_UNTIL_MS.store(now_ms() + SELF_INPUT_GRACE_MS, Ordering::Relaxed);
}

/// 游標現在的位置跟 agent 上一步放的位置差太多＝使用者自己動了滑鼠（純計算）
pub(crate) fn has_user_moved(expected: (i32, i32), actual: (i32, i32)) -> bool {
    (expected.0 - actual.0).abs() > CURSOR_TOLERANCE_PX || (expected.1 - actual.1).abs() > CURSOR_TOLERANCE_PX
}

/// 偵測 Esc 連按兩下的狀態（純計算：每輪給「現在是不是按著」與「是不是 agent 自己送的」，回傳新狀態與是否該中止）
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub(crate) struct EscTracker {
    was_down: bool,
    last_press: Option<Instant>,
}

pub(crate) struct EscSample {
    pub is_down: bool,
    pub is_self_input: bool,
    pub now: Instant,
}

impl EscTracker {
    pub(crate) fn step(self, sample: EscSample) -> (EscTracker, bool) {
        let is_new_press = sample.is_down && !self.was_down;
        if !is_new_press || sample.is_self_input {
            return (EscTracker { was_down: sample.is_down, last_press: self.last_press }, false);
        }
        let is_double = self.last_press.is_some_and(|previous| sample.now.duration_since(previous) <= DOUBLE_PRESS_WINDOW);
        // 連按成功後把記錄清掉，第三下才不會又算一次
        (EscTracker { was_down: true, last_press: if is_double { None } else { Some(sample.now) } }, is_double)
    }
}

/// 一批操作的守衛：建立時開始偵測，丟掉時停止偵測（獨占的還會放掉「同時只一批」的鎖）
pub(crate) struct Guard {
    is_stopped: Arc<AtomicBool>,
    is_done: Arc<AtomicBool>,
    is_exclusive: bool,
}

impl Guard {
    /// 會動滑鼠鍵盤的批次：同一時間只准一個，已經有人在操作就回錯誤
    pub(crate) fn exclusive() -> Result<Guard, String> {
        IS_BUSY.compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire).map_err(|_| "另一批桌面操作還在進行，請等它做完再送".to_string())?;
        Ok(Guard::start(true))
    }

    /// 只看不動手的監看：不用獨占，但一樣能用 Esc 兩下叫停
    pub(crate) fn watching() -> Guard {
        Guard::start(false)
    }

    fn start(is_exclusive: bool) -> Guard {
        let is_stopped = Arc::new(AtomicBool::new(false));
        let is_done = Arc::new(AtomicBool::new(false));
        let (stopped_flag, done_flag) = (Arc::clone(&is_stopped), Arc::clone(&is_done));
        std::thread::spawn(move || {
            let mut tracker = EscTracker::default();
            while !done_flag.load(Ordering::Relaxed) {
                std::thread::sleep(POLL_INTERVAL);
                let sample = EscSample { is_down: sys::is_escape_down(), is_self_input: now_ms() < SELF_INPUT_UNTIL_MS.load(Ordering::Relaxed), now: Instant::now() };
                let (next, is_stop) = tracker.step(sample);
                tracker = next;
                if is_stop {
                    stopped_flag.store(true, Ordering::Relaxed);
                }
            }
        });
        Guard { is_stopped, is_done, is_exclusive }
    }

    /// 該不該中止：使用者按了 Esc 兩下就回錯誤
    pub(crate) fn check(&self) -> Result<(), String> {
        if self.is_stopped.load(Ordering::Relaxed) {
            return Err(STOPPED_BY_ESC.to_string());
        }
        Ok(())
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        self.is_done.store(true, Ordering::Relaxed);
        if self.is_exclusive {
            IS_BUSY.store(false, Ordering::Release);
        }
    }
}

#[cfg(windows)]
mod sys {
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};

    pub fn is_escape_down() -> bool {
        // SAFETY：只讀按鍵狀態；最高位元是「現在按著」
        unsafe { GetAsyncKeyState(i32::from(VK_ESCAPE.0)) as u16 & 0x8000 != 0 }
    }
}

#[cfg(not(windows))]
mod sys {
    pub fn is_escape_down() -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(tracker: EscTracker, is_down: bool, is_self_input: bool, now: Instant) -> (EscTracker, bool) {
        tracker.step(EscSample { is_down, is_self_input, now })
    }

    #[test]
    fn two_quick_presses_stop_but_one_or_slow_ones_do_not() {
        let start = Instant::now();
        let (tracker, first) = press(EscTracker::default(), true, false, start);
        assert!(!first);
        let (tracker, _) = press(tracker, false, false, start + Duration::from_millis(100));
        let (_, second) = press(tracker, true, false, start + Duration::from_millis(300));
        assert!(second);

        let (tracker, _) = press(EscTracker::default(), true, false, start);
        let (tracker, _) = press(tracker, false, false, start + Duration::from_millis(100));
        let (_, slow) = press(tracker, true, false, start + Duration::from_millis(2000));
        assert!(!slow);
    }

    #[test]
    fn holding_the_key_down_counts_once() {
        let start = Instant::now();
        let (tracker, _) = press(EscTracker::default(), true, false, start);
        let (_, held) = press(tracker, true, false, start + Duration::from_millis(50));
        assert!(!held);
    }

    #[test]
    fn escapes_sent_by_the_agent_never_count() {
        let start = Instant::now();
        let (tracker, a) = press(EscTracker::default(), true, true, start);
        let (tracker, _) = press(tracker, false, true, start + Duration::from_millis(30));
        let (_, b) = press(tracker, true, true, start + Duration::from_millis(60));
        assert!(!a && !b);
    }

    #[test]
    fn cursor_moved_by_hand_is_detected_with_a_small_tolerance() {
        assert!(!has_user_moved((100, 200), (102, 199)));
        assert!(has_user_moved((100, 200), (120, 200)));
        assert!(has_user_moved((100, 200), (100, 180)));
    }
}
