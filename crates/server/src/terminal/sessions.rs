//! 每個 agent 一個 PTY：`terminal/terminalSessions.ts`、`terminal/ptySessionManager.ts`、`terminal/ptyModule.ts`。
//!
//! 介面（其他區塊會用）：
//! - [`TerminalSessions`]：launcher（[`super::launcher`]）開終端機、client 區塊關 agent 時 `dispose`、
//!   http 區塊關機時 `shutdown`、`/terminal/<id>` 路由 `get`。
//! - [`TerminalSession::attach`]：一次拿到「目前畫面」與「之後的輸出」，中間不漏也不重複（取代 TS 的
//!   onData＋replay＋seq 比對；鏡像與訂閱者在同一把鎖裡，序列化畫面與登記訂閱是同一個動作）。
//! - [`TerminalSession::wait_exit`]：launcher 用它在程序結束時關掉 agent。
//!
//! 每個終端機三條執行緒（閒置時都阻塞著，不吃 CPU）：
//! - **讀取**：一直讀到 EOF。把位元組接成完整的 UTF-8（多位元組字元可能被切在兩次讀取之間）、餵鏡像、編號、
//!   送給所有 attach 的人。**不能等任何會被 ConPTY 卡住的鎖**：Windows 的 `ClosePseudoConsole` 要等輸出被讀完，
//!   讀取端停下來就死結。它只拿 `shared` 這把鎖，而拿這把鎖的人（attach、resize）都不碰 ConPTY。
//! - **寫入**：前端的按鍵經 channel 交給它寫進 PTY（子程序不讀輸入時寫入會阻塞，不能卡在 axum 的執行緒上）。
//! - **等待**：`Child::wait`；程序結束後關掉 ConPTY（Windows 的輸出管道要等它關掉才會 EOF）、等讀取端把剩下的
//!   輸出送完，才發 exit，所以 exit 一定是最後一個訊框。
//!
//! 訂閱者用 unbounded channel：用 broadcast 的話慢的連線會被丟資料，畫面就壞了。連線關閉時 send 失敗就移除。
//!
//! 結束程序樹與 Windows 的注意事項見 [`super`] 的模組說明與 [`super::process`]。
//! 開發用的錄製開關見 [`super::recorder`]。

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use indexmap::IndexMap;
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use tokio::sync::{mpsc, watch};

use crate::core::constants::{
    TERMINAL_DEFAULT_COLS, TERMINAL_DEFAULT_ROWS, TERMINAL_KILL_GRACE_MS, TERMINAL_SHUTDOWN_SLACK_MS,
};
use crate::core::messages::AgentId;

use super::mirror::ScreenMirror;
use super::nap::{self, Nap};
use super::process::{self, ProcessTree, SpawnRequest};
use super::recorder::{self, StartRecording, StreamRecorder};

/// 一次讀取的上限。ConPTY 一次給的通常遠小於這個值；太小會讓每段輸出拆成很多訊框。
const READ_BUFFER_BYTES: usize = 64 * 1024;
/// 程序結束後等讀取端送完剩下輸出的上限。unix 上孫程序還開著終端機時永遠等不到 EOF，不能無限等。
const EXIT_OUTPUT_DRAIN_MS: u64 = 1_000;
/// 讀不到結束碼時回報的值（`Child::wait` 本身失敗，極少見）。
const UNKNOWN_EXIT_CODE: i64 = -1;
/// 叫醒後輸出停這麼久就算畫好了
const WAKE_QUIET_MS: u64 = 1_200;
/// 一直沒停下來也不再等
const WAKE_LIMIT_MS: u64 = 25_000;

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
    /// 叫醒睡著的 agent：Claude 要幾秒才畫好畫面，[`TerminalSession::wait_ready`] 會等到那時
    pub is_waking: bool,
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

/// 鎖住；鎖被 panic 的執行緒弄髒時照樣拿來用：裡面只有畫面與訂閱者清單，壞掉頂多畫面不對，
/// 不能因此讓整個終端機（與關閉流程）停擺。
fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

// ── UTF-8 重組（純計算）──────────────────────────────────────

/// 把切在兩次讀取之間的 UTF-8 接起來（Node 的 `setEncoding('utf8')` 做的事）：不完整的尾巴留到下一次，
/// 無效的位元組換成 U+FFFD，所以每個訊框都是合法字串。
#[derive(Debug, Default)]
pub struct Utf8Carry {
    pending: Vec<u8>,
}

impl Utf8Carry {
    pub fn decode(&mut self, bytes: &[u8]) -> String {
        let input: Vec<u8> = std::mem::take(&mut self.pending).into_iter().chain(bytes.iter().copied()).collect();
        let mut text = String::with_capacity(input.len());
        let mut rest: &[u8] = &input;
        loop {
            match std::str::from_utf8(rest) {
                Ok(valid) => {
                    text.push_str(valid);
                    return text;
                }
                Err(error) => {
                    let (valid, after) = rest.split_at(error.valid_up_to());
                    // valid_up_to 之前一定是合法的 UTF-8
                    text.push_str(std::str::from_utf8(valid).unwrap_or_default());
                    match error.error_len() {
                        Some(invalid) => {
                            text.push(char::REPLACEMENT_CHARACTER);
                            rest = &after[invalid..];
                        }
                        None => {
                            self.pending = after.to_vec();
                            return text;
                        }
                    }
                }
            }
        }
    }

    /// 串流結束：還留著半個字就換成 U+FFFD（跟 TextDecoder 的 end 一樣）。
    pub fn finish(&mut self) -> String {
        if self.pending.is_empty() {
            return String::new();
        }
        self.pending.clear();
        char::REPLACEMENT_CHARACTER.to_string()
    }
}

