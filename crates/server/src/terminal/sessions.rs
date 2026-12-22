//! 每個 agent 一個 PTY：`terminal/terminalSessions.ts`、`terminal/ptySessionManager.ts`、`terminal/ptyModule.ts`。
//!
//! 介面（其他區塊會用）：
//! - [`TerminalSessions`]：launcher（[`super::launcher`]）開終端機、client 區塊關 agent 時 `dispose`、
//!   http 區塊關機時 `shutdown`、`/terminal/<id>` 路由 `get`。
//! - [`TerminalSession::attach`]：一次拿到「目前畫面」與「之後的輸出」，中間不漏也不重複（取代 TS 的
//!   onData＋replay＋seq 比對；把那段交接邏輯收進這裡，路由只要依序送出）。
//! - [`TerminalSession::wait_exit`]：launcher 用它在程序結束時關掉 agent。
//!
//! 實作建議（worker 決定細節）：
//! - 每個 PTY 一條讀取執行緒（portable-pty 的 reader 是阻塞的），讀到的位元組：餵給鏡像、編號（seq 從 1 開始）、
//!   轉成完整的 UTF-8 片段後送給所有 attach 的人。鏡像與訂閱者清單放在同一把 `Mutex` 裡，`attach` 在同一把鎖內
//!   序列化畫面並登記訂閱，就不需要 seq 比對了（但仍保留 seq，方便測試與除錯）。
//! - 訂閱者用 unbounded channel：用 broadcast 的話慢的連線會被丟資料，畫面就壞了。連線關閉時 channel 送失敗就移除。
//! - 程序結束（讀到 EOF＋`Child::wait`）→ 設定 `exit`（`watch` channel）、從 `TerminalSessions` 移除自己。
//! - 結束程序樹與 Windows 的注意事項見 [`super`] 的模組說明。
//! - 這個型別會被 axum 的處理函式與 World 執行緒同時使用，所以是 `Send + Sync`，方法都只需要 `&self`。

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use tokio::sync::{mpsc, watch};

use crate::core::messages::AgentId;

/// 終端機的欄列數。TS 的 `isValidDimension`：1～1000 的整數，超出就忽略那次 resize。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalSize {
    pub cols: u16,
    pub rows: u16,
}

/// 欄或列的上限（再大就是壞掉的前端或惡意輸入，不要拿去配置鏡像的記憶體）。
const MAX_DIMENSION: u32 = 1_000;

impl TerminalSize {
    /// 兩個值都在 1～1000 才回 Some。
    pub fn checked(requested: RequestedSize) -> Option<Self> {
        let valid = |value: u32| (1..=MAX_DIMENSION).contains(&value);
        if !valid(requested.cols) || !valid(requested.rows) {
            return None;
        }
        Some(Self { cols: u16::try_from(requested.cols).ok()?, rows: u16::try_from(requested.rows).ok()? })
    }
}

/// 從前端收到、還沒驗證的欄列數。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestedSize {
    pub cols: u32,
    pub rows: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateTerminal {
    pub agent_id: AgentId,
    pub command: String,
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// 完整的環境變數（已經過 [`super::env::terminal_env`]）。
    pub env: BTreeMap<String, String>,
    /// None＝預設 80×24（`TERMINAL_DEFAULT_COLS`／`ROWS`）。
    pub size: Option<TerminalSize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalExit {
    pub exit_code: i64,
    pub signal: Option<i64>,
}

/// 重連時先送的畫面：`seq` 以前（含）的輸出都已經畫在裡面。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalReplay {
    pub data: String,
    pub seq: u64,
    pub size: TerminalSize,
}

/// 一段輸出（完整的 UTF-8）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminalOutput {
    pub chunk: Arc<str>,
    pub seq: u64,
}