/// ConPTY 開好時先問終端機問題，並停住等回答：游標位置（`ESC[6n`，portable-pty 固定用 `PSEUDOCONSOLE_INHERIT_CURSOR`，
/// node-pty 預設沒有），較新的 ConPTY 還會問終端機種類（`ESC[c`）。Windows 內建的（26300 實測）只問前一個，
/// Warp 附的新版兩個都問；工坊固定用內建的（[`process::use_system_conpty`]），兩種都回答是為了內建的哪天也跟著換新。沒回答時內建的永遠卡住、新版等 3 秒才開始跑，
/// 而且這段時間內關掉 ConPTY，裡面的程序收不到結束通知，只能等寬限時間到被強制結束。沒有人 attach（agent 剛開、
/// 使用者還沒打開終端機）時沒有前端會回答，所以由我們回答，並且不把詢問送給前端：前端的 xterm.js 若也回答，
/// ConPTY 會把多的回答當成按鍵交給 Claude。
/// 剛開就關時，最多等開場多久、多久看一次、結束後再等多久。
const OPENING_LIMIT: Duration = Duration::from_millis(500);
const OPENING_POLL: Duration = Duration::from_millis(5);
const OPENING_SETTLE: Duration = Duration::from_millis(50);

const CSI: &str = "\x1b[";
const CONPTY_CURSOR_QUERY: &str = "\x1b[6n";
/// 「左上角」：全新終端機的位置。
const CONPTY_CURSOR_REPLY: &str = "\x1b[1;1R";
const CONPTY_DEVICE_QUERY: &str = "\x1b[c";
/// VT level 1。不能用 xterm.js 的回答（`ESC[?1;2c`）：Warp 附的 ConPTY 不認，照樣等滿 3 秒（實測）。
const CONPTY_DEVICE_REPLY: &str = "\x1b[?61c";

/// 開場的詢問：只看最前面連續的控制序列，碰到一般文字、或兩種都回答過就結束，之後程式自己發的詢問照常交給前端回答
/// （跟 Node 版一樣）。純計算，不碰 PTY。
#[derive(Debug, Default)]
struct ConptyHandshake {
    /// 還沒收完的控制序列（輸出可能在任何地方被切開）。
    partial: String,
    has_answered_cursor: bool,
    has_answered_device: bool,
    is_done: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct HandshakeStep {
    /// 要送給前端的輸出（拿掉已經回答的詢問）。
    output: String,
    /// 要寫回 ConPTY 的回答；沒有就是空字串。
    reply: String,
}

impl ConptyHandshake {
    fn feed(&mut self, text: &str) -> HandshakeStep {
        let joined = std::mem::take(&mut self.partial) + text;
        let mut step = HandshakeStep::default();
        let mut rest = joined.as_str();
        while !self.is_done && !rest.is_empty() {
            let Some(length) = control_sequence_length(rest) else {
                if CSI.starts_with(rest) || rest.starts_with(CSI) {
                    self.partial = rest.to_owned();
                    return step;
                }
                self.is_done = true;
                break;
            };
            let (sequence, after) = rest.split_at(length);
            match sequence {
                CONPTY_CURSOR_QUERY if !self.has_answered_cursor => {
                    self.has_answered_cursor = true;
                    step.reply.push_str(CONPTY_CURSOR_REPLY);
                }
                CONPTY_DEVICE_QUERY if !self.has_answered_device => {
                    self.has_answered_device = true;
                    step.reply.push_str(CONPTY_DEVICE_REPLY);
                }
                other => step.output.push_str(other),
            }
            self.is_done = self.has_answered_cursor && self.has_answered_device;
            rest = after;
        }
        step.output.push_str(rest);
        step
    }

    /// 輸出結束時還沒收完的部分。
    fn finish(self) -> String {
        self.partial
    }
}

/// 開頭是完整的 CSI 控制序列（`ESC[`、參數、一個結尾字元 `@`～`~`）時，回傳它的長度（位元組）。
fn control_sequence_length(text: &str) -> Option<usize> {
    let body = text.strip_prefix(CSI)?;
    body.bytes().position(|byte| (0x40..=0x7e).contains(&byte)).map(|end| CSI.len() + end + 1)
}

fn exit_from(status: std::io::Result<portable_pty::ExitStatus>) -> TerminalExit {
    match status {
        // Windows 的結束碼是 u32（例如 0xC000013A），node-pty 回報成有號整數（-1073741510），照做
        Ok(status) => TerminalExit { exit_code: i64::from(status.exit_code() as i32), signal: None },
        Err(error) => {
            eprintln!("[Pixel Agents] Terminal: 讀不到程序的結束碼：{error}");
            TerminalExit { exit_code: UNKNOWN_EXIT_CODE, signal: None }
        }
    }
}

// ── 一個終端機 ───────────────────────────────────────────────

/// 讀取端與 attach 共用的狀態（同一把鎖，見模組說明）。
struct Shared {
    mirror: ScreenMirror,
    /// 最後一段輸出的編號（從 1 開始）。
    seq: u64,
    size: TerminalSize,
    subscribers: Vec<mpsc::UnboundedSender<TerminalOutput>>,
    /// 讀取端已經結束：不會再有輸出，新 attach 拿到的是已關閉的 channel。
    is_closed: bool,
    recorder: Option<StreamRecorder>,
}

impl Shared {
    fn publish(&mut self, text: String) {
        if text.is_empty() {
            return;
        }
        self.seq += 1;
        self.mirror.feed(text.as_bytes());
        if let Some(recorder) = &mut self.recorder {
            recorder.data(text.as_bytes());
        }
        let output = TerminalOutput { chunk: Arc::from(text), seq: self.seq };
        self.subscribers.retain(|subscriber| subscriber.send(output.clone()).is_ok());
    }

    fn close_output(&mut self) {
        self.is_closed = true;
        self.subscribers.clear();
        if let Some(recorder) = self.recorder.take() {
            recorder.finish();
        }
    }

    fn attach(&mut self) -> (TerminalReplay, mpsc::UnboundedReceiver<TerminalOutput>) {
        let replay = TerminalReplay { data: self.mirror.serialize(), seq: self.seq, size: self.size };
        let (sender, receiver) = mpsc::unbounded_channel();
        if !self.is_closed {
            self.subscribers.push(sender);
        }
        (replay, receiver)
    }
}

type MasterSlot = Arc<Mutex<Option<Box<dyn MasterPty + Send>>>>;

/// 一個 agent 的終端機。
pub struct TerminalSession {
    agent_id: AgentId,
    pid: Option<u32>,
    shared: Arc<Mutex<Shared>>,
    /// ConPTY 的把手：drop 就是 `ClosePseudoConsole`。等待執行緒在程序結束後、dispose 時拿走它。
    master: MasterSlot,
    input: std::sync::mpsc::Sender<String>,
    /// 開場的問答結束了沒（見 [`wait_for_opening`]）
    has_opened: Arc<AtomicBool>,
    exit: Arc<watch::Sender<Option<TerminalExit>>>,
    tree: Arc<ProcessTree>,
    is_terminating: AtomicBool,
    started_at: std::time::Instant,
    cwd: PathBuf,
    /// 最後一次有人用它的時間（epoch ms）：送字進來、或正在被看（見 [`super::nap`]）
    used_at: AtomicU64,
    has_draft: AtomicBool,
    /// 正在看選單還在不在（見 [`super::menu`]）
    is_watching_menu: AtomicBool,
    /// 是睡著才結束的：agent 要留著
    is_napping: AtomicBool,
    ready: watch::Sender<bool>,
}

/// 見 [`TerminalSession::begin_menu_watch`]。
pub struct MenuWatch<'a>(&'a AtomicBool);

impl Drop for MenuWatch<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

fn epoch_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|elapsed| elapsed.as_millis() as u64).unwrap_or(0)
}

impl TerminalSession {
    pub fn agent_id(&self) -> AgentId {
        self.agent_id
    }

    /// 程序 id（log 用）。
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    pub fn size(&self) -> TerminalSize {
        lock(&self.shared).size
    }

    /// 現在有人在用（算閒置時間）。
    pub fn touch(&self) {
        self.used_at.store(epoch_ms(), Ordering::Relaxed);
    }

    pub fn used_at(&self) -> u64 {
        self.used_at.load(Ordering::Relaxed)
    }

    pub fn has_draft(&self) -> bool {
        self.has_draft.load(Ordering::Relaxed)
    }

    /// 距離最後一次有人用它多久。
    pub fn idle_ms(&self) -> u64 {
        epoch_ms().saturating_sub(self.used_at())
    }

    /// 目前畫面的純文字。
    pub fn screen_text(&self) -> String {
        lock(&self.shared).mirror.screen_text()
    }