/// [`TerminalSession::attach`] 的結果：先送 `replay`，再依序轉送 `output`；`exit` 變成 Some 時送 exit frame。
/// drop 掉就等於斷線（TS 的 offData／offExit），PTY 照樣跑。
pub struct TerminalAttachment {
    pub replay: TerminalReplay,
    pub output: mpsc::UnboundedReceiver<TerminalOutput>,
    pub exit: watch::Receiver<Option<TerminalExit>>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TerminalError {
    /// 這台機器開不了 PTY（例如 ConPTY 不支援的舊 Windows）。
    #[error("終端機無法使用：{0}")]
    Unavailable(String),
    #[error("開不了終端機：{0}")]
    Spawn(String),
}

/// 一個 agent 的終端機。
pub struct TerminalSession {
    // worker：放 PTY master、writer、child、鏡像與訂閱者（見模組說明）。
    _private: (),
}

impl TerminalSession {
    pub fn agent_id(&self) -> AgentId {
        todo!("terminal 區塊")
    }

    /// 程序 id（log 用）。
    pub fn pid(&self) -> Option<u32> {
        todo!("terminal 區塊")
    }

    pub fn size(&self) -> TerminalSize {
        todo!("terminal 區塊")
    }

    /// 還在跑時是 None。
    pub fn exit_status(&self) -> Option<TerminalExit> {
        todo!("terminal 區塊")
    }

    /// 目前畫面＋之後的輸出（見 [`TerminalAttachment`]）。async 是因為序列化畫面可能要等讀取執行緒放開鎖。
    pub async fn attach(&self) -> TerminalAttachment {
        todo!("terminal 區塊")
    }

    /// 等程序結束。已經結束就立刻回傳（TS：結束後才註冊的 onExit 仍會收到）。
    pub async fn wait_exit(&self) -> TerminalExit {
        todo!("terminal 區塊")
    }

    /// 前端的鍵盤輸入。程序已結束就忽略。
    pub fn write(&self, data: &str) {
        let _ = data;
        todo!("terminal 區塊")
    }

    /// 同時調整 PTY 與鏡像（鏡像跟 PTY 不同大小，重連畫面就會排錯）。程序已結束就忽略；
    /// resize 跟程序結束賽跑時失敗是正常的，記一行警告就好。
    pub fn resize(&self, size: TerminalSize) {
        let _ = size;
        todo!("terminal 區塊")
    }
}

/// 所有 agent 的終端機（以 agent id 為 key）。
pub struct TerminalSessions {
    _private: (),
}

impl TerminalSessions {
    pub fn new() -> Self {
        todo!("terminal 區塊")
    }

    pub fn is_available(&self) -> bool {
        todo!("terminal 區塊")
    }

    /// 不能用的原因；能用時回 None。
    pub fn unavailable_reason(&self) -> Option<String> {
        todo!("terminal 區塊")
    }

    /// 開一個終端機。同一個 agent 已經有的話先結束舊的（不然舊程序會變成孤兒）。
    /// 同步：spawn 很快，launcher 在 World 執行緒上呼叫。
    pub fn create(&self, request: CreateTerminal) -> Result<Arc<TerminalSession>, TerminalError> {
        let _ = request;
        todo!("terminal 區塊")
    }

    pub fn get(&self, agent_id: AgentId) -> Option<Arc<TerminalSession>> {
        let _ = agent_id;
        todo!("terminal 區塊")
    }

    pub fn has(&self, agent_id: AgentId) -> bool {
        let _ = agent_id;
        todo!("terminal 區塊")
    }

    /// 結束並忘掉一個 agent 的終端機；沒有就什麼都不做。結束整棵程序樹（見 [`super`] 的說明）。
    pub fn dispose(&self, agent_id: AgentId) {
        let _ = agent_id;
        todo!("terminal 區塊")
    }

    /// server 關閉：結束全部，等它們都結束或等到保底時間。
    pub async fn shutdown(&self) {
        todo!("terminal 區塊")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_must_be_between_one_and_a_thousand() {
        let ok = TerminalSize::checked(RequestedSize { cols: 120, rows: 40 });
        assert_eq!(ok, Some(TerminalSize { cols: 120, rows: 40 }));
        assert_eq!(TerminalSize::checked(RequestedSize { cols: 0, rows: 40 }), None);
        assert_eq!(TerminalSize::checked(RequestedSize { cols: 120, rows: 1_001 }), None);
        assert!(TerminalSize::checked(RequestedSize { cols: 1_000, rows: 1 }).is_some());
    }
}