    /// 開始看選單；已經有人在看就回 None。回傳的東西丟掉就是看完了。
    pub fn begin_menu_watch(&self) -> Option<MenuWatch<'_>> {
        (!self.is_watching_menu.swap(true, Ordering::SeqCst)).then_some(MenuWatch(&self.is_watching_menu))
    }

    /// 是我們要它結束的（關掉 agent、睡著、工坊關閉），不是程式自己結束。
    pub fn is_terminating(&self) -> bool {
        self.is_terminating.load(Ordering::SeqCst)
    }

    /// 從開起來到現在多久。
    pub fn age(&self) -> Duration {
        self.started_at.elapsed()
    }

    pub fn is_napping(&self) -> bool {
        self.is_napping.load(Ordering::SeqCst)
    }

    /// 等到可以送字：平常立刻回來；剛叫醒的等 Claude 畫好畫面（輸出停下來一陣子），或等到上限。
    pub async fn wait_ready(&self) {
        // 傳送端在 self 裡，不會失敗
        let _ = self.ready.subscribe().wait_for(|ready| *ready).await;
    }

    async fn announce_ready(self: Arc<Self>) {
        let mut output = self.attach().await.output;
        let settled = async {
            // 還沒有任何輸出時不算停下來
            let mut has_output = false;
            loop {
                match tokio::time::timeout(Duration::from_millis(WAKE_QUIET_MS), output.recv()).await {
                    Ok(Some(_)) => has_output = true,
                    Ok(None) => return,
                    Err(_) if has_output => return,
                    Err(_) => {}
                }
            }
        };
        let _ = tokio::time::timeout(Duration::from_millis(WAKE_LIMIT_MS), settled).await;
        self.ready.send_replace(true);
    }

    /// 還在跑時是 None。
    pub fn exit_status(&self) -> Option<TerminalExit> {
        *self.exit.borrow()
    }

    /// 目前畫面＋之後的輸出（見 [`TerminalAttachment`]）。序列化整個捲動區要幾到幾十毫秒，放到 blocking 執行緒做。
    pub async fn attach(&self) -> TerminalAttachment {
        let shared = Arc::clone(&self.shared);
        let attached = tokio::task::spawn_blocking(move || lock(&shared).attach()).await;
        let (replay, output) = match attached {
            Ok(attached) => attached,
            Err(error) if error.is_panic() => std::panic::resume_unwind(error.into_panic()),
            // 只有 runtime 正在關閉時 blocking 工作才會被取消；那時這條連線也要一起結束
            Err(error) => panic!("終端機畫面序列化被取消：{error}"),
        };
        TerminalAttachment { replay, output, exit: self.exit.subscribe() }
    }

    /// 等程序結束。已經結束就立刻回傳（TS：結束後才註冊的 onExit 仍會收到）。
    pub async fn wait_exit(&self) -> TerminalExit {
        let mut exit = self.exit.subscribe();
        // 傳送端在 self 裡，self 還在就不會被 drop，所以 wait_for 不會失敗
        let status = exit.wait_for(Option::is_some).await.ok().and_then(|value| *value);
        status.unwrap_or(TerminalExit { exit_code: UNKNOWN_EXIT_CODE, signal: None })
    }

    /// 前端的鍵盤輸入。程序已結束就忽略。
    pub fn write(&self, data: &str) {
        if self.exit_status().is_some() {
            return;
        }
        self.touch();
        if let Some(has_draft) = nap::draft_after(data) {
            self.has_draft.store(has_draft, Ordering::Relaxed);
        }
        // 寫入執行緒只在寫入失敗（程序已經不在）時提早結束；那時輸入本來就沒地方去
        let _ = self.input.send(data.to_owned());
    }

    /// 同時調整 PTY 與鏡像（鏡像跟 PTY 不同大小，重連畫面就會排錯）。程序已結束就忽略；
    /// resize 跟程序結束賽跑時失敗是正常的，記一行警告就好。
    pub fn resize(&self, size: TerminalSize) {
        if self.exit_status().is_some() {
            return;
        }
        {
            let mut shared = lock(&self.shared);
            shared.mirror.resize(size);
            shared.size = size;
            if let Some(recorder) = &mut shared.recorder {
                recorder.resize(size);
            }
        }
        // 先放開 shared 再碰 ConPTY（見模組說明的死結）
        let master = lock(&self.master);
        let Some(master) = master.as_ref() else { return };
        if let Err(error) = master.resize(pty_size(size)) {
            eprintln!("[Pixel Agents] Terminal: agent {} resize failed: {error}", self.agent_id);
        }
    }

    /// 請整棵程序樹結束，寬限時間（`TERMINAL_KILL_GRACE_MS`）後還沒結束就強制結束。只做一次。
    fn terminate(&self) {
        if self.exit_status().is_some() || self.is_terminating.swap(true, Ordering::SeqCst) {
            return;
        }
        self.tree.hang_up();
        // Windows：關掉 ConPTY 會對裡面每個主控台程序送 CTRL_CLOSE（node-pty 的 kill 也是這樣，
        // cmd.exe 因此以 0xC000013A 結束）。ClosePseudoConsole 可能要等，所以在另一條執行緒上做。
        let master = if cfg!(windows) { lock(&self.master).take() } else { None };
        let exit = self.exit.subscribe();
        let tree = Arc::clone(&self.tree);
        let agent_id = self.agent_id;
        let has_opened = Arc::clone(&self.has_opened);
        let escalate = move || {
            // 開場還沒結束就關 ConPTY，裡面的程序收不到結束通知，只能等下面的強制結束
            wait_for_opening(&has_opened);
            drop(master);
            std::thread::sleep(Duration::from_millis(TERMINAL_KILL_GRACE_MS));
            if exit.borrow().is_none() {
                tree.force_kill();
            }
        };
        if let Err(error) = std::thread::Builder::new().name(format!("pa-term-kill-{agent_id}")).spawn(escalate) {
            eprintln!("[Pixel Agents] Terminal: agent {agent_id} 無法排定強制結束：{error}");
            self.tree.force_kill();
        }
    }
}

/// 等 ConPTY 的開場問答結束，再多等一下讓它把裡面的程序接上；最多 [`OPENING_LIMIT`]。
fn wait_for_opening(has_opened: &AtomicBool) {
    if has_opened.load(Ordering::Acquire) {
        return;
    }
    let deadline = std::time::Instant::now() + OPENING_LIMIT;
    while !has_opened.load(Ordering::Acquire) && std::time::Instant::now() < deadline {
        std::thread::sleep(OPENING_POLL);
    }
    std::thread::sleep(OPENING_SETTLE);
}

fn pty_size(size: TerminalSize) -> PtySize {
    PtySize { rows: size.rows, cols: size.cols, pixel_width: 0, pixel_height: 0 }
}

// ── 所有終端機 ───────────────────────────────────────────────

type SessionMap = Mutex<IndexMap<AgentId, Arc<TerminalSession>>>;

/// 所有 agent 的終端機（以 agent id 為 key）。
pub struct TerminalSessions {
    by_agent: Arc<SessionMap>,
    naps: Mutex<IndexMap<AgentId, Nap>>,
    unavailable: Option<String>,
    /// 開發用的錄製資料夾（[`super::recorder`]）；None＝不錄。
    record_dir: Option<PathBuf>,
}

impl Default for TerminalSessions {
    fn default() -> Self {
        Self::new()
    }
}

impl TerminalSessions {
    pub fn new() -> Self {
        Self {
            by_agent: Arc::new(Mutex::new(IndexMap::new())),
            naps: Mutex::new(IndexMap::new()),
            unavailable: process::pty_unavailable_reason(),
            record_dir: recorder::record_dir_from_env(),
        }
    }

    pub fn is_available(&self) -> bool {
        self.unavailable.is_none()
    }

    /// 不能用的原因；能用時回 None。
    pub fn unavailable_reason(&self) -> Option<String> {
        self.unavailable.clone()
    }

    /// 開一個終端機。同一個 agent 已經有的話先結束舊的（不然舊程序會變成孤兒）。
    /// 同步：spawn 很快，launcher 在 World 執行緒上呼叫。
    pub fn create(&self, request: CreateTerminal) -> Result<Arc<TerminalSession>, TerminalError> {
        if let Some(reason) = &self.unavailable {
            return Err(TerminalError::Unavailable(reason.clone()));
        }
        self.dispose(request.agent_id);
        let is_waking = request.is_waking;
        let session = spawn_session(SpawnSession {
            request,
            map: Arc::downgrade(&self.by_agent),
            record_dir: self.record_dir.as_deref(),
        })?;
        lock(&self.by_agent).insert(session.agent_id, Arc::clone(&session));
        if is_waking {
            match tokio::runtime::Handle::try_current() {
                Ok(runtime) => drop(runtime.spawn(Arc::clone(&session).announce_ready())),
                // World 執行緒有 runtime（core::world）；沒有的只剩單純的測試，等不了就當作準備好了
                Err(_) => drop(session.ready.send_replace(true)),
            }
        }
        Ok(session)
    }

    pub fn get(&self, agent_id: AgentId) -> Option<Arc<TerminalSession>> {
        lock(&self.by_agent).get(&agent_id).cloned()
    }

    /// 有沒有終端機；睡著的也算有（點進去就會醒）。
    pub fn has(&self, agent_id: AgentId) -> bool {
        lock(&self.by_agent).contains_key(&agent_id) || self.is_asleep(agent_id)
    }

    pub fn asleep_ids(&self) -> Vec<AgentId> {
        lock(&self.naps).keys().copied().collect()
    }

    pub fn is_asleep(&self, agent_id: AgentId) -> bool {
        lock(&self.naps).contains_key(&agent_id)
    }

    /// 收掉程序、記住怎麼接回。回傳有沒有睡著（已經結束的不睡）。
    pub fn put_to_sleep(&self, agent_id: AgentId) -> bool {
        let Some(session) = self.get(agent_id).filter(|session| session.exit_status().is_none()) else { return false };
        session.is_napping.store(true, Ordering::SeqCst);
        lock(&self.naps).insert(agent_id, Nap { cwd: session.cwd.clone(), size: session.size(), exit: Arc::clone(&session.exit) });
        lock(&self.by_agent).shift_remove(&agent_id);
        session.terminate();
        true
    }

    /// 等睡著的那個程序真的結束；沒有在睡就立刻回來。
    pub async fn wait_nap_exit(&self, agent_id: AgentId) {
        let exit = lock(&self.naps).get(&agent_id).map(|nap| nap.exit.subscribe());
        if let Some(mut exit) = exit {
            let _ = exit.wait_for(Option::is_some).await;
        }
    }

    pub fn take_nap(&self, agent_id: AgentId) -> Option<Nap> {
        lock(&self.naps).shift_remove(&agent_id)
    }

    /// 叫不醒時放回去，下次再試
    pub fn restore_nap(&self, agent_id: AgentId, nap: Nap) {
        lock(&self.naps).insert(agent_id, nap);
    }

    /// 結束並忘掉一個 agent 的終端機；沒有就什麼都不做。結束整棵程序樹（見 [`super`] 的說明）。
    pub fn dispose(&self, agent_id: AgentId) {
        self.take_nap(agent_id);
        let removed = lock(&self.by_agent).shift_remove(&agent_id);
        if let Some(session) = removed {
            session.terminate();
        }
    }

    /// server 關閉：結束全部，等它們都結束或等到保底時間。
    pub async fn shutdown(&self) {
        let sessions: Vec<Arc<TerminalSession>> = lock(&self.by_agent).drain(..).map(|(_, session)| session).collect();
        if sessions.is_empty() {
            return;
        }
        sessions.iter().for_each(|session| session.terminate());
        let all_exited = futures_util::future::join_all(sessions.iter().map(|session| session.wait_exit()));
        let backstop = Duration::from_millis(TERMINAL_KILL_GRACE_MS + TERMINAL_SHUTDOWN_SLACK_MS);
        // 逾時是保底，不是錯誤：強制結束已經在寬限時間到時做了
        if tokio::time::timeout(backstop, all_exited).await.is_err() {
            eprintln!("[Pixel Agents] Terminal: 關閉時還有終端機沒結束，不再等待");
        }
    }
}

struct SpawnSession<'a> {
    request: CreateTerminal,
    map: Weak<SessionMap>,
    record_dir: Option<&'a std::path::Path>,
}

fn spawn_error(context: &str, error: impl std::fmt::Display) -> TerminalError {
    TerminalError::Spawn(format!("{context}：{error}"))
}

fn spawn_session(spawn: SpawnSession<'_>) -> Result<Arc<TerminalSession>, TerminalError> {
    let request = spawn.request;
    let size = request.size.unwrap_or(TerminalSize { cols: TERMINAL_DEFAULT_COLS, rows: TERMINAL_DEFAULT_ROWS });
    let command = process::spawn_command(SpawnRequest { command: &request.command, args: &request.args, env: &request.env })
        .map_err(TerminalError::Spawn)?;
    let pair = native_pty_system().openpty(pty_size(size)).map_err(|error| spawn_error("開不了 PTY", error))?;
    let mut builder = CommandBuilder::new(&command.program);
    builder.args(&command.args);
    // 環境完全由呼叫端決定（已經去掉 session 標記），不繼承這個程序的
    builder.env_clear();
    request.env.iter().for_each(|(key, value)| builder.env(key, value));
    builder.cwd(&request.cwd);
    let mut child = pair
        .slave
        .spawn_command(builder)
        .map_err(|error| spawn_error(&format!("無法執行 {}", command.program), error))?;
    // slave 不放掉的話 ConPTY 永遠不會關（master 與 slave 共用它）
    drop(pair.slave);
    #[cfg(windows)]
    let tree = Arc::new(ProcessTree::adopt(child.as_raw_handle()));
    #[cfg(unix)]
    let tree = Arc::new(ProcessTree::adopt(child.process_id()));

    let started =
        start_threads(StartThreads { agent_id: request.agent_id, size, master: pair.master, record_dir: spawn.record_dir });
    let (parts, reader_done) = match started {
        Ok(started) => started,
        Err(error) => {
            // 程序已經開了：收掉它，不留孤兒
            tree.force_kill();
            if let Err(kill_error) = child.kill() {
                eprintln!("[Pixel Agents] Terminal: 收掉開到一半的程序失敗：{kill_error}");
            }
            return Err(error);
        }
    };
    let session = Arc::new(TerminalSession {
        agent_id: request.agent_id,
        pid: child.process_id(),
        shared: parts.shared,
        master: parts.master,
        input: parts.input,
        has_opened: parts.has_opened,
        exit: Arc::new(watch::channel(None).0),
        tree,
        is_terminating: AtomicBool::new(false),
        started_at: std::time::Instant::now(),
        cwd: request.cwd.clone(),
        used_at: AtomicU64::new(epoch_ms()),
        has_draft: AtomicBool::new(false),
        is_watching_menu: AtomicBool::new(false),
        is_napping: AtomicBool::new(false),
        ready: watch::channel(!request.is_waking).0,
    });
    let waiter = Waiter {
        child,
        session: Arc::downgrade(&session),
        shared: Arc::clone(&session.shared),
        master: Arc::clone(&session.master),
        exit: Arc::clone(&session.exit),
        reader_done,
        map: spawn.map,
        agent_id: request.agent_id,
    };
    std::thread::Builder::new().name(format!("pa-term-wait-{}", request.agent_id)).spawn(move || waiter.run()).map_err(
        |error| {
            session.tree.force_kill();
            spawn_error("無法開等待執行緒", error)
        },
    )?;
    Ok(session)
}

struct StartThreads<'a> {
    agent_id: AgentId,
    size: TerminalSize,
    master: Box<dyn MasterPty + Send>,
    record_dir: Option<&'a std::path::Path>,
}

struct SessionParts {
    has_opened: Arc<AtomicBool>,
    shared: Arc<Mutex<Shared>>,
    master: MasterSlot,
    input: std::sync::mpsc::Sender<String>,
}

/// 開讀取與寫入執行緒；回傳共用狀態與「讀取端結束」的通知。
fn start_threads(start: StartThreads<'_>) -> Result<(SessionParts, std::sync::mpsc::Receiver<()>), TerminalError> {
    let reader = start.master.try_clone_reader().map_err(|error| spawn_error("拿不到 PTY 的輸出", error))?;
    let writer = start.master.take_writer().map_err(|error| spawn_error("拿不到 PTY 的輸入", error))?;
    let recorder = start
        .record_dir
        .and_then(|dir| start_recorder(StartRecorder { dir, agent_id: start.agent_id, size: start.size }));
    let shared = Arc::new(Mutex::new(Shared {
        mirror: ScreenMirror::new(start.size),
        seq: 0,
        size: start.size,
        subscribers: Vec::new(),
        is_closed: false,
        recorder,
    }));
    let (done_sender, reader_done) = std::sync::mpsc::channel();
    let reader_shared = Arc::clone(&shared);
    let (input, input_queue) = std::sync::mpsc::channel::<String>();
    let reader_input = input.clone();
    let has_opened = Arc::new(AtomicBool::new(!cfg!(windows)));
    let reader_opened = Arc::clone(&has_opened);
    std::thread::Builder::new()
        .name(format!("pa-term-read-{}", start.agent_id))
        .spawn(move || read_until_eof(ReadLoop { reader, shared: reader_shared, done: done_sender, has_opened: reader_opened, input: reader_input }))
        .map_err(|error| spawn_error("無法開讀取執行緒", error))?;
    let agent_id = start.agent_id;
    std::thread::Builder::new()
        .name(format!("pa-term-write-{agent_id}"))
        .spawn(move || write_inputs(WriteLoop { writer, queue: input_queue, agent_id }))
        .map_err(|error| spawn_error("無法開寫入執行緒", error))?;
    Ok((SessionParts { has_opened, shared, master: Arc::new(Mutex::new(Some(start.master))), input }, reader_done))
}

struct StartRecorder<'a> {
    dir: &'a std::path::Path,
    agent_id: AgentId,
    size: TerminalSize,
}

fn start_recorder(start: StartRecorder<'_>) -> Option<StreamRecorder> {
    let started_at_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis())
        .unwrap_or(0);
    StreamRecorder::start(StartRecording { dir: start.dir, agent_id: start.agent_id, size: start.size, started_at_ms })
        .inspect_err(|error| eprintln!("[Pixel Agents] Terminal: 無法開錄製檔（{}）：{error}", start.dir.display()))
        .ok()
}

struct ReadLoop {
    reader: Box<dyn Read + Send>,
    shared: Arc<Mutex<Shared>>,
    done: std::sync::mpsc::Sender<()>,
    /// 開場的問答結束了（見 [`ConptyHandshake`]）
    has_opened: Arc<AtomicBool>,
    /// 回答 ConPTY 開場的詢問用（只有 Windows）。
    input: std::sync::mpsc::Sender<String>,
}

/// 讀取執行緒：一直讀到 EOF（或讀取錯誤：unix 的 EIO、Windows 的管道關閉都代表結束）。
fn read_until_eof(mut read: ReadLoop) {
    let mut buffer = vec![0_u8; READ_BUFFER_BYTES];
    let mut carry = Utf8Carry::default();
    let mut handshake = cfg!(windows).then(ConptyHandshake::default);
    loop {
        match read.reader.read(&mut buffer) {
            Ok(0) => break,
            Ok(count) => {
                let mut text = carry.decode(&buffer[..count]);
                if let Some(asking) = handshake.as_mut().filter(|asking| !asking.is_done) {
                    let step = asking.feed(&text);
                    if !step.reply.is_empty() {
                        // 寫入執行緒已經在跑；送不出去代表程序已經不在，不用回答
                        let _ = read.input.send(step.reply);
                    }
                    text = step.output;
                    if asking.is_done {
                        read.has_opened.store(true, Ordering::Release);
                    }
                }
                lock(&read.shared).publish(text);
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    let unfinished = handshake.take().map(ConptyHandshake::finish).unwrap_or_default();
    lock(&read.shared).publish(unfinished + &carry.finish());
    // 等待端可能已經逾時不等了；那時沒人收也沒關係
    let _ = read.done.send(());
}

struct WriteLoop {
    writer: Box<dyn Write + Send>,
    queue: std::sync::mpsc::Receiver<String>,
    agent_id: AgentId,
}

/// 寫入執行緒：session 被 drop（channel 關閉）或寫入失敗（程序已經不在）就結束。
fn write_inputs(mut write: WriteLoop) {
    for data in write.queue.iter() {
        if let Err(error) = write.writer.write_all(data.as_bytes()).and_then(|()| write.writer.flush()) {
            eprintln!("[Pixel Agents] Terminal: agent {} 輸入寫不進去（程序可能已結束）：{error}", write.agent_id);
            return;
        }
    }
}

/// 等待執行緒要的東西。不持有 session 本身（只有 Weak），session 才能在沒人用時被釋放。
struct Waiter {
    child: Box<dyn Child + Send + Sync>,
    session: Weak<TerminalSession>,
    shared: Arc<Mutex<Shared>>,
    master: MasterSlot,
    exit: Arc<watch::Sender<Option<TerminalExit>>>,
    reader_done: std::sync::mpsc::Receiver<()>,
    map: Weak<SessionMap>,
    agent_id: AgentId,
}

impl Waiter {
    fn run(mut self) {
        let exit = exit_from(self.child.wait());
        // 關掉 ConPTY：Windows 的輸出管道要等它關掉才會 EOF（關之前它會把剩下的輸出寫完）。
        // 先拿出來、放開鎖再 drop（ClosePseudoConsole 可能要等讀取端）。
        let master = lock(&self.master).take();
        drop(master);
        if self.reader_done.recv_timeout(Duration::from_millis(EXIT_OUTPUT_DRAIN_MS)).is_err() {
            eprintln!("[Pixel Agents] Terminal: agent {} 結束後輸出沒有在時限內讀完，不再等待", self.agent_id);
        }
        lock(&self.shared).close_output();
        // 自己從清單移除（TS 的 self-evict）：當掉的程序不能一直被當成「接得上」。只移除自己，不動同 id 的新終端機。
        if let Some(map) = self.map.upgrade() {
            let mut map = lock(&map);
            let is_same = map
                .get(&self.agent_id)
                .is_some_and(|current| std::ptr::eq(Arc::as_ptr(current), self.session.as_ptr()));
            if is_same {
                map.shift_remove(&self.agent_id);
            }
        }
        self.exit.send_replace(Some(exit));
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

    #[test]
    fn utf8_split_across_reads_is_carried_over() {
        let bytes = "a中😀".as_bytes();
        let mut carry = Utf8Carry::default();
        let pieces: Vec<String> = bytes.chunks(2).map(|chunk| carry.decode(chunk)).collect();
        assert_eq!(pieces.concat(), "a中😀");
        assert!(pieces.iter().all(|piece| !piece.contains(char::REPLACEMENT_CHARACTER)));
        assert_eq!(carry.finish(), "");
    }

    fn step(output: &str, reply: &str) -> HandshakeStep {
        HandshakeStep { output: output.to_owned(), reply: reply.to_owned() }
    }

    #[test]
    fn the_opening_questions_of_an_older_conpty_are_answered_and_hidden() {
        let mut asking = ConptyHandshake::default();
        assert_eq!(asking.feed("\x1b[6n\x1b[?25l"), step("\x1b[?25l", CONPTY_CURSOR_REPLY));
        // 一般文字出現後就不是開場了：程式自己問的交給前端回答
        assert_eq!(asking.feed("hi\x1b[c"), step("hi\x1b[c", ""));
        assert_eq!(asking.feed("\x1b[6n"), step("\x1b[6n", ""));
    }

    #[test]
    fn a_newer_conpty_also_asks_for_the_device_and_may_be_cut_anywhere() {
        let opening = "\x1b[1t\x1b[6n\x1b[c\x1b[?1004h\x1b[c";
        let expected = step("\x1b[1t\x1b[?1004h\x1b[c", &format!("{CONPTY_CURSOR_REPLY}{CONPTY_DEVICE_REPLY}"));
        assert_eq!(ConptyHandshake::default().feed(opening), expected);
        let mut asking = ConptyHandshake::default();
        let whole = opening.chars().map(|c| asking.feed(&c.to_string())).fold(HandshakeStep::default(), |all, next| HandshakeStep {
            output: all.output + &next.output,
            reply: all.reply + &next.reply,
        });
        assert_eq!(whole, expected);
    }

    #[test]
    fn an_unfinished_sequence_is_not_lost_when_the_output_ends() {
        let mut asking = ConptyHandshake::default();
        assert_eq!(asking.feed("\x1b[?25"), step("", ""));
        assert_eq!(asking.finish(), "\x1b[?25");
    }

    #[test]
    fn invalid_bytes_become_replacement_characters() {
        let mut carry = Utf8Carry::default();
        assert_eq!(carry.decode(b"a\xffb"), "a\u{FFFD}b");
        assert_eq!(carry.decode(&"中".as_bytes()[..1]), "");
        assert_eq!(carry.finish(), "\u{FFFD}");
    }
}

/// 真的開 PTY 的測試（Windows 用 cmd.exe，unix 用 sh）。
#[cfg(test)]
mod pty_tests {
    use super::*;

    fn shell_request(agent_id: AgentId) -> CreateTerminal {
        let env: BTreeMap<String, String> = std::env::vars().collect();
        let (command, args) = if cfg!(windows) {
            ("cmd.exe".to_owned(), vec!["/d".to_owned(), "/q".to_owned()])
        } else {
            ("sh".to_owned(), Vec::new())
        };
        CreateTerminal { agent_id, command, args, cwd: std::env::temp_dir(), env, size: None, is_waking: false }
    }

    async fn read_until(output: &mut mpsc::UnboundedReceiver<TerminalOutput>, needle: &str) -> String {
        let mut seen = String::new();
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        while !seen.contains(needle) {
            match tokio::time::timeout_at(deadline, output.recv()).await {
                Ok(Some(chunk)) => seen.push_str(&chunk.chunk),
                other => panic!("等不到 {needle:?}（{other:?}），目前收到：{seen:?}"),
            }
        }
        seen
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn spawns_echoes_reattaches_and_exits_with_code() {
        let sessions = TerminalSessions::new();
        let session = sessions.create(shell_request(1)).expect("開得起來");
        assert!(sessions.has(1));
        assert_eq!(session.size(), TerminalSize { cols: TERMINAL_DEFAULT_COLS, rows: TERMINAL_DEFAULT_ROWS });
        let mut first = session.attach().await;
        assert_eq!(first.replay.size, session.size());
        session.write("echo MARK-ONE\r");
        read_until(&mut first.output, "MARK-ONE").await;

        session.resize(TerminalSize { cols: 100, rows: 30 });
        let mut second = session.attach().await;
        assert_eq!(second.replay.size, TerminalSize { cols: 100, rows: 30 });
        assert!(second.replay.data.contains("MARK-ONE"), "{:?}", second.replay.data);
        assert!(second.replay.seq >= first.replay.seq);
        session.write("echo MARK-TWO\r");
        read_until(&mut second.output, "MARK-TWO").await;
        read_until(&mut first.output, "MARK-TWO").await;

        session.write("exit 3\r");
        let exit = tokio::time::timeout(Duration::from_secs(20), session.wait_exit()).await.expect("要結束");
        assert_eq!(exit.exit_code, 3);
        // exit 之前的輸出都已經送完，channel 已關閉
        while first.output.recv().await.is_some() {}
        assert_eq!(*first.exit.borrow(), Some(exit));
        assert!(!sessions.has(1), "結束後要從清單移除");
        // 結束後才 attach：照樣拿到畫面與 exit
        let late = session.attach().await;
        assert_eq!(*late.exit.borrow(), Some(exit));
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn dispose_kills_the_process_tree() {
        let sessions = TerminalSessions::new();
        let session = sessions.create(shell_request(2)).expect("開得起來");
        let mut attached = session.attach().await;
        // 開一個孫程序，確認結束時一起收掉（不會卡住 wait）
        let grandchild = if cfg!(windows) { "ping -n 60 127.0.0.1\r" } else { "sleep 60\r" };
        session.write(grandchild);
        tokio::time::sleep(Duration::from_millis(500)).await;
        sessions.dispose(2);
        assert!(!sessions.has(2));
        let exit = tokio::time::timeout(Duration::from_secs(10), session.wait_exit()).await.expect("要結束");
        if cfg!(windows) {
            // 關掉 ConPTY 時 cmd.exe 以 STATUS_CONTROL_C_EXIT 結束（跟 node-pty 的 kill 一樣）
            assert_eq!(exit.exit_code, i64::from(0xC000_013A_u32 as i32));
        }
        while attached.output.recv().await.is_some() {}
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn shutdown_waits_for_every_terminal() {
        let sessions = TerminalSessions::new();
        let one = sessions.create(shell_request(3)).expect("開得起來");
        let two = sessions.create(shell_request(4)).expect("開得起來");
        let started = std::time::Instant::now();
        tokio::time::timeout(Duration::from_secs(10), sessions.shutdown()).await.expect("要在保底時間內結束");
        assert!(one.exit_status().is_some() && two.exit_status().is_some());
        // 剛開就關也要讓程序自己結束，不是等到強制結束
        assert!(started.elapsed() < Duration::from_millis(TERMINAL_KILL_GRACE_MS), "花了 {:?}", started.elapsed());
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn what_a_short_lived_program_printed_is_still_readable_after_it_exits() {
        let sessions = TerminalSessions::new();
        let args = if cfg!(windows) {
            vec!["/d".to_owned(), "/c".to_owned(), "echo WHY-IT-DIED& exit 7".to_owned()]
        } else {
            vec!["-c".to_owned(), "echo WHY-IT-DIED; exit 7".to_owned()]
        };
        let session = sessions.create(CreateTerminal { args, ..shell_request(6) }).expect("開得起來");
        let exit = tokio::time::timeout(Duration::from_secs(20), session.wait_exit()).await.expect("要結束");
        assert_eq!(exit.exit_code, 7);
        assert!(session.screen_text().contains("WHY-IT-DIED"), "{:?}", session.screen_text());
        assert!(!session.is_terminating());
    }

    #[test]
    fn missing_command_is_a_spawn_error() {
        let sessions = TerminalSessions::new();
        let request =
            CreateTerminal { command: "definitely-not-a-command-xyz".into(), args: Vec::new(), ..shell_request(5) };
        assert!(matches!(sessions.create(request), Err(TerminalError::Spawn(_))));
        assert!(!sessions.has(5));
    }
}
