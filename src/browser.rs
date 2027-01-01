//! 內建瀏覽器：只有一個瀏覽器、很多分頁（像 Chrome），每個分頁一個子 webview（label `browser-<組>-<分頁編號>`）。
//! 分頁依「屬於哪個 Claude session」分成好幾組（組編號由這裡自己發，不是辦公室裡的角色）：每個 session 的 Claude 只操作自己那一組，
//! 組裡的「目前分頁」就是 Claude 這次操作的分頁；網頁用 target=_blank／window.open 開新視窗時在同一組開新分頁。
//! 瀏覽器有兩種擺法，都是同一條工具列 `popbar-top`、最下面對話列 `popbar-chat`（都是 dist/browser-window.html）加上分頁的網頁：
//! 獨立的瀏覽器視窗（label `popwin-browser`），或主視窗最右邊一欄（工具列與網頁直接掛在主視窗上，位置由主畫面的 browser.js 用 browser_dock_rect 告訴我們）。
//! 工具列的鈕在兩種擺法之間切換（browser_switch_placement）。分頁列把全部組的分頁排成一條，Claude 開的分頁標上它的名字；使用者點哪一頁就看哪一頁（SHOWN），
//! 那一頁也變成它那一組的目前分頁。視窗沒開時，分頁搬回主視窗藏著（主視窗不顯示網頁），Claude 照樣在背景操作。
//! 所有分頁共用小程式的 WebView2 資料夾，cookie 與登入狀態共通、重開也會留著。
//!
//! agent 操作：小程式在 127.0.0.1 開一個只收本機連線的控制埠，埠號與 token 寫進 app 資料夾的 browser-control.json，
//! pixel-agents-mcp 讀檔連進來（一行 JSON 請求、一行 JSON 回應）。要在網頁裡執行的動作用 eval 注入，
//! 結果由網頁呼叫 browser_report 指令送回來（capabilities/browser.json 只開放這一個指令給外部網站）。
//! 省 token 與加速：元素編號在多次讀取間維持不變（WeakMap），點擊／輸入完直接回「變化」（新增、消失的元素）而不是讓 agent 重讀整頁，
//! browser_read 可選只要元素／只要主要內容／某個區塊與字數上限，另有 browser_find、browser_extract、browser_wait 與批次的 browser_do。
//! 前景／背景：預設背景（不切換使用者的畫面、不搶焦點），網頁放在螢幕外保持運作；需要使用者看時用 foreground 參數或 browser_show。
//! 不屬於任何 session 的那一組是「使用者的分頁」（只有一組，🌐 與視窗的 ＋ 都開在這裡）；認不出是哪個 session 的 agent（外部 agent）用它。
//! 小程式裡的 session 自己沒有分頁時，開一組自己的，不會去動使用者的分頁。關掉瀏覽器視窗＝分頁搬回主視窗藏著。

use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc, Condvar, Mutex,
    },
    time::Duration,
};

use serde_json::{json, Value};
use tauri::{
    webview::PageLoadEvent, AppHandle, LogicalPosition, LogicalSize, Manager, Webview,
    WebviewBuilder, WebviewUrl, Window, WindowEvent, Wry,
};

const LABEL_PREFIX: &str = "browser-";
/// arm_shell_launch 的 kind：開的是瀏覽器角色
pub const LAUNCH_KIND: &str = "browser";
pub const CONTROL_FILE: &str = "browser-control.json";
const MAIN_WINDOW: &str = "main";
const HOME_URL: &str = "https://www.google.com/";
const SEARCH_URL: &str = "https://www.google.com/search?q=";
const SCRIPT_TIMEOUT: Duration = Duration::from_secs(15);
const LOAD_TIMEOUT: Duration = Duration::from_secs(30);
// 尺寸下限；看不見時寬高給 0 也不會出錯
const HIDDEN_SIZE: f64 = 1.0;
// 還沒放到畫面上的瀏覽器用一般視窗大小排版，頁面才不會被當成手機版或擠成一條
const BACKGROUND_WIDTH: f64 = 1280.0;
const BACKGROUND_HEIGHT: f64 = 800.0;
const MAX_TEXT_CHARS: usize = 20_000;
const MAX_ELEMENTS: usize = 300;
// 錄影中點擊前，圈圈先顯示這麼久再點（點下去可能馬上換頁）
const CLICK_MARK_WAIT: Duration = Duration::from_millis(300);

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// 送到某個 webview 執行、等它用 browser_report 回覆的請求。記下目標 webview 的 label：
/// 外部網站也呼叫得到 browser_report，編號又是遞增的，只有從同一個 webview 送回來的回覆才算數
/// （不然任何分頁都能替主畫面的確認視窗回「允許」）
struct PendingReport {
    sender: mpsc::Sender<Result<String, String>>,
    label: String,
}
static PENDING: Mutex<Option<HashMap<u64, PendingReport>>> = Mutex::new(None);

/// 回覆要對上的請求：哪一個編號、從哪個 webview 送來
struct ReportClaim<'a> {
    id: u64,
    caller: &'a str,
}

/// 編號對得上、而且是從當初送去的 webview 回來的，才取出等待者；對不上的不動它（真正的回覆之後還能進來）
fn take_report(pending: &mut HashMap<u64, PendingReport>, ReportClaim { id, caller }: ReportClaim) -> Option<mpsc::Sender<Result<String, String>>> {
    if pending.get(&id)?.label != caller {
        return None;
    }
    pending.remove(&id).map(|entry| entry.sender)
}

/// 正在選取（✂ 框選／▢ 元素）的瀏覽器 → 注入了選取腳本的那個分頁的 label。
/// browser_selection 只收這個分頁送來的、而且只收一次（選完一次就結束），外部網站不能自己塞選取進來，也不能替別的瀏覽器送
static PICKING: Mutex<Option<HashMap<u64, String>>> = Mutex::new(None);

/// 選取結果要對上的選取：哪個瀏覽器、從哪個 webview 送來
struct PickClaim<'a> {
    id: u64,
    caller: &'a str,
}

/// 這個瀏覽器正在選取、而且是注入選取腳本的那個分頁送來的，才收下並結束這次選取
fn take_pick(picking: &mut HashMap<u64, String>, PickClaim { id, caller }: PickClaim) -> bool {
    if picking.get(&id).map(String::as_str) != Some(caller) {
        return false;
    }
    picking.remove(&id);
    true
}
// 下一個分頁組的編號；組 → 屬於哪個 Claude session（agent 編號，None＝不屬於任何 session，例如首頁工作區的）
static NEXT_BROWSER: AtomicU64 = AtomicU64::new(1);
static OWNERS: Mutex<Option<HashMap<u64, Option<u64>>>> = Mutex::new(None);
// 各瀏覽器頁面載入完成的次數；開網址時等它變化
static LOADS: (Mutex<Option<HashMap<u64, u64>>>, Condvar) = (Mutex::new(None), Condvar::new());
// agent 上次操作的瀏覽器：read／click 沒指定時用它
static LAST_USED: Mutex<Option<u64>> = Mutex::new(None);
/// 最近看過的 Claude session 綁的瀏覽器（工作區的「綁定」，由頁面用 browser_prefer 告訴我們）：agent 沒指定 browser 時優先用它
static PREFERRED: Mutex<Option<u64>> = Mutex::new(None);

/// 畫面上每個 Claude session：它的 agent 編號
#[derive(Clone, Copy)]
struct SessionInfo {
    agent: u64,
}
static SESSIONS: Mutex<Option<HashMap<String, SessionInfo>>> = Mutex::new(None);
// 不認得的 session 最多等 1.5 秒讓畫面對到它（不是小程式裡開的 Claude 就會等滿，之後照舊規則挑瀏覽器）
const SESSION_WAIT_STEP: Duration = Duration::from_millis(150);
const SESSION_WAIT_STEPS: usize = 10;

/// 一個瀏覽器角色的分頁：order 是左到右的順序，active 是目前顯示的那一個
struct Tabs {
    order: Vec<u64>,
    active: u64,
}

// 瀏覽器角色 id → 它的分頁
static TABS: Mutex<Option<HashMap<u64, Tabs>>> = Mutex::new(None);
static NEXT_TAB: AtomicU64 = AtomicU64::new(1);
// 使用者在瀏覽器視窗正在看的分頁（組, 分頁）；背景操作時不是它的才會被移到視窗外
static SHOWN: Mutex<Option<(u64, u64)>> = Mutex::new(None);
// 收起來之前最後看的那一頁：用開關再打開時接著看它（SHOWN 收起時要清掉，不然背景操作會以為使用者還在看）
static LAST_SHOWN: Mutex<Option<(u64, u64)>> = Mutex::new(None);

fn shown_tab() -> Option<(u64, u64)> {
    SHOWN.lock().ok().and_then(|current| *current)
}

/// 使用者正在看這一組的目前分頁（agent 操作的就是它，不用另外搬到螢幕外）
fn is_active_shown(id: u64) -> bool {
    active_tab(id).is_some_and(|tab| shown_tab() == Some((id, tab)))
}

fn owner_of(id: u64) -> Option<u64> {
    OWNERS.lock().ok()?.as_ref()?.get(&id).copied().flatten()
}

/// 這個 session（agent）的分頁組；有好幾組時用最早的
fn owned_by(agent: u64) -> Option<u64> {
    let owners = OWNERS.lock().ok()?;
    owners.as_ref()?.iter().filter(|(id, owner)| **owner == Some(agent) && browser_exists(**id)).map(|(id, _)| *id).min()
}
// 背景操作中的瀏覽器 → 最後一次操作的時間；閒置一陣子就收回去（藏起來，不佔資源）
static AWAKE: Mutex<Option<HashMap<u64, std::time::Instant>>> = Mutex::new(None);
const AWAKE_IDLE: Duration = Duration::from_secs(90);
// 最近這麼久內 agent 操作過的瀏覽器，才算「agent 正在用」：這段時間內跳出的對話框由 browser_dialog 的設定處理，
// 其他時候（使用者自己在用）照原本跳出視窗
const AGENT_ACTIVE_WINDOW: Duration = Duration::from_secs(10);
const OFFSCREEN: f64 = -20000.0;
/// Mac 只往左移：WebKit 會把網頁超出標題列上方的距離當成要避開的邊界，往上移兩萬點的話，
/// 網頁的可視高度會變成負的（innerHeight -19232），版面全壞、截圖全白。貼齊頂端也會少掉標題列那 32 點，所以放在它下面
const OFFSCREEN_TOP: f64 = if cfg!(target_os = "macos") { 100.0 } else { OFFSCREEN };
// 「沒有分頁就建第一個」要一次只讓一條執行緒做，不然同時有人量位置、有人讀分頁，會各建一個
static FIRST_TAB: Mutex<()> = Mutex::new(());
// 瀏覽器放在哪：藏著（分頁在主視窗裡藏著）、獨立視窗、主視窗最右邊一欄
#[derive(Debug, PartialEq, Clone, Copy)]
enum HostPlacement {
    Hidden,
    Window,
    Dock,
}
static HOST: Mutex<HostPlacement> = Mutex::new(HostPlacement::Hidden);
// 右欄在主視窗裡的位置（邏輯像素：x, y, 寬, 高），主畫面量好告訴我們
static DOCK_RECT: Mutex<Option<(f64, f64, f64, f64)>> = Mutex::new(None);
// 右欄被主畫面的浮層（設定、確認視窗、選單）蓋到：原生網頁永遠在最上面，先整欄藏起來
static DOCK_COVERED: AtomicBool = AtomicBool::new(false);
const BROWSER_WINDOW: &str = "popwin-browser";
pub const POP_BAR_PREFIX: &str = "popbar-";
const POP_BAR: &str = "popbar-top";
const POP_CHAT: &str = "popbar-chat";
// 每一組屬於誰的名字（空字串＝使用者自己的）：瀏覽器 id → 名字（主畫面的 browser.js 用 browser_pop_owner 告訴我們），分頁列與視窗標題用
static POP_OWNERS: Mutex<Option<HashMap<u64, String>>> = Mutex::new(None);
// 每一組屬於的 Claude 的小頭像（data: URL 的 PNG，主畫面從頭像卡片的畫布截的）：瀏覽器 id → 圖
static POP_AVATARS: Mutex<Option<HashMap<u64, String>>> = Mutex::new(None);
// 瀏覽器視窗對話列「送給」選單的選項：瀏覽器 id → { list: [{ id, name }], preferred }
static POP_TARGETS: Mutex<Option<HashMap<u64, Value>>> = Mutex::new(None);
// 跟 dist/browser-window.html 一樣：上面工具列（分頁列 30 + 網址列 34），最下面對話列 44（可以收起來）
const POP_BAR_HEIGHT: f64 = 64.0;
const POP_CHAT_HEIGHT: f64 = 44.0;
// 對話列（連同框選）展開著沒有；預設收起來，看起來像一般瀏覽器視窗
static CHAT_OPEN: AtomicBool = AtomicBool::new(false);
// 正在截圖標註：對話列（annotator.js 跑在裡面）暫時撐滿網頁區域，網頁先藏起來
static ANNOTATING: AtomicBool = AtomicBool::new(false);
// 瀏覽紀錄面板開著：上面的工具列撐滿瀏覽器（面板畫在它裡面），網頁先藏起來
static HISTORY_OPEN: AtomicBool = AtomicBool::new(false);
const ANNOTATOR_SCRIPT: &str = include_str!("annotator.js");
const POP_WIDTH: f64 = 1200.0;
const POP_HEIGHT: f64 = 860.0;
const POP_GRAB_OFFSET: f64 = 40.0;
// (瀏覽器 id, 分頁) → 網頁標題，分頁列顯示用
static TITLES: Mutex<Option<HashMap<(u64, u64), String>>> = Mutex::new(None);

fn label_of(id: u64, tab: u64) -> String {
    format!("{LABEL_PREFIX}{id}-{tab}")
}

pub(crate) fn parse_label(label: &str) -> Option<(u64, u64)> {
    let (id, tab) = label.strip_prefix(LABEL_PREFIX)?.split_once('-')?;
    Some((id.parse().ok()?, tab.parse().ok()?))
}

fn with_tabs<T>(f: impl FnOnce(&mut HashMap<u64, Tabs>) -> T) -> Option<T> {
    TABS.lock().ok().map(|mut tabs| f(tabs.get_or_insert_with(HashMap::new)))
}

fn active_tab(id: u64) -> Option<u64> {
    with_tabs(|tabs| tabs.get(&id).map(|t| t.active)).flatten()
}

fn tab_order(id: u64) -> Vec<u64> {
    with_tabs(|tabs| tabs.get(&id).map(|t| t.order.clone()).unwrap_or_default()).unwrap_or_default()
}

fn set_title(id: u64, tab: u64, title: String) {
    if let Ok(mut titles) = TITLES.lock() {
        titles.get_or_insert_with(HashMap::new).insert((id, tab), title);
    }
}

fn title_of(id: u64, tab: u64) -> String {
    TITLES.lock().ok().and_then(|t| t.as_ref()?.get(&(id, tab)).cloned()).unwrap_or_default()
}

/// 這個瀏覽器角色的目前分頁的 webview；沒有這個瀏覽器就 None（不會建新的）
pub(crate) fn active_webview(app: &AppHandle, id: u64) -> Option<Webview<Wry>> {
    app.get_webview(&label_of(id, active_tab(id)?))
}

/// 這個瀏覽器角色目前分頁的 webview label
pub(crate) fn active_label(id: u64) -> Option<String> {
    Some(label_of(id, active_tab(id)?))
}

/// agent 最近有沒有在操作這個瀏覽器（見 wake 記的時間）
pub(crate) fn is_agent_active(id: u64) -> bool {
    AWAKE.lock().ok().and_then(|awake| awake.as_ref()?.get(&id).map(|at| at.elapsed() < AGENT_ACTIVE_WINDOW)).unwrap_or(false)
}

fn browser_exists(id: u64) -> bool {
    active_tab(id).is_some()
}

fn host_placement() -> HostPlacement {
    HOST.lock().map(|host| *host).unwrap_or(HostPlacement::Hidden)
}

fn set_host(next: HostPlacement) {
    if let Ok(mut host) = HOST.lock() {
        *host = next;
    }
}

/// 瀏覽器有沒有擺出來（獨立視窗或右欄）：有的話工具列在、使用者看得到分頁
fn is_browser_shown() -> bool {
    host_placement() != HostPlacement::Hidden
}

/// 所有分頁組，依編號排
fn group_ids() -> Vec<u64> {
    let mut ids: Vec<u64> = with_tabs(|tabs| tabs.keys().copied().collect()).unwrap_or_default();
    ids.sort_unstable();
    ids
}

/// 這一組屬於哪個 session：回傳那個 session 的 agent 編號
fn bound_agent_of(id: u64) -> Option<u64> {
    owner_of(id)
}

/// 使用者自己的那一組（不屬於任何 session）；只會有一組，有好幾組時用最早的
fn shared_group() -> Option<u64> {
    let owners = OWNERS.lock().ok()?;
    owners.as_ref()?.iter().filter(|(id, owner)| owner.is_none() && browser_exists(**id)).map(|(id, _)| *id).min()
}

/// 瀏覽器視窗上方的工具列（dist/browser-window.html）
fn pop_bar(app: &AppHandle) -> Option<Webview<Wry>> {
    app.get_webview(POP_BAR)
}

/// 瀏覽器視窗最下面的對話列（同一個 html，part=chat）
fn pop_chat(app: &AppHandle) -> Option<Webview<Wry>> {
    app.get_webview(POP_CHAT)
}

fn is_chat_open() -> bool {
    CHAT_OPEN.load(Ordering::SeqCst)
}

fn is_pop_annotating() -> bool {
    ANNOTATING.load(Ordering::SeqCst)
}

/// 兩條工具列都送（它們各自只處理自己認得的函式）
fn eval_pop_bars(app: &AppHandle, script: &str) {
    pop_bar(app).into_iter().chain(pop_chat(app)).for_each(|webview| {
        let _ = webview.eval(script);
    });
}

/// 請工具列馬上重抓分頁與狀態（它也會每 0.5 秒自己抓一次）
fn refresh_pop_bars(app: &AppHandle) {
    eval_pop_bars(app, "window.__paWindowRefresh?.()");
}

fn set_chat_open(app: &AppHandle, is_open: bool) {
    CHAT_OPEN.store(is_open, Ordering::SeqCst);
    layout_window(app);
    eval_pop_bars(app, &format!("window.__paPopChatOpen?.({is_open})"));
}

/// 彈出視窗工具列的「✂」：請對話列開始截圖標註（截圖、撐滿、標註都在對話列那邊做，見 dist/browser-window.html 的 __paPopAnnotate）
#[tauri::command]
pub async fn browser_pop_annotate(app: AppHandle, id: u64) -> Result<(), String> {
    // 截的是 id 這一組（工具列傳來的、使用者正在看的那一組）；對話列只有一條
    let _ = id;
    if !is_chat_open() {
        set_chat_open(&app, true);
    }
    let chat = pop_chat(&app).ok_or("找不到瀏覽器視窗的對話列")?;
    chat.eval(format!("{ANNOTATOR_SCRIPT}
window.__paPopAnnotate?.();")).map_err(|e| e.to_string())
}

/// 標註開始／結束：開始時對話列撐滿網頁區域、網頁藏起來（原生網頁永遠蓋在最上面，不藏的話標註畫面會被擋住）
#[tauri::command]
pub async fn browser_pop_annotating(app: AppHandle, id: u64, on: bool) {
    let _ = id;
    ANNOTATING.store(on, Ordering::SeqCst);
    layout_window(&app);
}

/// 彈出視窗工具列的「💬」：展開／收起最下面的對話列與框選按鈕
#[tauri::command]
pub async fn browser_pop_chat(app: AppHandle, id: u64, open: bool) {
    let _ = id;
    set_chat_open(&app, open);
}

/// 主畫面與每個彈出視窗的工具列都送一份（錄影狀態、下載提示這類全部畫面都要知道的事）
pub fn eval_everywhere(app: &AppHandle, script: &str) {
    app.webviews()
        .into_iter()
        .filter(|(label, _)| label == MAIN_WINDOW || label.starts_with(POP_BAR_PREFIX))
        .for_each(|(_, webview)| {
            let _ = webview.eval(script);
        });
}

/// 分頁 webview 的 label → 瀏覽器 id（錄影快捷鍵用）
pub fn browser_id_of(label: &str) -> Option<u64> {
    parse_label(label).map(|(id, _)| id)
}

fn pop_targets(id: u64) -> Value {
    POP_TARGETS.lock().ok().and_then(|targets| targets.as_ref()?.get(&id).cloned()).unwrap_or(Value::Null)
}

fn pop_owner(id: u64) -> String {
    POP_OWNERS.lock().ok().and_then(|owners| owners.as_ref()?.get(&id).cloned()).unwrap_or_default()
}

/// 瀏覽器視窗的標題（純計算）：正在看的是 Claude 的分頁時，誰的放最前面；使用者自己的分頁不標
fn pop_title(owner: &str, page: &str) -> String {
    if owner.is_empty() {
        return format!("{page} — 瀏覽器 — 工坊");
    }
    format!("【{owner}】{page} — 瀏覽器 — 工坊")
}

/// 主畫面告訴我們這一組屬於誰（名字，空字串＝使用者自己的）、那個 Claude 的小頭像，以及對話列「送給」可以選哪些 Claude、預設哪一個
#[tauri::command]
pub async fn browser_pop_owner(app: AppHandle, id: u64, owner: String, avatar: Option<String>, targets: Value) {
    if let Ok(mut owners) = POP_OWNERS.lock() {
        owners.get_or_insert_with(HashMap::new).insert(id, owner);
    }
    // 只收圖片的 data: URL（工具列會把它當 <img> 的來源）
    if let (Ok(mut avatars), Some(avatar)) = (POP_AVATARS.lock(), avatar.filter(|url| url.starts_with("data:image/png;base64,"))) {
        avatars.get_or_insert_with(HashMap::new).insert(id, avatar);
    }
    if let Ok(mut all) = POP_TARGETS.lock() {
        all.get_or_insert_with(HashMap::new).insert(id, targets);
    }
    layout_window(&app);
    refresh_pop_bars(&app);
}

fn browser_window(app: &AppHandle) -> Option<Window<Wry>> {
    app.get_window(BROWSER_WINDOW)
}

/// 分頁要放在哪個視窗：獨立視窗開著就放那裡（所有組都是），不然放主視窗（右欄或藏著）
fn host_window(app: &AppHandle) -> Result<Window<Wry>, String> {
    let window = if host_placement() == HostPlacement::Window { browser_window(app) } else { None };
    window
        .or_else(|| app.get_window(MAIN_WINDOW))
        .ok_or_else(|| "找不到主視窗".to_string())
}

/// 分頁清單變了：通知主畫面重抓 browser_groups（browser.js 的 __paBrowserTabsChanged）。
/// 一次操作常連發好幾下（建立、載入完、標題變；全部組一起重排），合併成一次
static TABS_CHANGED: crate::page_notice::PageNotice = crate::page_notice::PageNotice::new("window.__paBrowserTabsChanged?.()");

/// agent 要使用者接手這個瀏覽器（foreground／browser_show）：只讓放著它的視窗在工作列閃一下，
/// 不切畫面、不還原最小化、不搶任何焦點（使用者決定的：瀏覽器的任何操作都像在背景完成）；使用者有空再自己點過去
fn reveal(app: &AppHandle, id: u64) {
    // 主畫面的 🌐 把這一頁算成「還沒看」：視窗關著時，使用者按 🌐 就直接看這一頁
    if let Some(tab) = active_tab(id) {
        eval_main(app, format!("window.__paBrowserAttention?.({id}, {tab})"));
    }
    let Ok(window) = host_window(app) else { return };
    if let Err(e) = window.request_user_attention(Some(tauri::UserAttentionType::Informational)) {
        eprintln!("[browser] 工作列提示失敗：{e}");
    }
}

/// 瀏覽器視窗裡每一個分頁該怎麼放
#[derive(Debug, PartialEq, Clone, Copy)]
enum Placement {
    // 使用者正在看的：放在工具列下面
    Content,
    // agent 正在背景操作、使用者沒在看的：放在視窗外面繼續跑（藏起來的網頁有些動作不會完成）
    Offscreen,
    Hidden,
}

/// 一個分頁（組, 分頁）怎麼放（純計算）：working 是 agent 正在操作的各組目前分頁
fn placement_of(tab: (u64, u64), shown: Option<(u64, u64)>, working: &[(u64, u64)]) -> Placement {
    if shown == Some(tab) {
        return Placement::Content;
    }
    if working.contains(&tab) {
        return Placement::Offscreen;
    }
    Placement::Hidden
}

/// 使用者正在看的分頁不在了（關掉了）：改看同一組的目前分頁，那一組也沒了就看使用者自己那一組，再沒有就看第一組（純計算）
fn fallback_shown(shown: Option<(u64, u64)>, groups: &[(u64, Vec<u64>, u64)], shared: Option<u64>) -> Option<(u64, u64)> {
    let has = |(id, tab): (u64, u64)| groups.iter().any(|(group, tabs, _)| *group == id && tabs.contains(&tab));
    if let Some(current) = shown.filter(|current| has(*current)) {
        return Some(current);
    }
    let active_of = |id: u64| groups.iter().find(|(group, _, _)| *group == id).map(|(group, _, active)| (*group, *active));
    shown
        .and_then(|(id, _)| active_of(id))
        .or_else(|| shared.and_then(active_of))
        .or_else(|| groups.first().map(|(group, _, active)| (*group, *active)))
}

/// agent 正在操作（最近 AWAKE_IDLE 內動過）的各組目前分頁
fn working_tabs() -> Vec<(u64, u64)> {
    let awake: Vec<u64> = AWAKE.lock().ok().and_then(|awake| Some(awake.as_ref()?.keys().copied().collect())).unwrap_or_default();
    awake.into_iter().filter_map(|id| Some((id, active_tab(id)?))).collect()
}

/// 邏輯像素：x, y, 寬, 高
type ViewRect = (f64, f64, f64, f64);

/// 瀏覽器擺在哪個視窗、哪一塊（邏輯像素：x, y, 寬, 高）
fn view_area(app: &AppHandle) -> Option<(Window<Wry>, ViewRect)> {
    match host_placement() {
        HostPlacement::Hidden => None,
        HostPlacement::Window => {
            let window = browser_window(app)?;
            let (size, scale) = (window.inner_size().ok()?, window.scale_factor().ok()?);
            let size = size.to_logical::<f64>(scale);
            Some((window, (0.0, 0.0, size.width, size.height)))
        }
        HostPlacement::Dock => {
            let rect = DOCK_RECT.lock().ok().and_then(|rect| *rect)?;
            Some((app.get_window(MAIN_WINDOW)?, rect))
        }
    }
}

/// 網頁放得下的最小寬高；再小頁面就等於壞掉（agent 看不到、也打不進字）
const MIN_VIEWPORT: f64 = 100.0;

fn is_usable_viewport((width, height): (f64, f64)) -> bool {
    width >= MIN_VIEWPORT && height >= MIN_VIEWPORT
}

/// 瀏覽器的排版：上面工具列，中間是使用者正在看的分頁，agent 在背景操作的放視窗外，其他藏起來
fn layout_window(app: &AppHandle) {
    let Some((window, (left, top_edge, width, height))) = view_area(app) else { return };
    // 右欄被主畫面的浮層蓋到：工具列與網頁都先藏起來（agent 在背景操作的照樣放在畫面外）
    let is_covered = host_placement() == HostPlacement::Dock && DOCK_COVERED.load(Ordering::SeqCst);
    let groups: Vec<(u64, Vec<u64>, u64)> = group_ids().into_iter().filter_map(|id| Some((id, tab_order(id), active_tab(id)?))).collect();
    let shown = fallback_shown(shown_tab(), &groups, shared_group());
    if let Ok(mut current) = SHOWN.lock() {
        *current = shown;
    }
    if let (Ok(mut last), Some(shown)) = (LAST_SHOWN.lock(), shown) {
        *last = Some(shown);
    }
    if let Some(bar) = pop_bar(app) {
        let _ = bar.set_position(LogicalPosition::new(left, top_edge));
        let bar_height = if HISTORY_OPEN.load(Ordering::SeqCst) { height.max(POP_BAR_HEIGHT) } else { POP_BAR_HEIGHT };
        let _ = bar.set_size(LogicalSize::new(width, bar_height));
        let _ = if is_covered { bar.hide() } else { bar.show() };
    }
    let is_annotating = is_pop_annotating();
    let chat_height = if is_chat_open() { POP_CHAT_HEIGHT } else { 0.0 };
    if let Some(chat) = pop_chat(app) {
        // 標註時對話列撐滿工具列以下（上面是截圖、最下面還是原本的對話列）
        let top = if is_annotating { POP_BAR_HEIGHT } else { (height - POP_CHAT_HEIGHT).max(0.0) };
        let _ = chat.set_position(LogicalPosition::new(left, top_edge + top));
        let _ = chat.set_size(LogicalSize::new(width, (height - top).max(POP_CHAT_HEIGHT)));
        let _ = if (chat_height > 0.0 || is_annotating) && !is_covered { chat.show() } else { chat.hide() };
    }
    let working = working_tabs();
    for (id, tabs, _) in &groups {
        for tab in tabs {
            let Some(webview) = app.get_webview(&label_of(*id, *tab)) else { continue };
            // 標註時網頁先藏起來（原生網頁永遠蓋在最上面）
            let placement = match placement_of((*id, *tab), shown, &working) {
                Placement::Content if is_annotating || is_covered || HISTORY_OPEN.load(Ordering::SeqCst) => Placement::Hidden,
                other => other,
            };
            let content_size = (width, height - POP_BAR_HEIGHT - chat_height);
            // 視窗最小化或右欄收起時量到的區塊接近 0：改用視窗外的一般大小，否則頁面 innerWidth 變 1，截圖空白、打不進字
            let placement = match placement {
                Placement::Content if !is_usable_viewport(content_size) => Placement::Offscreen,
                other => other,
            };
            match placement {
                Placement::Content => {
                    let _ = webview.set_position(LogicalPosition::new(left, top_edge + POP_BAR_HEIGHT));
                    let _ = webview.set_size(LogicalSize::new(content_size.0, content_size.1));
                    let _ = webview.show();
                }
                Placement::Offscreen => {
                    let _ = webview.set_position(LogicalPosition::new(OFFSCREEN, OFFSCREEN_TOP));
                    let _ = webview.set_size(LogicalSize::new(BACKGROUND_WIDTH, BACKGROUND_HEIGHT));
                    let _ = webview.show();
                }
                Placement::Hidden => {
                    let _ = webview.hide();
                }
            }
        }
    }
    let page = shown.map(|(id, tab)| title_of(id, tab)).filter(|t| !t.is_empty()).unwrap_or_else(|| "新分頁".to_string());
    let owner = shown.map(|(id, _)| pop_owner(id)).unwrap_or_default();
    // 右欄在主視窗裡，主視窗的標題不動
    if host_placement() == HostPlacement::Window {
        let _ = window.set_title(&pop_title(&owner, &page));
    }
}

/// 分頁有變（開、關、切換、換網址或標題）：請頁面重畫分頁列，並重新放一次網頁
fn notify_tabs(app: &AppHandle, id: u64) {
    TABS_CHANGED.send(app);
    if is_browser_shown() {
        layout_window(app);
        refresh_pop_bars(app);
    }
    // 在錄影的話，錄影跟著換到新的目前分頁
    crate::recording::follow(app, id, active_webview(app, id));
}

fn main_webview(app: &AppHandle) -> Option<Webview<Wry>> {
    app.get_webview(MAIN_WINDOW)
}

fn eval_main(app: &AppHandle, script: String) {
    if let Some(main) = main_webview(app) {
        let _ = main.eval(script);
    }
}

/// 目前所有瀏覽器（取各自的目前分頁），依 id 排
fn browsers(app: &AppHandle) -> Vec<(u64, Webview<Wry>)> {
    let mut ids: Vec<u64> = with_tabs(|tabs| tabs.keys().copied().collect()).unwrap_or_default();
    ids.sort_unstable();
    ids.into_iter().filter_map(|id| Some((id, active_webview(app, id)?))).collect()
}

fn on_page_load(webview: &Webview<Wry>) {
    let Some((id, _)) = parse_label(webview.label()) else {
        return;
    };
    let (counts, changed) = &LOADS;
    if let Ok(mut counts) = counts.lock() {
        *counts.get_or_insert_with(HashMap::new).entry(id).or_insert(0) += 1;
        changed.notify_all();
    }
    if let (Ok(url), Some((_, tab))) = (webview.url(), parse_label(webview.label())) {
        crate::browser_history::note_visit(url.as_str(), &title_of(id, tab), &pop_owner(id));
    }
    notify_tabs(webview.app_handle(), id);
}

/// 拿某個瀏覽器角色的目前分頁的 webview；還沒有這個瀏覽器就建第一個分頁（藏著）
fn browser(app: &AppHandle, id: u64) -> Result<Webview<Wry>, String> {
    if let Some(webview) = active_webview(app, id) {
        return Ok(webview);
    }
    let _only_one = FIRST_TAB.lock().map_err(|e| e.to_string())?;
    if let Some(webview) = active_webview(app, id) {
        return Ok(webview);
    }
    let tab = create_tab(app, id, None)?;
    app.get_webview(&label_of(id, tab)).ok_or_else(|| "開瀏覽器失敗".to_string())
}

/// 內建瀏覽器的分頁可以去的地方：一般網頁、空白頁、網頁自己產生的 blob（例如 PDF 預覽）。
/// file:、自訂 scheme 等本機位置一律不去
fn is_web_navigation(url: &tauri::Url) -> bool {
    matches!(url.scheme(), "http" | "https" | "about" | "blob")
}

/// 在這個瀏覽器角色開一個新分頁（藏著），並設成目前分頁；url 沒給就開首頁。回傳分頁編號
/// 一組瀏覽器最多幾個分頁：每個分頁是一個 webview（約 +230 MB），網頁不停 window.open 或 agent 失控不能開到記憶體爆掉
const MAX_TABS_PER_GROUP: usize = 20;

// (組, 分頁) → 點出它的那個分頁（同一組）：從同一頁接連點出來的新分頁依序排在它右邊，跟 Chrome 一樣
static OPENED_FROM: Mutex<Option<HashMap<(u64, u64), u64>>> = Mutex::new(None);
// 網頁用 window.open 開的小視窗（例如「用 Google 登入」）的編號
static NEXT_POPUP: AtomicU64 = AtomicU64::new(1);
const POPUP_PREFIX: &str = "popup-";
// 點連結後這麼久內開的新分頁，才照 browser-links.js 記下的點法（背景或前景）開；再久的是網頁自己呼叫 window.open
const LINK_INTENT_FRESH_MS: u64 = 1000;
const LINK_INTENT_TIMEOUT: Duration = Duration::from_millis(500);
const LINKS_SCRIPT: &str = include_str!("browser-links.js");

/// 要開的新分頁：opener 是同一組裡點出它的分頁；is_background＝在背景開（不換目前分頁，也不換使用者的畫面）
struct NewTab {
    id: u64,
    url: Option<tauri::Url>,
    opener: Option<u64>,
    is_background: bool,
}

/// 新分頁插在哪（純計算）：有 opener 就排在 opener 右邊、跳過緊接在後面也是它點出來的分頁；沒有就排最後
fn insert_index(order: &[u64], opener: Option<u64>, siblings: &[u64]) -> usize {
    let Some(position) = opener.and_then(|opener| order.iter().position(|&tab| tab == opener)) else {
        return order.len();
    };
    position + 1 + order[position + 1..].iter().take_while(|tab| siblings.contains(tab)).count()
}

/// 同一組裡由 opener 點出來的分頁
fn opened_by(id: u64, opener: u64) -> Vec<u64> {
    OPENED_FROM
        .lock()
        .ok()
        .and_then(|all| Some(all.as_ref()?.iter().filter(|((group, _), from)| *group == id && **from == opener).map(|((_, tab), _)| *tab).collect()))
        .unwrap_or_default()
}

/// 網頁要開新視窗：指定了大小或位置的（window.open 的小視窗）開成獨立小視窗，保留跟原頁的聯繫（登入流程要靠它）；
/// 其他（target=_blank、Ctrl／中鍵點）在同一組開新分頁，背景或前景依 browser-links.js 記下的點法
fn on_page_new_window(app: &AppHandle, (id, opener): (u64, u64), url: tauri::Url, features: tauri::webview::NewWindowFeatures) -> tauri::webview::NewWindowResponse<Wry> {
    if !matches!(url.scheme(), "http" | "https") {
        return tauri::webview::NewWindowResponse::Deny;
    }
    if features.size().is_some() || features.position().is_some() {
        return match open_popup(app, &url, features) {
            Ok(window) => tauri::webview::NewWindowResponse::Create { window },
            Err(error) => {
                eprintln!("[browser] 開不了小視窗：{error}");
                tauri::webview::NewWindowResponse::Deny
            }
        };
    }
    // 讀點法要等網頁回覆，不能卡住主執行緒
    let app = app.clone();
    std::thread::spawn(move || {
        let is_background = app.get_webview(&label_of(id, opener)).is_some_and(|webview| is_background_click(&webview));
        if let Err(error) = create_tab_with(&app, NewTab { id, url: Some(url), opener: Some(opener), is_background }) {
            eprintln!("[browser] 開不了新分頁：{error}");
        }
    });
    tauri::webview::NewWindowResponse::Deny
}

/// 剛才是不是用 Ctrl／中鍵點連結（要在背景開）；讀了就清掉，網頁沒回應就當前景
fn is_background_click(webview: &Webview<Wry>) -> bool {
    let body = format!(
        "const intent = window.__paLinkIntent; window.__paLinkIntent = null;          return Boolean(intent && Date.now() - intent.at < {LINK_INTENT_FRESH_MS} && intent.isBackground);"
    );
    run_in(webview, &body, LINK_INTENT_TIMEOUT).is_ok_and(|value| value == "true")
}

/// window.open 的小視窗：獨立視窗、跟原頁同一個 WebView2 環境（Create 規定的），不能呼叫小程式的指令（label 不在任何 capability 裡）
fn open_popup(app: &AppHandle, url: &tauri::Url, features: tauri::webview::NewWindowFeatures) -> Result<tauri::WebviewWindow<Wry>, String> {
    let label = format!("{POPUP_PREFIX}{}", NEXT_POPUP.fetch_add(1, Ordering::SeqCst));
    // 網址由 WebView2 自己載入（Create 的做法），這裡先給空白頁
    let builder = tauri::WebviewWindowBuilder::new(app, label, WebviewUrl::External("about:blank".parse().map_err(|e| format!("{e}"))?))
        .window_features(features)
        .title(url.as_str())
        .on_document_title_changed(|window, title| {
            let _ = window.set_title(&title);
        })
        .on_download(crate::downloads::handle)
        .on_navigation(is_web_navigation);
    #[cfg(windows)]
    let builder = match crate::dev_cdp::browser_args() {
        Some(args) => builder.additional_browser_args(&args),
        None => builder,
    };
    let window = builder.build().map_err(|e| e.to_string())?;
    #[cfg(not(target_os = "macos"))]
    let _ = window.remove_menu();
    #[cfg(windows)]
    close_with_page(&window);
    Ok(window)
}

/// 網頁自己 window.close()（登入完常這樣）：WebView2 只關掉網頁，外框視窗要我們關
#[cfg(windows)]
pub(crate) fn close_with_page(window: &tauri::WebviewWindow<Wry>) {
    use webview2_com::WindowCloseRequestedEventHandler;
    let frame = window.clone();
    let _ = window.with_webview(move |platform| {
        let frame = frame.clone();
        let handler = WindowCloseRequestedEventHandler::create(Box::new(move |_, _| {
            // 在事件裡直接關會重入 WebView2：換條執行緒
            let frame = frame.clone();
            std::thread::spawn(move || {
                let _ = frame.close();
            });
            Ok(())
        }));
        let mut token = 0i64;
        let _ = unsafe { platform.controller().CoreWebView2().and_then(|core| core.add_WindowCloseRequested(&handler, &mut token)) };
    });
}

fn create_tab(app: &AppHandle, id: u64, url: Option<tauri::Url>) -> Result<u64, String> {
    create_tab_with(app, NewTab { id, url, opener: None, is_background: false })
}

fn create_tab_with(app: &AppHandle, NewTab { id, url, opener, is_background }: NewTab) -> Result<u64, String> {
    let open_count = with_tabs(|tabs| tabs.get(&id).map_or(0, |entry| entry.order.len())).unwrap_or(0);
    if open_count >= MAX_TABS_PER_GROUP {
        return Err(format!("這組瀏覽器已經開了 {MAX_TABS_PER_GROUP} 個分頁，先關掉幾個"));
    }
    let window = host_window(app)?;
    let tab = NEXT_TAB.fetch_add(1, Ordering::SeqCst);
    let url = match url {
        Some(url) => url,
        None => HOME_URL.parse().map_err(|e| format!("{e}"))?,
    };
    let for_new_window = app.clone();
    let builder = WebviewBuilder::new(label_of(id, tab), WebviewUrl::External(url))
        .on_download(crate::downloads::handle)
        .on_page_load(|webview, payload| {
            if payload.event() == PageLoadEvent::Finished {
                on_page_load(&webview);
            }
        })
        .on_document_title_changed(move |webview, title| {
            if let Some((id, tab)) = parse_label(webview.label()) {
                if let Ok(url) = webview.url() {
                    crate::browser_history::note_title(url.as_str(), &title);
                }
                set_title(id, tab, title);
                notify_tabs(webview.app_handle(), id);
            }
        })
        // 網頁裡的導覽也只能去 http(s) 等網頁（見 is_web_navigation）：網頁不能把自己的分頁導到 file: 之類的本機位置
        .on_navigation(is_web_navigation)
        // 網頁要求開新視窗（target=_blank、window.open）：改成在這個瀏覽器多開一個分頁；只開 http(s)，
        // 由小程式開新分頁算「瀏覽器自己的導覽」，會繞過網頁原本不能開 file: 的限制
        .on_new_window(move |url, features| on_page_new_window(&for_new_window, (id, tab), url, features))
        // Ctrl／中鍵點連結的處理（見 browser-links.js）
        .initialization_script(LINKS_SCRIPT);
    #[cfg(windows)]
    let builder = match crate::dev_cdp::browser_args() {
        Some(args) => builder.additional_browser_args(&args),
        None => builder,
    };
    let webview = window
        .add_child(builder, LogicalPosition::new(0.0, 0.0), LogicalSize::new(BACKGROUND_WIDTH, BACKGROUND_HEIGHT))
        .map_err(|e| format!("開瀏覽器失敗：{e}"))?;
    // 先藏著，等頁面（browser.js）在看這個角色時才放到終端機位置
    webview.hide().map_err(|e| e.to_string())?;
    #[cfg(windows)]
    enable_autofill(&webview);
    crate::browser_devtools::attach(&webview);
    crate::recording::listen_hotkey(&webview);
    let siblings = opener.map(|opener| opened_by(id, opener)).unwrap_or_default();
    with_tabs(|tabs| {
        let entry = tabs.entry(id).or_insert_with(|| Tabs { order: Vec::new(), active: tab });
        let index = insert_index(&entry.order, opener, &siblings);
        entry.order.insert(index, tab);
        if !is_background {
            entry.active = tab;
        }
    });
    if let (Some(opener), Ok(mut all)) = (opener, OPENED_FROM.lock()) {
        all.get_or_insert_with(HashMap::new).insert((id, tab), opener);
    }
    // 使用者正在看點出它的那一頁：畫面跟著切到新分頁（Claude 在背景點出來的不打斷使用者）
    if !is_background && opener.is_some_and(|opener| shown_tab() == Some((id, opener))) {
        if let Ok(mut current) = SHOWN.lock() {
            *current = Some((id, tab));
        }
    }
    notify_tabs(app, id);
    Ok(tab)
}

/// 像 Chrome 一樣記住密碼、自動填表單（WebView2 預設關閉）。cookie 本來就存在小程式資料夾，登入狀態會保留
#[cfg(windows)]
fn enable_autofill(webview: &Webview<Wry>) {
    use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings4;
    use windows_core::Interface;

    let result = webview.with_webview(|platform| unsafe {
        let Ok(core) = platform.controller().CoreWebView2() else {
            return;
        };
        let Ok(settings) = core.Settings() else {
            return;
        };
        let Ok(settings) = settings.cast::<ICoreWebView2Settings4>() else {
            return;
        };
        let _ = settings.SetIsPasswordAutosaveEnabled(true);
        let _ = settings.SetIsGeneralAutofillEnabled(true);
    });
    if let Err(e) = result {
        eprintln!("[browser] 開啟記住密碼失敗：{e}");
    }
}

/// 使用者在瀏覽器網頁裡框選／點元素的小腳本（browser-pick.js）；點了工具列的按鈕才注入
const PICK_SCRIPT: &str = include_str!("browser-pick.js");
// 找中心點元素很快；網頁卡住時不要讓附件一直等
const DESCRIBE_TIMEOUT: Duration = Duration::from_secs(5);
/// 網頁回報的選取資料上限（只有座標與文字，不含圖片）；外部網站也呼叫得到，超過就丟掉
const MAX_SELECTION_BYTES: usize = 64 * 1024;

/// 工具列「✂ 框選」「▢ 元素」：在目前這個瀏覽器的網頁裡開始（或 off 結束）選取
#[tauri::command]
pub async fn browser_pick(app: AppHandle, id: u64, mode: String) -> Result<(), String> {
    if !matches!(mode.as_str(), "region" | "off") {
        return Err(format!("不認得的選取方式：{mode}"));
    }
    let webview = browser(&app, id)?;
    // 記下（或取消）這次選取的分頁：browser_selection 只收它送來的
    if let Ok(mut picking) = PICKING.lock() {
        let picking = picking.get_or_insert_with(HashMap::new);
        if mode == "off" {
            picking.remove(&id);
        } else {
            picking.insert(id, webview.label().to_string());
        }
    }
    let script = format!("{PICK_SCRIPT}
window.__paPick.start({id}, {});", json!(mode));
    webview.eval(script).map_err(|e| e.to_string())
}

/// 截圖標註完成後：範圍中心點底下是哪個元素（fx、fy 是在畫面上的比例 0～1），連同網址與標題回傳 JSON。
/// 網頁回的內容只會放進「待送出」的選取裡，使用者按送出才會給 Claude
#[tauri::command]
pub async fn browser_describe_point(app: AppHandle, id: u64, fx: f64, fy: f64) -> Result<String, String> {
    if !(0.0..=1.0).contains(&fx) || !(0.0..=1.0).contains(&fy) {
        return Err("位置要在畫面內".to_string());
    }
    let webview = active_webview(&app, id).ok_or("找不到這個瀏覽器")?;
    let body = format!("{PICK_SCRIPT}
return window.__paPick.describeAt({fx}, {fy});");
    tauri::async_runtime::spawn_blocking(move || run_in(&webview, &body, DESCRIBE_TIMEOUT)).await.map_err(|e| e.to_string())?
}

/// 網頁裡選完了：把資料交給主畫面（browser-select.js）。這個指令外部網站也呼叫得到，
/// 所以只收「這個瀏覽器正在選取、注入選取腳本的那個分頁」送來的一次結果（見 PICKING），
/// 只轉交一段不太大的文字，主畫面收到後只會放進「待送出」的清單，使用者看過、按送出才會送給 Claude
#[tauri::command]
pub fn browser_selection(app: AppHandle, webview: Webview<Wry>, id: u64, payload: String) {
    if payload.len() > MAX_SELECTION_BYTES {
        return;
    }
    let is_expected = PICKING
        .lock()
        .is_ok_and(|mut picking| take_pick(picking.get_or_insert_with(HashMap::new), PickClaim { id, caller: webview.label() }));
    if !is_expected {
        return;
    }
    // 交給瀏覽器視窗最下面的對話列（收起來的話先展開）；選取只能從瀏覽器視窗開始，視窗關掉了就不收
    let Some(chat) = pop_chat(&app).filter(|_| is_browser_shown()) else { return };
    set_chat_open(&app, true);
    let _ = chat.set_focus();
    let _ = chat.eval(format!("window.__paPopReceive?.({})", json!(payload)));
    eval_pop_bars(&app, "window.__paPopModeReset?.()");
}

/// 這個瀏覽器目前畫面的 PNG；框選的範圍由主畫面自己裁
#[tauri::command]
pub async fn browser_capture(app: AppHandle, id: u64) -> Result<tauri::ipc::Response, String> {
    let webview = active_webview(&app, id).ok_or("找不到這個瀏覽器")?;
    capture_png(&webview).map(tauri::ipc::Response::new)
}

/// 框選用：截這個瀏覽器的畫面並只裁出選到的那一塊（x、y、width、height 是網頁座標，viewport_width 用來換算成截圖的像素），回 PNG
#[tauri::command]
pub async fn browser_capture_region(app: AppHandle, id: u64, x: f64, y: f64, width: f64, height: f64, viewport_width: f64) -> Result<tauri::ipc::Response, String> {
    let webview = active_webview(&app, id).ok_or("找不到這個瀏覽器")?;
    let png = capture_png(&webview)?;
    crop_png(&png, CropArea { x, y, width, height }, viewport_width).map(tauri::ipc::Response::new)
}

/// 要裁的範圍（網頁座標）
struct CropArea {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

/// 把整張截圖裁成選到的那一塊。截圖的像素 = 網頁座標 × (截圖寬 ÷ 網頁寬)；範圍超出就夾在圖片內，至少留 1 像素
fn crop_png(png: &[u8], area: CropArea, viewport_width: f64) -> Result<Vec<u8>, String> {
    let image = image::load_from_memory_with_format(png, image::ImageFormat::Png).map_err(|e| format!("截圖解不開：{e}"))?;
    let (full_width, full_height) = (image.width(), image.height());
    let scale = if viewport_width > 0.0 { f64::from(full_width) / viewport_width } else { 1.0 };
    let pixel = |value: f64, limit: u32| ((value * scale).round().max(0.0) as u32).min(limit);
    let left = pixel(area.x, full_width.saturating_sub(1));
    let top = pixel(area.y, full_height.saturating_sub(1));
    let crop_width = pixel(area.width, full_width - left).max(1);
    let crop_height = pixel(area.height, full_height - top).max(1);
    let cropped = image.crop_imm(left, top, crop_width, crop_height);
    let mut out = Vec::new();
    cropped.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).map_err(|e| format!("裁好的圖存不了：{e}"))?;
    Ok(out)
}

/// WebView2 的 CapturePreview：畫進記憶體串流再讀出 PNG bytes。完成通知在主執行緒回呼，這裡在別的執行緒等
#[cfg(windows)]
fn capture_png(webview: &Webview<Wry>) -> Result<Vec<u8>, String> {
    use webview2_com::{
        CapturePreviewCompletedHandler,
        Microsoft::Web::WebView2::Win32::COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG,
    };
    use windows::Win32::{
        Foundation::HGLOBAL,
        System::Com::{StructuredStorage::CreateStreamOnHGlobal, IStream, STATFLAG_NONAME, STATSTG, STREAM_SEEK_SET},
    };

    fn read_all(stream: &IStream) -> Result<Vec<u8>, String> {
        unsafe {
            let mut stat = STATSTG::default();
            stream.Stat(&mut stat, STATFLAG_NONAME).map_err(|e| e.to_string())?;
            stream.Seek(0, STREAM_SEEK_SET, None).map_err(|e| e.to_string())?;
            let mut bytes = vec![0u8; stat.cbSize as usize];
            let mut read = 0u32;
            stream
                .Read(bytes.as_mut_ptr().cast(), bytes.len() as u32, Some(&mut read))
                .ok()
                .map_err(|e| e.to_string())?;
            bytes.truncate(read as usize);
            Ok(bytes)
        }
    }

    let (sender, receiver) = mpsc::channel::<Result<Vec<u8>, String>>();
    let failure = sender.clone();
    webview
        .with_webview(move |platform| unsafe {
            let started = (|| -> Result<(), String> {
                let core = platform.controller().CoreWebView2().map_err(|e| e.to_string())?;
                let stream = CreateStreamOnHGlobal(HGLOBAL::default(), true).map_err(|e| e.to_string())?;
                let reader = stream.clone();
                let done = sender.clone();
                let handler = CapturePreviewCompletedHandler::create(Box::new(move |result| {
                    let outcome = result.map_err(|e| e.to_string()).and_then(|()| read_all(&reader));
                    let _ = done.send(outcome);
                    Ok(())
                }));
                core.CapturePreview(COREWEBVIEW2_CAPTURE_PREVIEW_IMAGE_FORMAT_PNG, &stream, &handler)
                    .map_err(|e| e.to_string())
            })();
            if let Err(e) = started {
                let _ = sender.send(Err(e));
            }
        })
        .map_err(|e| e.to_string())?;
    drop(failure);
    receiver.recv_timeout(Duration::from_secs(10)).map_err(|_| "截圖逾時".to_string())?
}

// 整頁截圖：最高截到這個高度（網頁座標），超過的部分不截，免得無限捲動的頁面產生巨大圖片
const FULL_PAGE_MAX_HEIGHT: f64 = 16_000.0;
const PAGE_SIZE_BODY: &str = "const d = document.documentElement; return { width: d.clientWidth, height: Math.max(d.scrollHeight, document.body?.scrollHeight ?? 0) };";

/// 整頁截圖：用 DevTools 的 Page.captureScreenshot（captureBeyondViewport），回 PNG bytes
#[cfg(windows)]
fn capture_full_page_png(webview: &Webview<Wry>, width: f64, height: f64) -> Result<Vec<u8>, String> {
    use base64::Engine;
    use webview2_com::CallDevToolsProtocolMethodCompletedHandler;

    let params = json!({ "format": "png", "captureBeyondViewport": true, "clip": { "x": 0, "y": 0, "width": width, "height": height, "scale": 1 } }).to_string();
    let (sender, receiver) = mpsc::channel::<Result<Vec<u8>, String>>();
    webview
        .with_webview(move |platform| unsafe {
            let started = (|| -> Result<(), String> {
                let core = platform.controller().CoreWebView2().map_err(|e| e.to_string())?;
                let done = sender.clone();
                let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |result, json| {
                    let outcome = result
                        .map_err(|e| e.to_string())
                        .and_then(|()| serde_json::from_str::<Value>(&json).map_err(|e| e.to_string()))
                        .and_then(|value| value["data"].as_str().map(str::to_string).ok_or_else(|| "整頁截圖沒有回傳圖片".to_string()))
                        .and_then(|data| base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| e.to_string()));
                    let _ = done.send(outcome);
                    Ok(())
                }));
                core.CallDevToolsProtocolMethod(&windows_core::HSTRING::from("Page.captureScreenshot"), &windows_core::HSTRING::from(params), &handler)
                    .map_err(|e| e.to_string())
            })();
            if let Err(e) = started {
                let _ = sender.send(Err(e));
            }
        })
        .map_err(|e| e.to_string())?;
    receiver.recv_timeout(Duration::from_secs(20)).map_err(|_| "整頁截圖逾時".to_string())?
}

/// macOS：WKWebView 的 takeSnapshot（mac_snapshot.rs）
#[cfg(target_os = "macos")]
fn capture_png(webview: &Webview<Wry>) -> Result<Vec<u8>, String> {
    let (sender, receiver) = mpsc::channel::<Result<Vec<u8>, String>>();
    webview
        .with_webview(move |platform| {
            let done = move |outcome| {
                let _ = sender.send(outcome);
            };
            // SAFETY：with_webview 的回呼在主執行緒，inner 是這個還活著的 WKWebView
            unsafe { crate::mac_snapshot::take(platform.inner(), done) };
        })
        .map_err(|e| e.to_string())?;
    receiver.recv_timeout(Duration::from_secs(10)).map_err(|_| "截圖逾時".to_string())?
}

#[cfg(not(any(windows, target_os = "macos")))]
fn capture_png(_webview: &Webview<Wry>) -> Result<Vec<u8>, String> {
    Err("這個平台還不支援瀏覽器截圖".to_string())
}

/// 整頁截圖的一段：`top` 是這段在頁面上的位置（網頁座標）
#[cfg(any(target_os = "macos", test))]
struct PagePiece {
    top: f64,
    png: Vec<u8>,
}

/// 整頁的大小與一次看得到多高（網頁座標）；寬度不含捲軸
#[cfg(any(target_os = "macos", test))]
struct PageSize {
    width: f64,
    height: f64,
    view: f64,
}

/// 把一段一段的截圖接成整頁（純計算）。每段先縮成網頁座標的大小（Retina 截到的是兩倍，整頁會大到幾百 MB）；
/// 比例用高度算：截圖含捲軸、頁面寬度不含，用寬度算每段都會矮一點、接縫露空。
/// 最後一段會跟前一段重疊，照位置蓋上去就對
#[cfg(any(target_os = "macos", test))]
fn stitch_page(pieces: &[PagePiece], size: PageSize) -> Result<Vec<u8>, String> {
    let pixels = |value: f64| value.round().max(1.0) as u32;
    let (width, height, view) = (pixels(size.width), pixels(size.height), pixels(size.view));
    let mut page = image::RgbaImage::new(width, height);
    for PagePiece { top, png } in pieces {
        let piece = image::load_from_memory_with_format(png, image::ImageFormat::Png).map_err(|e| format!("截圖解不開：{e}"))?;
        let piece_width = pixels(f64::from(piece.width()) * size.view / f64::from(piece.height().max(1)));
        let piece = image::imageops::resize(&piece.to_rgba8(), piece_width, view, image::imageops::FilterType::Triangle);
        image::imageops::replace(&mut page, &piece, 0, top.round() as i64);
    }
    let mut out = Vec::new();
    page.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).map_err(|e| format!("整頁截圖存不了：{e}"))?;
    Ok(out)
}

/// 整頁截圖：WKWebView 只截得到看得見的範圍，所以一段一段捲、截完接起來，再捲回原本的位置
#[cfg(target_os = "macos")]
fn capture_full_page_png(webview: &Webview<Wry>, width: f64, height: f64) -> Result<Vec<u8>, String> {
    const SCROLL_TIMEOUT: Duration = Duration::from_secs(5);
    // 回傳實際捲到的位置：到底了會比要求的少
    let scroll_to = |top: f64| -> Result<Value, String> {
        let body = format!(
            "const before = window.scrollY; window.scrollTo({{ top: {top}, behavior: 'instant' }}); \
             await new Promise((resolve) => setTimeout(resolve, 150)); return {{ before, top: window.scrollY, view: window.innerHeight }};"
        );
        serde_json::from_str(&run_in(webview, &body, SCROLL_TIMEOUT)?).map_err(|e| e.to_string())
    };
    let first = scroll_to(0.0)?;
    let view = first["view"].as_f64().unwrap_or(0.0);
    if view < 1.0 {
        return Err("網頁現在沒有可視範圍，截不到整頁".to_string());
    }
    let capture_from = |offset: f64| -> Result<PagePiece, String> {
        let top = scroll_to(offset)?["top"].as_f64().unwrap_or(offset);
        Ok(PagePiece { top, png: capture_png(webview)? })
    };
    let count = (height / view).ceil().max(1.0) as u32;
    let pieces: Result<Vec<PagePiece>, String> = (0..count).map(|index| capture_from(f64::from(index) * view)).collect();
    // 截失敗也要捲回去
    let restored = scroll_to(first["before"].as_f64().unwrap_or(0.0));
    let page = stitch_page(&pieces?, PageSize { width, height, view })?;
    restored?;
    Ok(page)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn capture_full_page_png(_webview: &Webview<Wry>, _width: f64, _height: f64) -> Result<Vec<u8>, String> {
    Err("這個平台還不支援瀏覽器截圖".to_string())
}

/// 網址列打的字：像網址就開，不像就拿去搜尋
pub fn to_url(input: &str) -> String {
    let text = input.trim();
    let has_scheme = text.starts_with("http://") || text.starts_with("https://");
    let looks_like_host =
        !text.contains(' ') && (text.contains('.') || text.starts_with("localhost"));
    match (has_scheme, looks_like_host) {
        (true, _) => text.to_string(),
        (false, true) if text.starts_with("localhost") || text.starts_with("127.") => {
            format!("http://{text}")
        }
        (false, true) => format!("https://{text}"),
        (false, false) => format!("{SEARCH_URL}{}", encode_query(text)),
    }
}

fn encode_query(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            b' ' => "+".to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn navigate(app: &AppHandle, id: u64, input: &str) -> Result<String, String> {
    navigate_tab(app, id, None, input)
}

fn navigate_tab(app: &AppHandle, id: u64, tab: Option<u64>, input: &str) -> Result<String, String> {
    let url = to_url(input);
    let parsed = url.parse().map_err(|e| format!("網址不正確：{e}"))?;
    tab_webview(app, id, tab)?.navigate(parsed).map_err(|e| e.to_string())?;
    Ok(url)
}

/// 指定的分頁（還在的話），不然是這一組的目前分頁（還沒有就建第一個）
fn tab_webview(app: &AppHandle, id: u64, tab: Option<u64>) -> Result<Webview<Wry>, String> {
    let wanted = tab.filter(|tab| tab_order(id).contains(tab)).and_then(|tab| app.get_webview(&label_of(id, tab)));
    match wanted {
        Some(webview) => Ok(webview),
        None => browser(app, id),
    }
}

#[tauri::command]
pub async fn browser_navigate(app: AppHandle, id: u64, tab: Option<u64>, url: String) -> Result<String, String> {
    navigate_tab(&app, id, tab, &url)
}

/// 上一頁／下一頁／重新整理
#[tauri::command]
pub async fn browser_history(app: AppHandle, id: u64, tab: Option<u64>, action: String) -> Result<(), String> {
    let script = match action.as_str() {
        "back" => "history.back()",
        "forward" => "history.forward()",
        "reload" => "location.reload()",
        _ => return Err(format!("不認得的動作：{action}")),
    };
    tab_webview(&app, id, tab)?.eval(script).map_err(|e| e.to_string())
}

/// 關掉整組分頁（彈出的視窗、錄影一起收掉）
#[tauri::command]
pub async fn browser_close(app: AppHandle, id: u64) -> Result<(), String> {
    close_group(&app, id)
}

fn close_group(app: &AppHandle, id: u64) -> Result<(), String> {
    let app = app.clone();
    if let Ok(mut last) = LAST_USED.lock() {
        if *last == Some(id) {
            *last = None;
        }
    }
    crate::recording::stop_in_background(&app, id);
    if let Ok(mut owners) = OWNERS.lock() {
        owners.get_or_insert_with(HashMap::new).remove(&id);
    }
    // 這一組的所有分頁一起收掉
    let tabs = with_tabs(|tabs| tabs.remove(&id).map(|t| t.order)).flatten().unwrap_or_default();
    crate::browser_history::note_closed(&tabs.iter().filter_map(|&tab| closed_visit(&app, id, tab)).collect::<Vec<_>>());
    // 一個關不掉不能讓後面的變孤兒：全部都試過，回報第一個錯誤（不能用 try_fold：會停在第一個失敗）
    #[allow(clippy::manual_try_fold)]
    let closed = tabs
        .into_iter()
        .map(|tab| {
            crate::browser_devtools::forget(&label_of(id, tab));
            match app.get_webview(&label_of(id, tab)) {
                Some(webview) => webview.close().map_err(|e| e.to_string()),
                None => Ok(()),
            }
        })
        .fold(Ok(()), |first, result| first.and(result));
    // 這一組留在各個表裡的資料（彈出視窗的擁有者、頭像、標題）也一起忘掉
    if let Ok(mut owners) = POP_OWNERS.lock() {
        owners.as_mut().map(|all| all.remove(&id));
    }
    if let Ok(mut avatars) = POP_AVATARS.lock() {
        avatars.as_mut().map(|all| all.remove(&id));
    }
    if let Ok(mut targets) = POP_TARGETS.lock() {
        targets.as_mut().map(|all| all.remove(&id));
    }
    if let Ok(mut titles) = TITLES.lock() {
        if let Some(all) = titles.as_mut() { all.retain(|(group, _), _| *group != id) }
    }
    if let Ok(mut opened) = OPENED_FROM.lock() {
        if let Some(all) = opened.as_mut() { all.retain(|(group, _), _| *group != id) }
    }
    // 畫面上的分頁清單要拿掉這一組；瀏覽器視窗改看別的分頁
    notify_tabs(&app, id);
    closed
}

/// 主畫面要看某一組的目前分頁（🌐 的「還沒看」、看某個 session 的瀏覽器）：dock 是 true 就擺在右欄，不然開獨立視窗
#[tauri::command]
pub async fn browser_popout(app: AppHandle, id: u64, dock: Option<bool>) -> Result<(), String> {
    let shown = active_tab(id).map(|tab| (id, tab));
    show_browser(&app, shown, dock.unwrap_or(false))
}

/// 擺出瀏覽器看某一頁：右欄或獨立視窗（已經擺在別的地方就先收掉那邊）
fn show_browser(app: &AppHandle, show: Option<(u64, u64)>, dock: bool) -> Result<(), String> {
    if dock {
        open_dock(app, show)
    } else {
        open_window(app, show, None)
    }
}

/// 工具列建在 window 的 (x, y)，寬 width；對話列先放在下面，排版時再對齊
fn build_bars(window: &Window<Wry>, (x, y, width, height): (f64, f64, f64, f64)) -> Result<(), String> {
    // 工具列載入完才收得到對話列開關：載入完補送一次
    let bar_of = |label: &str, part: &str| {
        let builder = WebviewBuilder::new(label, WebviewUrl::App(format!("browser-window.html?part={part}").into())).on_page_load(|webview, payload| {
            if payload.event() == PageLoadEvent::Finished {
                let _ = webview.eval(format!("window.__paPopChatOpen?.({})", is_chat_open()));
            }
        });
        #[cfg(windows)]
        let builder = match crate::dev_cdp::browser_args() {
            Some(args) => builder.additional_browser_args(&args),
            None => builder,
        };
        builder
    };
    window
        .add_child(bar_of(POP_BAR, "top"), LogicalPosition::new(x, y), LogicalSize::new(width, POP_BAR_HEIGHT))
        .map_err(|e| format!("開瀏覽器失敗：{e}"))?;
    window
        .add_child(bar_of(POP_CHAT, "chat"), LogicalPosition::new(x, y + (height - POP_CHAT_HEIGHT).max(0.0)), LogicalSize::new(width, POP_CHAT_HEIGHT))
        .map_err(|e| format!("開瀏覽器失敗：{e}"))?;
    Ok(())
}

/// 工具列放到 window：已經有（換擺法、或上次收起時還沒關完）就搬過去，不用重新載入；沒有才建。
/// 不能直接重建：舊的關掉是非同步的，同名的 webview 還在時建新的會失敗
fn ensure_bars(app: &AppHandle, window: &Window<Wry>, rect: (f64, f64, f64, f64)) -> Result<(), String> {
    let existing: Vec<Webview<Wry>> = pop_bar(app).into_iter().chain(pop_chat(app)).collect();
    if existing.is_empty() {
        return build_bars(window, rect);
    }
    existing.iter().try_for_each(|webview| webview.reparent(window).map_err(|e| e.to_string()))
}

/// 收掉工具列（收起瀏覽器時）
fn close_bars(app: &AppHandle) {
    pop_bar(app).into_iter().chain(pop_chat(app)).for_each(|webview| {
        let _ = webview.close();
    });
}

/// 所有分頁搬到 window（換擺法時）；hide 為 true 就順便藏起來
fn move_tabs(app: &AppHandle, window: &Window<Wry>, hide: bool) -> Result<(), String> {
    group_ids()
        .into_iter()
        .flat_map(|id| tab_order(id).into_iter().map(move |tab| label_of(id, tab)))
        .filter_map(|label| app.get_webview(&label))
        .try_for_each(|webview| {
            webview.reparent(window).map_err(|e| e.to_string())?;
            if hide {
                let _ = webview.hide();
            }
            Ok(())
        })
}

/// 告訴主畫面瀏覽器現在擺在哪（browser.js 依它騰出右欄、記住使用者上次選的擺法）
fn announce_placement(app: &AppHandle) {
    let name = match host_placement() {
        HostPlacement::Hidden => "hidden",
        HostPlacement::Window => "window",
        HostPlacement::Dock => "dock",
    };
    eval_main(app, format!("window.__paBrowserPlacement?.({})", json!(name)));
    group_ids().into_iter().for_each(|id| eval_main(app, format!("window.__paBrowserPopped?.({id}, {})", name != "hidden")));
}

/// 擺到主視窗最右邊一欄（已經在右欄就只換要看的那一頁）
fn open_dock(app: &AppHandle, show: Option<(u64, u64)>) -> Result<(), String> {
    if show.is_some() {
        if let Ok(mut current) = SHOWN.lock() {
            *current = show;
        }
    }
    if host_placement() == HostPlacement::Dock {
        layout_window(app);
        refresh_pop_bars(app);
        return Ok(());
    }
    if host_placement() == HostPlacement::Window {
        close_window_only(app, true)?;
    }
    let main = app.get_window(MAIN_WINDOW).ok_or("找不到主視窗")?;
    // 位置還不知道（主畫面收到通知才騰出右欄、量好告訴我們）：先建在角落，量好再排
    let rect = DOCK_RECT.lock().ok().and_then(|rect| *rect).unwrap_or((0.0, 0.0, HIDDEN_SIZE, HIDDEN_SIZE));
    ensure_bars(app, &main, rect)?;
    set_host(HostPlacement::Dock);
    layout_window(app);
    announce_placement(app);
    Ok(())
}

/// 獨立視窗關掉、分頁搬回主視窗藏著，但不通知主畫面（換到右欄時用；收起來用 close_window）。
/// keep_bars：換擺法時工具列先搬到主視窗留著，等一下再搬到右欄；收起來就關掉
fn close_window_only(app: &AppHandle, keep_bars: bool) -> Result<(), String> {
    set_host(HostPlacement::Hidden);
    ANNOTATING.store(false, Ordering::SeqCst);
    // 主視窗已經關了：分頁沒地方搬，直接把瀏覽器視窗關掉（不然 ✕ 按了沒反應，程式也結束不了）
    let Some(main) = app.get_window(MAIN_WINDOW) else {
        close_with_main(app);
        return Ok(());
    };
    if keep_bars {
        pop_bar(app).into_iter().chain(pop_chat(app)).for_each(|webview| {
            let _ = webview.reparent(&main);
        });
    } else {
        close_bars(app);
    }
    move_tabs(app, &main, true)?;
    if let Some(window) = browser_window(app) {
        let _ = window.destroy();
    }
    Ok(())
}

/// 主視窗關掉時一起關瀏覽器視窗：主視窗就是程式本體，瀏覽器視窗留著會讓程式一直在背景結束不了。
/// destroy 不會再觸發 CloseRequested，所以不會走回「搬回主視窗」那條路
pub fn close_with_main(app: &AppHandle) {
    set_host(HostPlacement::Hidden);
    if let Some(window) = browser_window(app) {
        let _ = window.destroy();
    }
}

/// 收起右欄：分頁藏著（agent 照樣在背景操作）。keep_bars：換到獨立視窗時工具列留著，等一下搬過去；收起來就關掉
fn close_dock_only(app: &AppHandle, keep_bars: bool) {
    set_host(HostPlacement::Hidden);
    ANNOTATING.store(false, Ordering::SeqCst);
    DOCK_COVERED.store(false, Ordering::SeqCst);
    if !keep_bars {
        close_bars(app);
    }
    group_ids().into_iter().flat_map(|id| tab_order(id).into_iter().map(move |tab| label_of(id, tab))).filter_map(|label| app.get_webview(&label)).for_each(|webview| {
        let _ = webview.hide();
    });
}

/// 收起瀏覽器（不管擺在哪），分頁都留著
fn hide_browser(app: &AppHandle) -> Result<(), String> {
    match host_placement() {
        HostPlacement::Window => close_window(app),
        HostPlacement::Dock => {
            close_dock_only(app, false);
            if let Ok(mut current) = SHOWN.lock() {
                *current = None;
            }
            announce_placement(app);
            group_ids().into_iter().for_each(|id| notify_tabs(app, id));
            Ok(())
        }
        HostPlacement::Hidden => Ok(()),
    }
}

/// 主畫面右上角的 🌐 開關：擺出來著就收起；收著就打開，接著看上次看的那一頁（完全沒有分頁才開一頁首頁）。
/// dock：收著時要擺到右欄（true）還是開獨立視窗
#[tauri::command]
pub async fn browser_toggle(app: AppHandle, dock: Option<bool>) -> Result<(), String> {
    if is_browser_shown() {
        return hide_browser(&app);
    }
    if group_ids().is_empty() {
        return browser_window_new_tab(app, None, dock).await;
    }
    let groups: Vec<(u64, Vec<u64>, u64)> = group_ids().into_iter().filter_map(|id| Some((id, tab_order(id), active_tab(id)?))).collect();
    let last = LAST_SHOWN.lock().ok().and_then(|last| *last);
    show_browser(&app, fallback_shown(last, &groups, shared_group()), dock.unwrap_or(false))
}

/// 瀏覽器工具列的「↗ 開成視窗／↙ 收到右邊」：換擺法，看的那一頁不變
#[tauri::command]
pub async fn browser_switch_placement(app: AppHandle) -> Result<(), String> {
    let shown = shown_tab();
    match host_placement() {
        HostPlacement::Dock => {
            close_dock_only(&app, true);
            open_window(&app, shown, None)
        }
        _ => open_dock(&app, shown),
    }
}

/// 瀏覽器工具列的「⛶」（擺在主視窗裡時才有）：放大／還原。版面是主畫面在排（browser.js 的 __paBrowserFocusToggle），這裡只轉告
#[tauri::command]
pub async fn browser_dock_focus(app: AppHandle) {
    eval_main(&app, "window.__paBrowserFocusToggle?.()".to_string());
}

/// 主畫面量好的右欄位置（邏輯像素）；換了才重排
#[tauri::command]
pub async fn browser_dock_rect(app: AppHandle, x: f64, y: f64, width: f64, height: f64) {
    if let Ok(mut rect) = DOCK_RECT.lock() {
        *rect = Some((x, y, width, height));
    }
    layout_window(&app);
}

/// 主畫面的浮層（設定、確認視窗、選單）蓋到右欄：先藏起來，關掉再放回來
#[tauri::command]
pub async fn browser_dock_cover(app: AppHandle, covered: bool) {
    DOCK_COVERED.store(covered, Ordering::SeqCst);
    layout_window(&app);
}

/// 瀏覽器現在擺在哪（主畫面重新整理後問一次）："hidden"／"window"／"dock"
#[tauri::command]
pub fn browser_placement_state() -> String {
    match host_placement() {
        HostPlacement::Hidden => "hidden",
        HostPlacement::Window => "window",
        HostPlacement::Dock => "dock",
    }
    .to_string()
}

/// 打開瀏覽器視窗（已經開著就叫到前面），show 給了就看那一頁
fn open_window(app: &AppHandle, show: Option<(u64, u64)>, at: Option<(f64, f64)>) -> Result<(), String> {
    if show.is_some() {
        if let Ok(mut current) = SHOWN.lock() {
            *current = show;
        }
    }
    if let Some(window) = browser_window(app).filter(|_| host_placement() == HostPlacement::Window) {
        layout_window(app);
        refresh_pop_bars(app);
        let _ = window.unminimize();
        return window.set_focus().map_err(|e| e.to_string());
    }
    if host_placement() == HostPlacement::Dock {
        close_dock_only(app, true);
    }
    let builder = tauri::window::WindowBuilder::new(app, BROWSER_WINDOW)
        .title("瀏覽器 — 工坊")
        .inner_size(POP_WIDTH, POP_HEIGHT);
    // 拖出來的：視窗左上角放在滑鼠稍微左上一點，看起來像把分頁拎出來（維持一般大小，跟 Chrome 一樣）；其他時候預設佔滿桌面
    let builder = match at {
        Some((x, y)) => builder.position(x - POP_GRAB_OFFSET, y - POP_GRAB_OFFSET),
        None => builder.maximized(true),
    };
    let window = builder.build().map_err(|e| format!("開視窗失敗：{e}"))?;
    // Windows 沒有選單列（跟主視窗一樣拿掉 build_menu 的空選單）
    #[cfg(not(target_os = "macos"))]
    let _ = window.remove_menu();
    ensure_bars(app, &window, (0.0, 0.0, POP_WIDTH, POP_HEIGHT))?;
    set_host(HostPlacement::Window);
    // 全部組的分頁搬進來（之後新開的分頁會直接開在這裡，見 host_window）
    move_tabs(app, &window, false)?;
    layout_window(app);
    let for_events = app.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => layout_window(&for_events),
        // 關掉視窗＝收起瀏覽器，分頁搬回主視窗藏著（在別的執行緒做：搬 webview 要等主執行緒處理）
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            let app = for_events.clone();
            std::thread::spawn(move || {
                let _ = close_window(&app);
            });
        }
        _ => {}
    });
    announce_placement(app);
    Ok(())
}

/// 關掉瀏覽器視窗：分頁搬回主視窗藏著（agent 照樣在背景操作）
fn close_window(app: &AppHandle) -> Result<(), String> {
    if host_placement() != HostPlacement::Window {
        return Ok(());
    }
    close_window_only(app, false)?;
    if let Ok(mut current) = SHOWN.lock() {
        *current = None;
    }
    announce_placement(app);
    group_ids().into_iter().for_each(|id| notify_tabs(app, id));
    Ok(())
}

/// 瀏覽器工具列的 ✕：收起瀏覽器（獨立視窗或右欄都一樣），分頁都留著
#[tauri::command]
pub async fn browser_popin(app: AppHandle, id: u64) -> Result<(), String> {
    let _ = id;
    hide_browser(&app)
}

/// 主畫面的 🌐、瀏覽器工具列的 ＋、用內建瀏覽器開網址：在使用者自己那一組開一個新分頁（url 沒給開首頁）並看它。
/// 瀏覽器已經擺出來就留在原處；還藏著時 dock 是 true 擺到右欄，不然開獨立視窗
#[tauri::command]
pub async fn browser_window_new_tab(app: AppHandle, url: Option<String>, dock: Option<bool>) -> Result<(), String> {
    let shown = match shared_group() {
        Some(id) => (id, new_tab(&app, id, url.as_deref())?),
        None => {
            let id = create_browser(&app, None)?;
            if let Some(url) = url.as_deref() {
                navigate(&app, id, url)?;
            }
            (id, active_tab(id).ok_or("開分頁失敗")?)
        }
    };
    let dock = match host_placement() {
        HostPlacement::Dock => true,
        HostPlacement::Window => false,
        HostPlacement::Hidden => dock.unwrap_or(false),
    };
    show_browser(&app, Some(shown), dock)?;
    // 新分頁是空的（首頁），使用者下一步多半是輸入網址：先讓工具列拿到焦點，再把游標放進網址列
    if url.is_none() {
        if let Some(bar) = pop_bar(&app) {
            let _ = bar.set_focus();
            let _ = bar.eval("window.__paFocusAddress?.()");
        }
    }
    Ok(())
}

/// 瀏覽器視窗的分頁列點了某一頁：看那一頁，它也變成那一組的目前分頁（Claude 之後操作這一頁，跟主畫面點分頁一樣）
#[tauri::command]
pub async fn browser_window_show(app: AppHandle, id: u64, tab: u64) -> Result<(), String> {
    if let Ok(mut current) = SHOWN.lock() {
        *current = Some((id, tab));
    }
    switch_tab(&app, id, tab)
}

/// 瀏覽器視窗工具列要的資料：正在看哪一頁、對話列開著沒、所有組的分頁（屬於誰的名字）、「送給」選單
#[tauri::command]
pub async fn browser_window_state(app: AppHandle) -> Value {
    let shown = shown_tab().filter(|_| is_browser_shown());
    let groups: Vec<Value> = group_ids()
        .into_iter()
        .map(|id| {
            let tabs: Vec<Value> = tab_order(id)
                .into_iter()
                .map(|tab| {
                    let url = app.get_webview(&label_of(id, tab)).and_then(|w| w.url().ok()).map(|u| u.to_string()).unwrap_or_default();
                    json!({ "tab": tab, "url": url, "title": title_of(id, tab) })
                })
                .collect();
            let avatar = POP_AVATARS.lock().ok().and_then(|avatars| avatars.as_ref()?.get(&id).cloned());
            // busy：Claude 最近幾秒在操作這一組（分頁列上它的頭像會閃）
            json!({ "id": id, "agent": owner_of(id), "owner": pop_owner(id), "avatar": avatar, "busy": owner_of(id).is_some() && is_agent_active(id), "active": active_tab(id), "tabs": tabs })
        })
        .collect();
    json!({
        "placement": browser_placement_state(),
        "shown": shown.map(|(id, tab)| json!({ "id": id, "tab": tab })),
        "chatOpen": is_chat_open(),
        "groups": groups,
        "targets": shown.map(|(id, _)| pop_targets(id)).unwrap_or(Value::Null),
    })
}

/// 彈出視窗的對話列按「送出」：選取（截圖已存成檔）與打的字交給主畫面組成訊息、貼給 Claude（browser-select.js 的 deliver）
#[tauri::command]
pub async fn browser_pop_send(app: AppHandle, id: u64, payload: Value) {
    eval_main(&app, format!("window.__paBrowserSelect?.deliver?.({id}, {payload})"));
}

/// 瀏覽器工具列的錄影按鈕：開始
#[tauri::command]
pub async fn browser_record_start(app: AppHandle, id: u64) -> Result<String, String> {
    let webview = browser(&app, id)?;
    crate::recording::start(&app, id, &webview)
}

/// 錄影按鈕的倒數：網頁中央顯示數字，count 0 拿掉
#[tauri::command]
pub async fn browser_countdown(app: AppHandle, id: u64, count: u32) -> Result<(), String> {
    browser(&app, id)?.eval(crate::recording::countdown_script(count)).map_err(|e| e.to_string())
}

/// 瀏覽器工具列的錄影按鈕：停止並存檔，回傳說明（含路徑）
#[tauri::command]
pub async fn browser_record_stop(app: AppHandle, id: u64) -> Result<String, String> {
    crate::recording::stop(&app, id)
}

fn new_tab(app: &AppHandle, id: u64, url: Option<&str>) -> Result<u64, String> {
    // 這個瀏覽器還沒有任何分頁時，先確保有第一個
    let parsed = match url {
        Some(input) => Some(to_url(input).parse().map_err(|e| format!("網址不正確：{e}"))?),
        None => None,
    };
    create_tab(app, id, parsed)
}

fn switch_tab(app: &AppHandle, id: u64, tab: u64) -> Result<(), String> {
    let found = with_tabs(|tabs| match tabs.get_mut(&id) {
        Some(entry) if entry.order.contains(&tab) => {
            entry.active = tab;
            true
        }
        _ => false,
    })
    .unwrap_or(false);
    if !found {
        return Err(format!("瀏覽器 {id} 沒有分頁 {tab}"));
    }
    notify_tabs(app, id);
    Ok(())
}

/// 要關掉的分頁：記進「最近關閉的分頁」用的那一筆（webview 已經不在就 None）
fn closed_visit(app: &AppHandle, id: u64, tab: u64) -> Option<crate::browser_history::Visit> {
    let url = app.get_webview(&label_of(id, tab))?.url().ok()?.to_string();
    Some(crate::browser_history::closed_tab(url, title_of(id, tab), pop_owner(id)))
}

/// 工具列的 🕘（Ctrl+H）：打開／收起瀏覽紀錄面板。面板畫在工具列裡，打開時工具列撐滿瀏覽器、網頁先藏起來（原生網頁永遠蓋在最上面）
#[tauri::command]
pub async fn browser_history_panel(app: AppHandle, open: bool) {
    HISTORY_OPEN.store(open, Ordering::SeqCst);
    layout_window(&app);
    if open {
        if let Some(bar) = pop_bar(&app) {
            let _ = bar.set_focus();
        }
    }
}

/// 重開最近關閉的分頁（index 沒給＝最後關的那個，Ctrl+Shift+T）：開在使用者自己那一組
#[tauri::command]
pub async fn browser_reopen_closed(app: AppHandle, index: Option<usize>) -> Result<(), String> {
    let visit = crate::browser_history::take_closed(index).ok_or("沒有最近關閉的分頁")?;
    browser_window_new_tab(app, Some(visit.url), None).await
}

/// 關掉某個分頁；關掉目前分頁就切到旁邊那個；最後一個分頁關掉時整組收掉
#[tauri::command]
pub async fn browser_tab_close(app: AppHandle, id: u64, tab: u64) -> Result<(), String> {
    let remaining = with_tabs(|tabs| {
        let entry = tabs.get_mut(&id)?;
        let position = entry.order.iter().position(|&other| other == tab)?;
        entry.order.remove(position);
        // 空了就不必挑新的目前分頁（下面整組收掉）
        if entry.active == tab && !entry.order.is_empty() {
            entry.active = entry.order[position.min(entry.order.len() - 1)];
        }
        Some(entry.order.len())
    })
    .flatten();
    // 找不到這個分頁（例如雙擊 ✕、agent 剛關掉）：什麼都不動，不能當成「最後一個分頁」把整組收掉
    let Some(remaining) = remaining else {
        return Ok(());
    };
    crate::browser_history::note_closed(&closed_visit(&app, id, tab).into_iter().collect::<Vec<_>>());
    crate::browser_devtools::forget(&label_of(id, tab));
    if let Ok(mut titles) = TITLES.lock() {
        titles.as_mut().map(|all| all.remove(&(id, tab)));
    }
    if let Ok(mut opened) = OPENED_FROM.lock() {
        opened.as_mut().map(|all| all.remove(&(id, tab)));
    }
    if let Some(webview) = app.get_webview(&label_of(id, tab)) {
        webview.close().map_err(|e| e.to_string())?;
    }
    if remaining == 0 {
        // 最後一個分頁關掉：整組收掉（錄影也一起）
        return close_group(&app, id);
    }
    notify_tabs(&app, id);
    Ok(())
}

/// 關掉一批分頁後的結果：留下的分頁（維持原順序）與新的目前分頁
#[derive(Debug, PartialEq)]
struct ClosePlan {
    remaining: Vec<u64>,
    active: u64,
}

/// 算出關掉 requested 這些分頁後的樣子。有不存在的分頁、或會把最後一個分頁也關掉就回錯誤（不動任何東西）；
/// 目前分頁被關掉時，改成它原本位置之後第一個留下的，沒有就用最後一個留下的
fn plan_close(order: &[u64], active: u64, requested: &[u64]) -> Result<ClosePlan, String> {
    if let Some(missing) = requested.iter().find(|tab| !order.contains(tab)) {
        return Err(format!("沒有分頁 {missing}（用 browser_tabs 看現有的分頁）"));
    }
    let remaining: Vec<u64> = order.iter().copied().filter(|tab| !requested.contains(tab)).collect();
    if remaining.is_empty() {
        return Err("不能關掉最後一個分頁（至少要留一個）".to_string());
    }
    let active_position = order.iter().position(|&tab| tab == active).unwrap_or(0);
    let active = if remaining.contains(&active) {
        active
    } else {
        order.iter().skip(active_position).find(|tab| remaining.contains(tab)).copied().unwrap_or(remaining[remaining.len() - 1])
    };
    Ok(ClosePlan { remaining, active })
}

/// browser_close_tab：一次關掉好幾個分頁，回報關了哪些、留下哪些
fn close_tabs(app: &AppHandle, id: u64, requested: &[u64]) -> Result<String, String> {
    let plan = with_tabs(|tabs| {
        let entry = tabs.get_mut(&id).ok_or_else(|| format!("瀏覽器 {id} 還沒有分頁"))?;
        let plan = plan_close(&entry.order, entry.active, requested)?;
        entry.order = plan.remaining.clone();
        entry.active = plan.active;
        Ok::<_, String>(plan)
    })
    .ok_or("讀不到分頁資料")??;
    requested.iter().filter_map(|&tab| app.get_webview(&label_of(id, tab))).for_each(|webview| {
        crate::browser_devtools::forget(webview.label());
        let _ = webview.close();
    });
    notify_tabs(app, id);
    Ok(format!("瀏覽器 {id} 已關掉分頁 {requested:?}；剩下 {:?}，目前分頁 {}。", plan.remaining, plan.active))
}

/// 網頁裡的腳本回報結果。外部網站也呼叫得到，所以只收「編號對得上、而且是從當初送去的那個 webview 回來」的回覆（見 take_report）
#[tauri::command]
pub fn browser_report(webview: Webview<Wry>, id: u64, ok: bool, value: String) {
    let sender = PENDING
        .lock()
        .ok()
        .and_then(|mut pending| take_report(pending.get_or_insert_with(HashMap::new), ReportClaim { id, caller: webview.label() }));
    if let Some(sender) = sender {
        let _ = sender.send(if ok { Ok(value) } else { Err(value) });
    }
}

/// 在網頁裡執行一段 async 函式本體，等它 return 的值（JSON 字串）
pub(crate) fn run_script(app: &AppHandle, id: u64, body: &str) -> Result<String, String> {
    run_in(&browser(app, id)?, body, SCRIPT_TIMEOUT)
}

/// 在小程式主畫面執行一段 async 函式本體（Claude Desktop 的指揮工具要問主畫面有哪些專案、請使用者確認）
pub fn run_in_main(app: &AppHandle, body: &str, timeout: Duration) -> Result<String, String> {
    run_in(&main_webview(app).ok_or("找不到主畫面")?, body, timeout)
}

/// 送一段腳本到 webview 執行並等它回覆；登記時記下目標 webview 的 label，只收從它回來的回覆
fn run_in(webview: &Webview<Wry>, body: &str, timeout: Duration) -> Result<String, String> {
    let request = NEXT_ID.fetch_add(1, Ordering::SeqCst);
    let (sender, receiver) = mpsc::channel();
    PENDING
        .lock()
        .map_err(|e| e.to_string())?
        .get_or_insert_with(HashMap::new)
        .insert(request, PendingReport { sender, label: webview.label().to_string() });
    let script = format!(
        "(async () => {{ const send = (ok, value) => window.__TAURI_INTERNALS__.invoke('browser_report', {{ id: {request}, ok, value }}); \
         try {{ const v = await (async () => {{ {body} }})(); send(true, JSON.stringify(v ?? null)); }} \
         catch (e) {{ send(false, String(e?.message ?? e)); }} }})();"
    );
    let result = webview
        .eval(script)
        .map_err(|e| e.to_string())
        .and_then(|()| receiver.recv_timeout(timeout).map_err(|_| "網頁沒有回應（可能還在載入），稍等再試".to_string()));
    if let Ok(mut pending) = PENDING.lock() {
        pending.as_mut().map(|p| p.remove(&request));
    }
    result?
}

/// 開一組新的分頁（先有一個首頁分頁），owner 是它屬於的 Claude session（agent 編號）
fn create_browser(app: &AppHandle, owner: Option<u64>) -> Result<u64, String> {
    let id = NEXT_BROWSER.fetch_add(1, Ordering::SeqCst);
    if let Ok(mut owners) = OWNERS.lock() {
        owners.get_or_insert_with(HashMap::new).insert(id, owner);
    }
    browser(app, id)?;
    // 瀏覽器視窗開著時新開的組也在視窗裡：主畫面要知道，才會把「屬於誰」送給視窗的分頁列
    if is_browser_shown() {
        eval_main(app, format!("window.__paBrowserPopped?.({id}, true)"));
    }
    Ok(id)
}

/// 畫面的分頁清單：[{ id, owner, active, popped, tabs: [{ tab, url, title }] }]，依組編號排
#[tauri::command]
pub async fn browser_groups(app: AppHandle) -> Vec<Value> {
    group_ids()
        .into_iter()
        .map(|id| {
            let tabs: Vec<Value> = tab_order(id)
                .into_iter()
                .map(|tab| {
                    let url = app.get_webview(&label_of(id, tab)).and_then(|w| w.url().ok()).map(|u| u.to_string()).unwrap_or_default();
                    json!({ "tab": tab, "url": url, "title": title_of(id, tab) })
                })
                .collect();
            json!({ "id": id, "owner": owner_of(id), "active": active_tab(id), "popped": is_browser_shown(), "tabs": tabs })
        })
        .collect()
}

/// 使用者在畫面上開新分頁：開在這個 session（owner）的那一組，owner 沒給就是使用者自己那一組；還沒有就開一組新的。url 沒給開首頁。回傳 { id, tab }
#[tauri::command]
pub async fn browser_tab_new_for(app: AppHandle, owner: Option<u64>, url: Option<String>) -> Result<Value, String> {
    let existing = match owner {
        Some(agent) => owned_by(agent),
        None => shared_group(),
    };
    let id = match existing {
        Some(id) => id,
        None => create_browser(&app, owner)?,
    };
    let tab = match (existing, url.as_deref()) {
        (Some(_), url) => new_tab(&app, id, url)?,
        // 新的一組本來就有一個首頁分頁：直接用它
        (None, Some(url)) => {
            navigate(&app, id, url)?;
            active_tab(id).ok_or("開分頁失敗")?
        }
        (None, None) => active_tab(id).ok_or("開分頁失敗")?,
    };
    Ok(json!({ "id": id, "tab": tab }))
}

/// 換這一組的主人（首頁工作區的瀏覽器交給剛開的 session）；None＝不屬於任何 session
#[tauri::command]
pub async fn browser_set_owner(app: AppHandle, id: u64, owner: Option<u64>) {
    if let Ok(mut owners) = OWNERS.lock() {
        owners.get_or_insert_with(HashMap::new).insert(id, owner);
    }
    notify_tabs(&app, id);
}

fn load_count(id: u64) -> u64 {
    LOADS.0.lock().ok().and_then(|c| c.as_ref()?.get(&id).copied()).unwrap_or(0)
}

fn wait_for_load(id: u64, after: u64) -> bool {
    let (counts, changed) = &LOADS;
    let Ok(guard) = counts.lock() else {
        return false;
    };
    changed
        .wait_timeout_while(guard, LOAD_TIMEOUT, |c| {
            c.as_ref().and_then(|c| c.get(&id)).copied().unwrap_or(0) == after
        })
        .map(|(_, timeout)| !timeout.timed_out())
        .unwrap_or(false)
}

// 頁面裡共用的小工具：可互動元素的掃描與「編號穩定」。同一個元素在多次讀取之間維持同一個編號（WeakMap），新出現的元素拿新的編號，
// 所以點擊之後 agent 不用重讀整頁、舊編號仍然有效；換頁後腳本狀態消失，編號從 1 重來
const REF_PRELUDE: &str = r#"
const MAX_ELEMENTS = __MAX_ELEMENTS__;
const store = (window.__paRefs ??= { map: new WeakMap(), next: 1, last: new Map() });
const isVisible = (el) => { const r = el.getBoundingClientRect(); const s = getComputedStyle(el); return r.width > 0 && r.height > 0 && s.visibility !== 'hidden' && s.display !== 'none'; };
const SELECTOR = 'a[href], button, input:not([type=hidden]), textarea, select, summary, [role=button], [role=link], [role=tab], [role=menuitem], [role=checkbox], [role=switch], [role=radio], [aria-checked], [aria-pressed], [contenteditable=""], [contenteditable=true]';
// LINE 的金鑰頁（line.biz）：回給 agent 的文字一律把像金鑰的字串遮掉（格式見 line::logic 的 is_channel_secret／is_access_token），
// 要在切片之前遮，不然被截到一半的金鑰會漏出開頭
const IS_KEY_PAGE = /(^|\.)line\.biz$/.test(location.hostname);
const KEY_MASK = '●●●（金鑰已遮蔽）';
const redact = (text) => IS_KEY_PAGE ? text.replace(/[A-Za-z0-9+\/=]{32,}/g, (run) => ((run.length === 32 && /^[0-9a-fA-F]+$/.test(run)) || run.length >= 100 ? KEY_MASK : run)) : text;
const clean = (s) => redact((s ?? '').toString()).replace(/\s+/g, ' ').trim().slice(0, 80);
const selectedText = (el) => el.selectedOptions?.[0]?.text ?? '';
const labelOf = (el) => el.tagName === 'SELECT'
  ? `${clean(el.getAttribute('aria-label') || el.name || el.id)} 目前：${clean(selectedText(el)) || '（未選）'}`
  : clean(el.getAttribute('aria-label') || el.innerText || el.value || el.placeholder || el.title || el.name || el.getAttribute('href'));
// 會另開新分頁（target=_blank）或跳到別的網域的連結：列出網址，agent 不必點了才知道去哪（點了新分頁自己接不了手）
const hrefOf = (el) => {
  if (el.tagName !== 'A' || !el.href) return '';
  const isLeaving = el.target === '_blank' || new URL(el.href, location.href).origin !== location.origin;
  return isLeaving ? ` → ${redact(el.href).slice(0, 300)}${el.target === '_blank' ? '（另開新分頁）' : ''}` : '';
};
const kindOf = (el) => el.tagName.toLowerCase() + (el.type && el.tagName !== 'BUTTON' ? `[${el.type}]` : el.getAttribute('role') ? `[${el.getAttribute('role')}]` : '');
// 開關、核取方塊的狀態：aria-checked／aria-pressed 優先，其次原生 checkbox／radio 的 checked
const stateOf = (el) => {
  const aria = el.getAttribute('aria-checked') ?? el.getAttribute('aria-pressed');
  const isOn = aria !== null ? aria === 'true' : (el.type === 'checkbox' || el.type === 'radio') ? el.checked : null;
  return isOn === null ? '' : isOn ? ' （開）' : ' （關）';
};
// 自訂開關常把真正的 checkbox 藏起來（寬高 0）：改點它的 label 或外層，狀態還是讀那個 checkbox
const clickTarget = (el) => {
  if (isVisible(el)) return el;
  if (!el.matches('input[type=checkbox], input[type=radio]')) return null;
  return [el.labels?.[0], el.parentElement].find((candidate) => candidate && isVisible(candidate)) ?? null;
};
const scan = (root, limit) => {
  document.querySelectorAll('[data-pa-ref]').forEach((el) => el.removeAttribute('data-pa-ref'));
  const seen = new Set();
  const found = [];
  for (const source of root.querySelectorAll(SELECTOR)) {
    const target = clickTarget(source);
    if (!target || seen.has(target)) continue;
    seen.add(target);
    found.push({ source, target });
    if (found.length >= limit) break;
  }
  return found.map(({ source, target }) => {
    let ref = store.map.get(target);
    if (!ref) { ref = store.next++; store.map.set(target, ref); }
    target.setAttribute('data-pa-ref', String(ref));
    return { ref, line: `[${ref}] ${kindOf(source)} ${labelOf(target === source ? source : target)}${stateOf(source)}${hrefOf(source)}` };
  });
};
"#;

// browser_read：mode＝full（頁面文字＋元素）｜elements（只要元素）｜content（只要主要內容，去掉導覽列、頁首頁尾）；selector 只讀那個區塊；max_chars 文字上限
pub(crate) const READ_BODY: &str = r#"
const OPTIONS = __OPTIONS__;
const root = OPTIONS.selector ? document.querySelector(OPTIONS.selector) : document;
if (!root) throw new Error('找不到符合 selector 的區塊：' + OPTIONS.selector);
const scanned = OPTIONS.mode === 'content' ? [] : scan(root, MAX_ELEMENTS);
if (OPTIONS.mode !== 'content') store.last = new Map(scanned.map((item) => [item.ref, item.line]));
const SKIP = new Set(['SCRIPT', 'STYLE', 'NOSCRIPT', 'NAV', 'HEADER', 'FOOTER', 'ASIDE', 'SVG']);
const SKIP_ROLES = ['navigation', 'banner', 'contentinfo', 'complementary'];
const contentText = () => {
  const main = OPTIONS.selector ? root : (document.querySelector('main, article, [role=main]') ?? document.body);
  const out = [];
  const walk = (node) => {
    if (node.nodeType === 3) { const t = node.textContent.trim(); if (t) out.push(t); return; }
    if (node.nodeType !== 1) return;
    if (node !== main && (SKIP.has(node.tagName) || SKIP_ROLES.includes(node.getAttribute('role')) || !isVisible(node))) return;
    node.childNodes.forEach(walk);
  };
  walk(main);
  return out.join('\n');
};
const raw = redact(OPTIONS.mode === 'elements' ? '' : OPTIONS.mode === 'content' ? contentText() : ((OPTIONS.selector ? root.innerText : document.body?.innerText) ?? ''));
const text = raw.replace(/\n{3,}/g, '\n\n');
return {
  title: document.title,
  url: location.href,
  text: text.length > OPTIONS.maxChars ? text.slice(0, OPTIONS.maxChars) + '\n…（後面省略）' : text,
  elements: scanned.map((item) => item.line),
};
"#;

// 操作完回「變化」：跟上一次掃描比，列出新增與消失的元素；沒變的元素編號不變，agent 可以直接接著用
pub(crate) const DIFF_BODY: &str = r#"
const MAX_DIFF = 40;
const before = store.last;
const scanned = scan(document, MAX_ELEMENTS);
const after = new Map(scanned.map((item) => [item.ref, item.line]));
store.last = after;
const added = scanned.filter((item) => !before.has(item.ref));
return {
  title: document.title,
  url: location.href,
  added: added.slice(0, MAX_DIFF).map((item) => item.line),
  addedTotal: added.length,
  removed: [...before.keys()].filter((ref) => !after.has(ref)).length,
  total: after.size,
  isFresh: before.size === 0,
};
"#;

const FIND_BODY: &str = r#"
const query = __QUERY__.toLowerCase();
const LIMIT = __LIMIT__;
const scanned = scan(document, MAX_ELEMENTS);
store.last = new Map(scanned.map((item) => [item.ref, item.line]));
const hits = scanned.filter((item) => item.line.toLowerCase().includes(query)).slice(0, LIMIT);
const body = redact(document.body?.innerText ?? '');
const lower = body.toLowerCase();
const snippets = [];
for (let at = lower.indexOf(query); at >= 0 && snippets.length < 5; at = lower.indexOf(query, at + query.length)) {
  snippets.push(body.slice(Math.max(0, at - 40), at + query.length + 60).replace(/\s+/g, ' '));
}
return { hits: hits.map((item) => item.line), snippets, total: scanned.length };
"#;

const EXTRACT_BODY: &str = r#"
const el = document.querySelector(__SELECTOR__);
if (!el) throw new Error('找不到符合 selector 的元素');
const MAX = __MAX__;
const cell = (c) => redact(c.innerText).replace(/\s+/g, ' ').trim().slice(0, 60).replace(/\|/g, '/');
// 區塊裡的開關、核取方塊：innerText 看不出狀態，另外附上
const switchStates = () => [...el.matches('[role=switch], [aria-checked], input[type=checkbox]') ? [el] : [], ...el.querySelectorAll('[role=switch], [aria-checked], input[type=checkbox]')]
  .map((item) => `${clean(item.getAttribute('aria-label') || item.closest('label')?.innerText || item.name || item.id)}${stateOf(item)}`);
const withStates = (text) => { const states = switchStates(); return states.length ? `${text}\n\n開關狀態：\n${states.join('\n')}` : text; };
if (el.tagName === 'TABLE') {
  const rows = [...el.querySelectorAll('tr')].slice(0, 80).map((tr) => [...tr.children].map(cell));
  if (rows.length === 0) return '（空表格）';
  const width = Math.max(...rows.map((r) => r.length));
  const line = (r) => '| ' + Array.from({ length: width }, (_, i) => r[i] ?? '').join(' | ') + ' |';
  return withStates([line(rows[0]), '|' + ' --- |'.repeat(width), ...rows.slice(1).map(line)].join('\n').slice(0, MAX));
}
if (el.tagName === 'UL' || el.tagName === 'OL') return withStates([...el.children].slice(0, 100).map((li, i) => (el.tagName === 'OL' ? (i + 1) + '. ' : '- ') + redact(li.innerText).replace(/\s+/g, ' ').trim()).join('\n').slice(0, MAX));
return withStates(redact(el.innerText ?? '').trim().slice(0, MAX));
"#;

const WAIT_BODY: &str = r#"
const text = __TEXT__, selector = __SELECTOR__, timeout = __TIMEOUT__;
const start = Date.now();
const found = () => (selector ? document.querySelector(selector) !== null : true) && (text ? (document.body?.innerText ?? '').includes(text) : true);
while (!found()) {
  if (Date.now() - start > timeout) return { found: false, waitedMs: Date.now() - start };
  await new Promise((resolve) => setTimeout(resolve, 150));
}
return { found: true, waitedMs: Date.now() - start };
"#;

// 動作之間讓頁面反應的時間（以前固定等 0.6 秒，現在 0.3 秒；換頁另外等載入）
const SETTLE_WAIT: Duration = Duration::from_millis(300);

pub(crate) fn script_with_refs(body: &str) -> String {
    format!("{REF_PRELUDE}\n{body}").replace("__MAX_ELEMENTS__", &MAX_ELEMENTS.to_string())
}

fn element_script(reference: u64, action: &str) -> String {
    format!(
        "const el = document.querySelector('[data-pa-ref=\"{reference}\"]'); \
         if (!el) throw new Error('找不到編號 {reference} 的元素，先用 browser_read 或 browser_find 重新讀一次頁面'); \
         el.scrollIntoView({{ block: 'center' }}); {action}"
    )
}

/// 動作做完要回給 agent 的內容：新網址與標題，加上元素的「變化」（不是整頁）
pub(crate) fn after_action(app: &AppHandle, id: u64, did: &str) -> Result<String, String> {
    std::thread::sleep(SETTLE_WAIT);
    let raw = run_script(app, id, &script_with_refs(DIFF_BODY))?;
    let page: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let added: Vec<&str> = page["added"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let summary = if page["isFresh"].as_bool().unwrap_or(false) {
        format!("（換了頁，或還沒讀過這頁）元素共 {} 個；用 browser_find 找東西，或 browser_read 加 mode 讀", page["total"])
    } else {
        format!("元素共 {} 個，新增 {}、消失 {}（沒變的元素編號不變，可以直接用）", page["total"], page["addedTotal"], page["removed"])
    };
    Ok(format!(
        "{did}\n標題：{}\n網址：{}\n{summary}{}",
        page["title"].as_str().unwrap_or(""),
        page["url"].as_str().unwrap_or(""),
        if added.is_empty() || page["isFresh"].as_bool().unwrap_or(false) { String::new() } else { format!("\n新增的元素：\n{}", added.join("\n")) }
    ))
}

/// 錄影中：先在要點的地方畫圈、停一下讓畫面錄到，再點
fn mark_click(app: &AppHandle, id: u64, reference: u64) {
    if crate::recording::is_recording(id) && run_script(app, id, &crate::recording::click_marker_script(reference)).is_ok() {
        std::thread::sleep(CLICK_MARK_WAIT);
    }
}

// browser_click 用 selector 或 text 找元素（編號清單漏掉的非標準可點元素，例如 div 加 onclick）。
// text：可見元素裡文字（或 aria-label、value）最貼近的；先找文字完全相同的，再找包含的，都挑最內層，點它最近的可點祖先（或 cursor:pointer 的元素）
pub(crate) const RESOLVE_BY_BODY: &str = r#"
const SEL = __SELECTOR__, TEXT = __TEXT__;
const textOf = (e) => (e.getAttribute('aria-label') || e.innerText || e.value || '').replace(/\s+/g, ' ').trim();
let el = null, matched = 1;
if (SEL) {
  const all = document.querySelectorAll(SEL);
  if (all.length === 0) throw new Error('找不到符合 ' + SEL + ' 的元素（先用 browser_read 或 browser_find 確認）');
  el = [...all].find(isVisible) ?? all[0]; matched = all.length;
} else {
  const want = TEXT.replace(/\s+/g, ' ').trim();
  const hits = [...document.body.querySelectorAll('*')].filter((e) => isVisible(e) && textOf(e).includes(want));
  const innermost = hits.filter((e) => !hits.some((other) => other !== e && e.contains(other)));
  const pool = innermost.filter((e) => textOf(e) === want);
  const picked = (pool.length ? pool : innermost)[0];
  if (!picked) throw new Error('頁面上找不到文字含「' + want + '」的可見元素（先用 browser_find 確認）');
  matched = (pool.length ? pool : innermost).length;
  el = picked.closest(SELECTOR) ?? (() => { for (let e = picked; e && e !== document.body; e = e.parentElement) if (getComputedStyle(e).cursor === 'pointer') return e; return picked; })();
}
"#;
const CLICK_BY_TAIL: &str = r#"
el.scrollIntoView({ block: 'center' });
el.focus?.(); el.click();
return { what: el.tagName.toLowerCase() + ' ' + clean(textOf(el)), matched };
"#;

// 找到元素後不直接 el.click()，只回中心點，讓 Rust 送真實滑鼠事件
pub(crate) const CLICK_BY_POINT_TAIL: &str = r#"
el.scrollIntoView({ block: 'center' }); el.focus?.();
await new Promise((resolve) => setTimeout(resolve, 120));
const r = el.getBoundingClientRect();
return { what: el.tagName.toLowerCase() + ' ' + clean(textOf(el)), matched, x: r.left + r.width / 2, y: r.top + r.height / 2 };
"#;

/// 用 selector 或 text 點元素；符合好幾個時點第一個並說明。
/// 先送真實滑鼠事件（只聽 pointerdown／mousedown 的網站才點得動），送不了才退回 el.click()
fn click_by(app: &AppHandle, id: u64, selector: Option<&str>, text: Option<&str>) -> Result<String, String> {
    let script_of = |tail: &str| {
        script_with_refs(&format!("{RESOLVE_BY_BODY}{tail}")
            .replace("__SELECTOR__", &json!(selector.unwrap_or("")).to_string())
            .replace("__TEXT__", &json!(text.unwrap_or("")).to_string()))
    };
    let located: Value = serde_json::from_str(&run_script(app, id, &script_of(CLICK_BY_POINT_TAIL))?).map_err(|e| e.to_string())?;
    let is_clicked = match (located["x"].as_f64(), located["y"].as_f64()) {
        (Some(x), Some(y)) => crate::browser_devtools::mouse_click_at(app, id, (x, y)).is_ok(),
        _ => false,
    };
    let hit: Value = if is_clicked {
        located
    } else {
        serde_json::from_str(&run_script(app, id, &script_of(CLICK_BY_TAIL))?).map_err(|e| e.to_string())?
    };
    let matched = hit["matched"].as_u64().unwrap_or(1);
    let note = if matched > 1 { format!("（符合 {matched} 個，點了第一個；要點別個請用更精準的 selector 或 browser_read 的編號）") } else { String::new() };
    after_action(app, id, &format!("已點擊 {}{note}。", hit["what"].as_str().unwrap_or("")))
}

/// browser_click：有 ref 用編號；沒有就用 selector，再沒有用 text
fn click_args(app: &AppHandle, id: u64, args: &Value) -> Result<String, String> {
    if let Some(reference) = args.get("ref").and_then(Value::as_u64) {
        return click(app, id, reference);
    }
    let non_empty = |key: &str| args.get(key).and_then(Value::as_str).filter(|value| !value.trim().is_empty());
    let (selector, text) = (non_empty("selector"), non_empty("text"));
    if selector.is_none() && text.is_none() {
        return Err("browser_click 要給 ref（編號）、selector 或 text 其中一個".to_string());
    }
    click_by(app, id, selector, text)
}

fn click(app: &AppHandle, id: u64, reference: u64) -> Result<String, String> {
    mark_click(app, id, reference);
    // 先送真實滑鼠事件（Google Drive 的選單只聽 pointerdown／mousedown，el.click() 打不開）；送不了才退回 el.click()
    if crate::browser_devtools::mouse_click(app, id, &json!({ "ref": reference })).is_err() {
        run_script(app, id, &element_script(reference, "el.focus?.(); el.click(); return '已點擊';"))?;
    }
    after_action(app, id, &format!("已點擊 [{reference}]。"))
}

// 依 option 的 value、顯示文字（先全等、再包含）找出要選的項目，回它的 value；找不到就丟錯並列出可選項，不要默默沒選到
pub(crate) const PICK_OPTION: &str = "const pickOption = (select, wanted) => { \
  const text = wanted.trim(); const options = [...select.options]; \
  const found = options.find((o) => o.value === wanted) ?? options.find((o) => o.text.trim() === text) ?? (text ? options.find((o) => o.text.includes(text)) : undefined); \
  if (!found) throw new Error('下拉選單沒有「' + wanted + '」這個選項。可選：' + options.map((o) => o.text.trim()).filter(Boolean).slice(0, 60).join('、')); \
  return found.value; };";

/// 輸入的實際動作（不回變化，批次動作會共用）；submit 時等頁面載入
fn type_core(app: &AppHandle, id: u64, reference: u64, text: &str, submit: bool) -> Result<(), String> {
    // React 等框架的受控輸入框要走原生 setter 再發 input 事件；<select> 要先把文字換成 option 的 value
    let action = format!(
        "const value = {text}; el.focus(); {pick_option} \
         if (el.isContentEditable) {{ el.textContent = value; }} \
         else {{ const proto = el instanceof HTMLTextAreaElement ? HTMLTextAreaElement.prototype : el instanceof HTMLSelectElement ? HTMLSelectElement.prototype : HTMLInputElement.prototype; \
           Object.getOwnPropertyDescriptor(proto, 'value').set.call(el, el instanceof HTMLSelectElement ? pickOption(el, value) : value); }} \
         el.dispatchEvent(new Event('input', {{ bubbles: true }})); el.dispatchEvent(new Event('change', {{ bubbles: true }})); \
         if ({submit}) {{ const opts = {{ key: 'Enter', code: 'Enter', keyCode: 13, which: 13, bubbles: true }}; \
           el.dispatchEvent(new KeyboardEvent('keydown', opts)); el.dispatchEvent(new KeyboardEvent('keyup', opts)); \
           if (el.form) el.form.requestSubmit ? el.form.requestSubmit() : el.form.submit(); }} \
         return 'ok';",
        text = json!(text),
        pick_option = PICK_OPTION,
    );
    let before = load_count(id);
    run_script(app, id, &element_script(reference, &action))?;
    if submit {
        wait_for_load(id, before);
    }
    Ok(())
}

fn type_text(app: &AppHandle, id: u64, reference: u64, text: &str, submit: bool) -> Result<String, String> {
    type_core(app, id, reference, text, submit)?;
    after_action(app, id, &format!("已在 [{reference}] 輸入文字{}。", if submit { "並送出" } else { "" }))
}

fn read(app: &AppHandle, id: u64, args: &Value) -> Result<String, String> {
    let mode = args.get("mode").and_then(Value::as_str).unwrap_or("full");
    if !matches!(mode, "full" | "elements" | "content") {
        return Err(format!("不認得的 mode：{mode}（full｜elements｜content）"));
    }
    let max_chars = args.get("max_chars").and_then(Value::as_u64).map_or(MAX_TEXT_CHARS, |n| (n as usize).clamp(200, MAX_TEXT_CHARS));
    let options = json!({ "mode": mode, "selector": args.get("selector").and_then(Value::as_str), "maxChars": max_chars });
    let raw = run_script(app, id, &script_with_refs(&READ_BODY.replace("__OPTIONS__", &options.to_string())))?;
    let page: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let elements = page["elements"]
        .as_array()
        .map(|list| list.iter().filter_map(Value::as_str).collect::<Vec<_>>().join("\n"))
        .unwrap_or_default();
    let text = page["text"].as_str().unwrap_or("");
    Ok(format!(
        "瀏覽器 {id}\n標題：{}\n網址：{}{}{}",
        page["title"].as_str().unwrap_or(""),
        page["url"].as_str().unwrap_or(""),
        if text.is_empty() { String::new() } else { format!("\n\n== 頁面文字 ==\n{text}") },
        if elements.is_empty() { String::new() } else { format!("\n\n== 可操作的元素（用編號點擊或輸入；編號在同一頁內不會變）==\n{elements}") },
    ))
}

// browser_scroll：to＝top｜bottom；沒給 to 就依 direction（down 預設｜up）捲 pixels（預設可視高度的 80%）；
// 有 selector 又沒給 to／direction／pixels 就把那個元素捲到畫面中間；有 selector 又給了捲動參數就捲那個元素本身（頁面內的捲動區塊）
const SCROLL_BODY: &str = r#"
const O = __OPTIONS__;
const target = O.selector ? document.querySelector(O.selector) : null;
if (O.selector && !target) throw new Error('找不到符合 ' + O.selector + ' 的元素');
const hasMove = O.to || O.direction || O.pixels != null;
if (target && !hasMove) target.scrollIntoView({ block: 'center' });
else {
  const box = target ?? document.scrollingElement;
  const view = target ? target.clientHeight : window.innerHeight;
  const max = Math.max(0, box.scrollHeight - view);
  const step = Math.round(O.pixels ?? view * 0.8) * (O.direction === 'up' ? -1 : 1);
  const next = O.to === 'top' ? 0 : O.to === 'bottom' ? max : box.scrollTop + step;
  box.scrollTo({ top: Math.max(0, Math.min(max, next)), behavior: 'instant' });
}
await new Promise((resolve) => setTimeout(resolve, 200));
const box = (target && hasMove) ? target : document.scrollingElement;
const view = (target && hasMove) ? target.clientHeight : window.innerHeight;
return { y: Math.round(box.scrollTop), height: box.scrollHeight, view, atTop: box.scrollTop <= 0, atBottom: box.scrollTop + view >= box.scrollHeight - 1 };
"#;

fn scroll(app: &AppHandle, id: u64, args: &Value) -> Result<String, String> {
    let text = |key: &str| args.get(key).and_then(Value::as_str);
    if let Some(to) = text("to").filter(|to| !matches!(*to, "top" | "bottom")) {
        return Err(format!("不認得的 to：{to}（top｜bottom）"));
    }
    if let Some(direction) = text("direction").filter(|direction| !matches!(*direction, "up" | "down")) {
        return Err(format!("不認得的 direction：{direction}（up｜down）"));
    }
    let options = json!({ "to": text("to"), "direction": text("direction"), "pixels": args.get("pixels").and_then(Value::as_u64), "selector": text("selector").filter(|s| !s.trim().is_empty()) });
    let raw = run_script(app, id, &script_with_refs(&SCROLL_BODY.replace("__OPTIONS__", &options.to_string())))?;
    let pos: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let edge = if pos["atBottom"].as_bool().unwrap_or(false) { "（已到底）" } else if pos["atTop"].as_bool().unwrap_or(false) { "（在最上面）" } else { "" };
    Ok(format!("已捲動。位置 {} / 內容高 {}（可視高 {}）{edge}。元素編號不變；截圖用 browser_screenshot。", pos["y"], pos["height"], pos["view"]))
}

/// browser_find：用文字找元素與頁面文字片段，只回符合的
// browser_screenshot：量指定元素的位置（先捲到畫面中間，等一下讓版面穩定）。找不到元素回 { error: "none" }
pub(crate) const ELEMENT_RECT_BODY: &str = r#"
const el = document.querySelector(__SELECTOR__);
if (!el) return { error: 'none' };
el.scrollIntoView({ block: 'center', inline: 'center' });
await new Promise((resolve) => setTimeout(resolve, 150));
const r = el.getBoundingClientRect();
return { x: r.left, y: r.top, width: r.width, height: r.height, viewportWidth: window.innerWidth };
"#;
// 截圖放這個資料夾（小程式資料夾底下），超過這個時間的下次截圖時順手清掉
pub(crate) const SCREENSHOT_DIR: &str = "screenshots";
const SCREENSHOT_KEEP: Duration = Duration::from_secs(24 * 60 * 60);

/// 截圖檔名：用毫秒時間戳記，同一毫秒內不會有兩張
fn screenshot_name(unix_millis: u128) -> String {
    format!("browser-{unix_millis}.png")
}

/// browser_screenshot：截目前分頁的可視範圍（有給 selector 就只截那個元素），存成 PNG 檔並回傳完整路徑，讓 agent 用 Read 看圖。
/// 背景操作的瀏覽器放在螢幕外照樣截得到（wake 已經處理），不會搶使用者的焦點
fn screenshot(app: &AppHandle, id: u64, args: &Value) -> Result<String, String> {
    let webview = active_webview(app, id).ok_or("找不到這個瀏覽器")?;
    let selector = args.get("selector").and_then(Value::as_str).filter(|s| !s.trim().is_empty());
    // 先量元素位置再截圖：捲動後才截得到
    let area = selector
        .map(|selector| -> Result<(CropArea, f64), String> {
            let body = ELEMENT_RECT_BODY.replace("__SELECTOR__", &json!(selector).to_string());
            let rect: Value = serde_json::from_str(&run_script(app, id, &body)?).map_err(|e| e.to_string())?;
            if rect["error"].is_string() {
                return Err(format!("找不到符合 {selector} 的元素（先用 browser_read 或 browser_find 確認選擇器）"));
            }
            let number = |key: &str| rect[key].as_f64().unwrap_or(0.0);
            if number("width") < 1.0 || number("height") < 1.0 {
                return Err(format!("{selector} 的大小是 0（元素被隱藏或還沒顯示），截不到"));
            }
            Ok((CropArea { x: number("x"), y: number("y"), width: number("width"), height: number("height") }, number("viewportWidth")))
        })
        .transpose()?;
    let is_full_page = args.get("full_page").and_then(Value::as_bool).unwrap_or(false);
    if is_full_page && selector.is_some() {
        return Err("full_page 和 selector 不能同時用（要整頁就不要給 selector）".to_string());
    }
    let (full, truncated) = if is_full_page {
        let size: Value = serde_json::from_str(&run_script(app, id, PAGE_SIZE_BODY)?).map_err(|e| e.to_string())?;
        let (width, height) = (size["width"].as_f64().unwrap_or(0.0).max(1.0), size["height"].as_f64().unwrap_or(0.0).max(1.0));
        (capture_full_page_png(&webview, width, height.min(FULL_PAGE_MAX_HEIGHT))?, height > FULL_PAGE_MAX_HEIGHT)
    } else {
        (capture_png(&webview)?, false)
    };
    let png = match area {
        Some((area, viewport_width)) => crop_png(&full, area, viewport_width)?,
        None => full,
    };
    let dir = crate::platform::app_dir().ok_or("找不到小程式資料夾")?.join(SCREENSHOT_DIR);
    std::fs::create_dir_all(&dir).map_err(|e| format!("建不了截圖資料夾：{e}"))?;
    remove_old_screenshots(&dir);
    let millis = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    let path = dir.join(screenshot_name(millis));
    std::fs::write(&path, &png).map_err(|e| format!("存不了截圖：{e}"))?;
    let whole = if is_full_page { "目前分頁的整頁" } else { "目前分頁的可視範圍" };
    let what = selector.map_or(whole.to_string(), |s| format!("元素 {s}"));
    let cut = if truncated { format!("\n頁面太長，只截了最上面 {FULL_PAGE_MAX_HEIGHT} 像素；後面的用 browser_scroll 捲過去再截。") } else { String::new() };
    Ok(format!("已截圖（{what}，瀏覽器 {id}）：{}\n用 Read 工具讀這個檔案就能看到畫面。{cut}", path.to_string_lossy()))
}

/// 清掉資料夾裡超過 SCREENSHOT_KEEP 的舊截圖；清不掉不影響這次截圖，所以不回報錯誤
pub(crate) fn remove_old_screenshots(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    entries
        .filter_map(Result::ok)
        .filter(|entry| entry.metadata().and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > SCREENSHOT_KEEP))
        .for_each(|entry| {
            let _ = std::fs::remove_file(entry.path());
        });
}

fn find(app: &AppHandle, id: u64, args: &Value) -> Result<String, String> {
    let query = arg_str(args, "text")?;
    let limit = args.get("limit").and_then(Value::as_u64).unwrap_or(15).clamp(1, 50);
    let body = FIND_BODY.replace("__QUERY__", &json!(query).to_string()).replace("__LIMIT__", &limit.to_string());
    let raw = run_script(app, id, &script_with_refs(&body))?;
    let result: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    let hits: Vec<&str> = result["hits"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let snippets: Vec<&str> = result["snippets"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    Ok(format!(
        "找「{query}」（頁面共 {} 個可操作元素）：\n符合的元素 {} 個：\n{}\n頁面文字片段 {} 處：\n{}",
        result["total"],
        hits.len(),
        if hits.is_empty() { "（沒有）".to_string() } else { hits.join("\n") },
        snippets.len(),
        if snippets.is_empty() { "（沒有）".to_string() } else { snippets.iter().map(|s| format!("…{s}…")).collect::<Vec<_>>().join("\n") },
    ))
}

/// browser_extract：把某個區塊整理成精簡的文字（表格→表格、清單→條列）
fn extract(app: &AppHandle, id: u64, args: &Value) -> Result<String, String> {
    let selector = arg_str(args, "selector")?;
    let max = args.get("max_chars").and_then(Value::as_u64).map_or(8000, |n| (n as usize).clamp(200, MAX_TEXT_CHARS));
    let body = EXTRACT_BODY.replace("__SELECTOR__", &json!(selector).to_string()).replace("__MAX__", &max.to_string());
    let raw = run_script(app, id, &script_with_refs(&body))?;
    serde_json::from_str::<String>(&raw).map_err(|e| e.to_string())
}

// browser_eval：腳本長度、逾時（預設 15 秒，可調到 60 秒）。回傳字數上限用 MAX_TEXT_CHARS
const MAX_EVAL_SCRIPT_CHARS: usize = 50_000;
const EVAL_DEFAULT_TIMEOUT_MS: u64 = 15_000;
const EVAL_MAX_TIMEOUT_MS: u64 = 60_000;

/// 回傳太長就截斷並說明還有多少字（純計算）
fn truncate_result(text: &str, max_chars: usize) -> String {
    let total = text.chars().count();
    if total <= max_chars {
        return text.to_string();
    }
    let shown: String = text.chars().take(max_chars).collect();
    format!("{shown}…（結果太長，只回前 {max_chars} 字，還有 {} 字沒回；請在腳本裡只回需要的部分）", total - max_chars)
}

/// browser_eval 要請使用者確認時顯示的「在哪個頁面」。確認本身由 MCP 那邊做（pixel-agents-mcp 的 tools.rs），這裡只提供資料：
/// { label: 給人看的文字, host: 網域（只有 http／https 頁面才有，MCP 拿來做「本 session 同網域允許」） }
fn eval_target(app: &AppHandle, id: u64) -> Result<String, String> {
    let tab = active_tab(id).ok_or("這個瀏覽器還沒有分頁")?;
    let url = browser(app, id)?.url().map_err(|e| e.to_string())?;
    let host = matches!(url.scheme(), "http" | "https").then(|| url.host_str()).flatten();
    Ok(json!({ "label": format!("瀏覽器 {id}，目前分頁：{} {url}", title_of(id, tab)), "host": host }).to_string())
}

/// browser_eval：在目前分頁執行一段 JS（async 函式本體，用 return 回傳 JSON 可序列化的值，可以 await）。
/// 跟頁面自己的程式同一個環境，拿得到頁面的物件（例如編輯器實例）。MCP 端每次執行前都會請使用者確認
fn eval_in_page(app: &AppHandle, id: u64, args: &Value) -> Result<String, String> {
    let script = arg_str(args, "script")?;
    if script.trim().is_empty() {
        return Err("script 是空的".to_string());
    }
    if script.chars().count() > MAX_EVAL_SCRIPT_CHARS {
        return Err(format!("script 太長（上限 {MAX_EVAL_SCRIPT_CHARS} 字）"));
    }
    let timeout = args.get("timeout_ms").and_then(Value::as_u64).unwrap_or(EVAL_DEFAULT_TIMEOUT_MS).clamp(1_000, EVAL_MAX_TIMEOUT_MS);
    let raw = run_in(&browser(app, id)?, script, Duration::from_millis(timeout))
        .map_err(|e| if e.starts_with("網頁沒有回應") { format!("腳本在 {} 秒內沒有結束（可以用 timeout_ms 調長，上限 {} 秒）", timeout / 1000, EVAL_MAX_TIMEOUT_MS / 1000) } else { e })?;
    Ok(truncate_result(&raw, MAX_TEXT_CHARS))
}

/// browser_wait：等某段文字或某個元素出現，取代固定等待
fn wait(app: &AppHandle, id: u64, args: &Value) -> Result<String, String> {
    let text = args.get("text").and_then(Value::as_str).unwrap_or("");
    let selector = args.get("selector").and_then(Value::as_str).unwrap_or("");
    if text.is_empty() && selector.is_empty() {
        return Err("要給 text 或 selector 其中一個".to_string());
    }
    let timeout = args.get("timeout_ms").and_then(Value::as_u64).unwrap_or(10_000).clamp(200, 13_000);
    let body = WAIT_BODY.replace("__TEXT__", &json!(text).to_string()).replace("__SELECTOR__", &json!(selector).to_string()).replace("__TIMEOUT__", &timeout.to_string());
    let raw = run_script(app, id, &body)?;
    let result: Value = serde_json::from_str(&raw).map_err(|e| e.to_string())?;
    Ok(if result["found"].as_bool().unwrap_or(false) {
        format!("等到了（{} 毫秒）。", result["waitedMs"])
    } else {
        format!("等了 {} 毫秒還沒出現。", result["waitedMs"])
    })
}

/// browser_do：一次做好幾個動作（click／type／wait／read），中間步驟只回一行，最後回一次變化（最後一步是 read 就回讀取結果）。
/// 任何一步失敗就停下來並說明做到哪裡
fn do_steps(app: &AppHandle, id: u64, args: &Value) -> Result<String, String> {
    let steps = args.get("steps").and_then(Value::as_array).ok_or("缺少 steps（動作陣列）")?;
    if steps.is_empty() || steps.len() > 20 {
        return Err("steps 要有 1～20 個動作".to_string());
    }
    let mut log: Vec<String> = Vec::new();
    let mut last_read: Option<String> = None;
    let mut changed = false;
    for (index, step) in steps.iter().enumerate() {
        let action = step.get("action").and_then(Value::as_str).unwrap_or_default();
        let number = index + 1;
        let outcome: Result<String, String> = match action {
            "click" => arg_u64(step, "ref").and_then(|reference| {
                mark_click(app, id, reference);
                run_script(app, id, &element_script(reference, "el.focus?.(); el.click(); return '已點擊';"))?;
                std::thread::sleep(SETTLE_WAIT);
                changed = true;
                Ok(format!("點擊 [{reference}]"))
            }),
            "type" => arg_u64(step, "ref").and_then(|reference| {
                let text = arg_str(step, "text")?;
                let submit = step.get("submit").and_then(Value::as_bool).unwrap_or(false);
                type_core(app, id, reference, text, submit)?;
                changed = true;
                Ok(format!("在 [{reference}] 輸入{}", if submit { "並送出" } else { "" }))
            }),
            "wait" => wait(app, id, step).map(|text| {
                last_read = None;
                format!("等待：{text}")
            }),
            "read" => read(app, id, step).map(|text| {
                last_read = Some(text);
                changed = false;
                "讀取".to_string()
            }),
            other => Err(format!("不認得的 action：{other}（click｜type｜wait｜read）")),
        };
        match outcome {
            Ok(line) => log.push(format!("{number}. {line}")),
            Err(error) => return Err(format!("{}\n第 {number} 步失敗：{error}", log.join("\n"))),
        }
    }
    let tail = match last_read {
        Some(text) => text,
        None if changed => after_action(app, id, "")?,
        None => String::new(),
    };
    Ok(format!("{}\n{tail}", log.join("\n")).trim().to_string())
}

/// 背景操作：agent 沒有叫使用者看的時候，網頁放在螢幕外保持運作（藏起來的網頁會暫停繪圖，有些頁面會壞）
fn wake(app: &AppHandle, id: u64) {
    if let Ok(mut awake) = AWAKE.lock() {
        awake.get_or_insert_with(HashMap::new).insert(id, std::time::Instant::now());
    }
    // 卡片上的「瀏覽器使用中」徽章：不管有沒有在看都通知
    eval_main(app, format!("window.__paBrowserBusy?.({id})"));
    if is_active_shown(id) {
        return;
    }
    if is_browser_shown() {
        // 瀏覽器視窗開著：交給視窗排版（這一組的目前分頁會放到視窗外面繼續跑）
        let _ = browser(app, id);
        layout_window(app);
        return;
    }
    if let Ok(webview) = browser(app, id) {
        let _ = webview.set_position(LogicalPosition::new(OFFSCREEN, OFFSCREEN_TOP));
        let _ = webview.set_size(LogicalSize::new(BACKGROUND_WIDTH, BACKGROUND_HEIGHT));
        let _ = webview.show();
    }
}

/// 沒在顯示的分頁過多久就暫停（WebView2 的 TrySuspend：停掉腳本與計時器、釋放記憶體）
const SUSPEND_AFTER: Duration = Duration::from_secs(60);
// 分頁（webview label）→ 從什麼時候開始沒在顯示；已經暫停的另外記，免得重複叫
static HIDDEN_SINCE: Mutex<Option<HashMap<String, std::time::Instant>>> = Mutex::new(None);
static SUSPENDED: Mutex<Option<std::collections::HashSet<String>>> = Mutex::new(None);

/// 現在應該看得到的分頁：使用者正在看的瀏覽器、agent 正在背景操作的瀏覽器，各自的目前分頁
fn visible_tab_labels() -> std::collections::HashSet<String> {
    let awake: Vec<u64> = AWAKE.lock().ok().and_then(|awake| Some(awake.as_ref()?.keys().copied().collect())).unwrap_or_default();
    let shown = shown_tab().map(|(id, tab)| label_of(id, tab));
    awake.into_iter().filter_map(|id| Some(label_of(id, active_tab(id)?))).chain(shown).collect()
}

/// 哪些分頁該暫停了：沒在顯示超過 SUSPEND_AFTER、而且還沒暫停過的。順便更新「從什麼時候開始沒在顯示」的紀錄
fn tabs_to_suspend(all: &[String], visible: &std::collections::HashSet<String>) -> Vec<String> {
    let (Ok(mut hidden), Ok(mut suspended)) = (HIDDEN_SINCE.lock(), SUSPENDED.lock()) else {
        return Vec::new();
    };
    let hidden = hidden.get_or_insert_with(HashMap::new);
    let suspended = suspended.get_or_insert_with(std::collections::HashSet::new);
    // 已經關掉的分頁、又看得到的分頁，都從紀錄拿掉（看得到時 WebView2 會自己恢復）
    hidden.retain(|label, _| all.contains(label) && !visible.contains(label));
    suspended.retain(|label| all.contains(label) && !visible.contains(label));
    let now = std::time::Instant::now();
    let due: Vec<String> = all
        .iter()
        .filter(|label| !visible.contains(*label))
        .filter(|label| now.duration_since(*hidden.entry((*label).clone()).or_insert(now)) >= SUSPEND_AFTER && !suspended.contains(*label))
        .cloned()
        .collect();
    due.iter().for_each(|label| {
        suspended.insert(label.clone());
    });
    due
}

/// 把閒置的分頁暫停；之後 show() 時 WebView2 會自動恢復
fn suspend_idle_tabs(app: &AppHandle) {
    let webviews = app.webviews();
    let all: Vec<String> = webviews.keys().filter(|label| parse_label(label).is_some()).cloned().collect();
    for label in tabs_to_suspend(&all, &visible_tab_labels()) {
        if let Some(webview) = webviews.get(&label) {
            suspend(webview);
        }
    }
}

#[cfg(windows)]
fn suspend(webview: &Webview<Wry>) {
    use webview2_com::{Microsoft::Web::WebView2::Win32::ICoreWebView2_3, TrySuspendCompletedHandler};
    use windows_core::Interface;

    let _ = webview.with_webview(|platform| unsafe {
        let Ok(core) = platform.controller().CoreWebView2() else {
            return;
        };
        let Ok(core) = core.cast::<ICoreWebView2_3>() else {
            return;
        };
        // 還看得到（或正在播放聲音等）時 WebView2 會拒絕暫停，不必處理
        let handler = TrySuspendCompletedHandler::create(Box::new(|_result, _is_successful| Ok(())));
        let _ = core.TrySuspend(&handler);
    });
}

#[cfg(not(windows))]
fn suspend(_webview: &Webview<Wry>) {}

/// 背景操作閒置太久就收回去（藏起來）；使用者正在看的不動
fn rest_idle(app: &AppHandle) {
    let idle: Vec<u64> = AWAKE
        .lock()
        .ok()
        .and_then(|awake| Some(awake.as_ref()?.iter().filter(|(id, at)| !is_active_shown(**id) && at.elapsed() > AWAKE_IDLE).map(|(id, _)| *id).collect()))
        .unwrap_or_default();
    for id in idle {
        if let Some(webview) = active_webview(app, id) {
            let _ = webview.hide();
        }
        if let Ok(mut awake) = AWAKE.lock() {
            awake.as_mut().map(|a| a.remove(&id));
        }
    }
}

fn list(app: &AppHandle) -> Result<String, String> {
    let all = browsers(app);
    if all.is_empty() {
        return Ok("目前沒有瀏覽器。browser_open 會自動開一個新的。".to_string());
    }
    let last = LAST_USED.lock().ok().and_then(|last| *last);
    let lines: Vec<String> = all
        .iter()
        .map(|(id, webview)| {
            let url = webview.url().map(|url| url.to_string()).unwrap_or_default();
            let mark = if Some(*id) == last { "（上次用的）" } else { "" };
            let owner = match bound_agent_of(*id) {
                Some(agent) => format!("（屬於 agent {agent} 的 session）"),
                None => "（使用者自己的分頁）".to_string(),
            };
            format!("- 瀏覽器 {id}{mark}{owner}：{url}")
        })
        .collect();
    Ok(format!("目前的瀏覽器（browser 參數填數字）：\n{}", lines.join("\n")))
}

/// 頁面告訴我們目前 session 綁的瀏覽器；None＝沒有
#[tauri::command]
pub fn browser_prefer(id: Option<u64>) {
    if let Ok(mut preferred) = PREFERRED.lock() {
        *preferred = id;
    }
}

/// 頁面告訴我們畫面上的 Claude session：[{ session, agent }]
#[tauri::command]
pub fn browser_sessions(entries: Value) {
    let map: HashMap<String, SessionInfo> = entries
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let session = entry["session"].as_str()?.to_string();
            let agent = entry["agent"].as_u64()?;
            Some((session, SessionInfo { agent }))
        })
        .collect();
    if let Ok(mut sessions) = SESSIONS.lock() {
        *sessions = Some(map);
    }
}

/// 請求是哪個 session 送的（MCP 帶來的，handle_connection 放進 args.__session）
fn caller_session(args: &Value) -> Option<String> {
    args.get("__session").and_then(Value::as_str).map(str::to_string)
}

fn session_info(session: &str) -> Option<SessionInfo> {
    SESSIONS.lock().ok()?.as_ref()?.get(session).copied()
}

/// browser 參數：數字＝指定那一個；"new"＝開新的；沒給＝這個 session 的瀏覽器，不知道是哪個 session 才用上次用的
enum Target {
    Existing(u64),
    New,
    // 幫這個 session（agent）開一組自己的分頁
    NewFor(u64),
    // 在這個瀏覽器多開一個分頁
    NewTab(u64),
}

// 瀏覽器只存在小程式的記憶體裡：工坊重啟後，agent 手上舊的瀏覽器編號與分頁都不在了
const RESTART_HINT: &str = "（工坊重新啟動後，原本的瀏覽器與分頁不會保留，頁面要重新用 browser_open 開、元素編號也要重讀）";

/// 不認得的 session（畫面還沒對到它是哪個 agent）：請畫面用它的工作資料夾去對，等一下再查
fn wait_for_session(app: &AppHandle, session: &str, cwd: Option<&str>) -> Option<SessionInfo> {
    if let Some(info) = session_info(session) {
        return Some(info);
    }
    let request = json!({ "session": session, "cwd": cwd });
    eval_main(app, format!("window.__paResolveSession?.({request})"));
    (0..SESSION_WAIT_STEPS).find_map(|_| {
        std::thread::sleep(SESSION_WAIT_STEP);
        session_info(session)
    })
}

/// 呼叫的 session 在畫面上時：用它自己那一組分頁（沒有才用彈出的全局那組），都沒有就幫它開一組
fn session_target(app: &AppHandle, args: &Value, allow_new: bool) -> Option<Result<Target, String>> {
    let session = caller_session(args)?;
    let info = wait_for_session(app, &session, args.get("__session_cwd").and_then(Value::as_str))?;
    // 只用自己那一組；沒有就開一組自己的，不去動使用者的分頁
    let own = owned_by(info.agent);
    let wants_new = args.get("browser").and_then(Value::as_str) == Some("new");
    Some(match (own, wants_new, allow_new) {
        (Some(id), true, true) => Ok(Target::NewTab(id)),
        (Some(id), _, _) => Ok(Target::Existing(id)),
        (None, _, true) => Ok(Target::NewFor(info.agent)),
        (None, _, false) => Err(format!("這個 session 還沒有瀏覽器，先用 browser_open 開網頁。{RESTART_HINT}")),
    })
}

fn target_of(app: &AppHandle, args: &Value, allow_new: bool) -> Result<Target, String> {
    let value = args.get("browser");
    if let Some(id) = value.and_then(Value::as_u64).or_else(|| value?.as_str()?.parse().ok()) {
        // 每個 session 只動自己的分頁：指定了別的 session 的那一組就拒絕
        let caller = caller_session(args).and_then(|session| session_info(&session)).map(|info| info.agent);
        let owner = owner_of(id);
        if let (Some(caller), Some(owner)) = (caller, owner) {
            if caller != owner {
                return Err(format!("瀏覽器 {id} 是別的 session 的分頁，不能操作；不填 browser 就是用你自己的分頁。"));
            }
        }
        return if browser_exists(id) {
            Ok(Target::Existing(id))
        } else {
            Err(format!("沒有瀏覽器 {id}。{RESTART_HINT}\n{}", list(app)?))
        };
    }
    if let Some(target) = session_target(app, args, allow_new) {
        return target;
    }
    if value.and_then(Value::as_str) == Some("new") {
        return if allow_new { Ok(Target::New) } else { Err("只有 browser_open 可以開新的瀏覽器".to_string()) };
    }
    // 認不出是哪個 session（例如外部 agent）：每個 session 只動自己的分頁，所以只能用不屬於任何 session 的那幾組；
    // 先用使用者最近看的那一組（沒有主人時），再來是上次用的、只有一組時用那一組
    let is_free = |id: u64| owner_of(id).is_none();
    let preferred = PREFERRED.lock().ok().and_then(|p| *p).filter(|id| browser_exists(*id) && is_free(*id));
    if let Some(id) = preferred {
        return Ok(Target::Existing(id));
    }
    let all: Vec<(u64, Webview<Wry>)> = browsers(app).into_iter().filter(|(id, _)| is_free(*id)).collect();
    let last = LAST_USED.lock().ok().and_then(|last| *last).filter(|id| all.iter().any(|(other, _)| other == id));
    match (last, all.len()) {
        (Some(id), _) if !allow_new => Ok(Target::Existing(id)),
        (_, 0) if allow_new => Ok(Target::New),
        (_, 0) => Err(format!("目前沒有瀏覽器，先用 browser_open 開網頁。{RESTART_HINT}")),
        (_, 1) if !allow_new => Ok(Target::Existing(all[0].0)),
        // 開網頁時已經有瀏覽器：一定要指定，讓 agent 先問使用者要用哪一個
        _ => Err(format!(
            "已經有瀏覽器了，請指定 browser：填數字用現有的，或填 \"new\" 開新的（先問使用者要用哪一個）。\n{}",
            list(app)?
        )),
    }
}

fn use_browser(id: u64) {
    if let Ok(mut last) = LAST_USED.lock() {
        *last = Some(id);
    }
}

fn existing(app: &AppHandle, args: &Value) -> Result<u64, String> {
    match target_of(app, args, false)? {
        Target::Existing(id) => {
            use_browser(id);
            wake(app, id);
            Ok(id)
        }
        Target::New | Target::NewFor(_) | Target::NewTab(_) => Err("只有 browser_open 可以開新的瀏覽器".to_string()),
    }
}

fn open(app: &AppHandle, args: &Value) -> Result<String, String> {
    let url = arg_str(args, "url")?;
    let target = target_of(app, args, true)?;
    let id = match target {
        Target::Existing(id) | Target::NewTab(id) => id,
        // 認不出 session 時開的新瀏覽器：使用者自己那一組只有一組，已經有就在裡面開新分頁
        Target::New => match shared_group() {
            Some(id) => {
                use_browser(id);
                wake(app, id);
                let before = load_count(id);
                new_tab(app, id, Some(url))?;
                let loaded = wait_for_load(id, before);
                return Ok(format!(
                    "瀏覽器 {id}（使用者自己的分頁）{}：{url}。用 browser_read 讀內容。",
                    if loaded { "開了新分頁" } else { "開了新分頁，但 30 秒內沒等到載入完成" }
                ));
            }
            None => create_browser(app, None)?,
        },
        Target::NewFor(agent) => create_browser(app, Some(agent))?,
    };
    use_browser(id);
    wake(app, id);
    let before = load_count(id);
    let target = if matches!(target, Target::NewTab(_)) {
        new_tab(app, id, Some(url))?;
        url.to_string()
    } else {
        navigate(app, id, url)?
    };
    // 預設背景：不切換使用者的畫面，也不替使用者打開工作區（工作區開關與大小只由使用者操作）。
    // foreground 為 true（或之後 browser_show）才切到這個瀏覽器讓使用者看
    if args.get("foreground").and_then(Value::as_bool).unwrap_or(false) {
        reveal(app, id);
    }
    let loaded = wait_for_load(id, before);
    Ok(format!(
        "瀏覽器 {id} {}：{target}。用 browser_read 讀內容。",
        if loaded { "已開啟" } else { "已送出，但 30 秒內沒等到載入完成" }
    ))
}

/// browser_tabs：列出分頁；給了 tab 就先切到那一個
fn tabs_text(app: &AppHandle, id: u64, switch_to: Option<u64>) -> Result<String, String> {
    if let Some(tab) = switch_to {
        switch_tab(app, id, tab)?;
    }
    let active = active_tab(id);
    let lines: Vec<String> = tab_order(id)
        .into_iter()
        .map(|tab| {
            let url = app.get_webview(&label_of(id, tab)).and_then(|w| w.url().ok()).map(|u| u.to_string()).unwrap_or_default();
            let mark = if Some(tab) == active { "（目前）" } else { "" };
            format!("- 分頁 {tab}{mark}：{} {url}", title_of(id, tab))
        })
        .collect();
    Ok(format!("瀏覽器 {id} 的分頁（browser_tabs 的 tab 填數字可以切換）：\n{}", lines.join("\n")))
}

fn arg_u64(args: &Value, key: &str) -> Result<u64, String> {
    args.get(key).and_then(Value::as_u64).ok_or_else(|| format!("缺少 {key}"))
}

pub(crate) fn arg_str<'a>(args: &'a Value, key: &str) -> Result<&'a str, String> {
    args.get(key).and_then(Value::as_str).ok_or_else(|| format!("缺少 {key}"))
}

// 頁面上所有「沒有空白、32～400 字」的字串（輸入框的值與文字節點）：LINE 引導設定從裡面挑出金鑰（line::logic 判斷格式），
// 金鑰只在小程式裡流動，不回給 agent
const KEY_CANDIDATES_BODY: &str = r#"
const values = new Set();
const keep = (text) => { const value = (text ?? '').trim(); if (value.length >= 32 && value.length <= 400 && !/\s/.test(value)) values.add(value); };
document.querySelectorAll('input, textarea').forEach((el) => keep(el.value));
const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT);
for (let node = walker.nextNode(); node; node = walker.nextNode()) keep(node.textContent);
return [...values];
"#;

/// 呼叫的 session 正在用的瀏覽器頁面上，可能是金鑰的字串
pub(crate) fn key_candidates(app: &AppHandle, args: &Value) -> Result<Vec<String>, String> {
    let raw = run_script(app, existing(app, args)?, KEY_CANDIDATES_BODY)?;
    serde_json::from_str(&raw).map_err(|e| e.to_string())
}

fn dispatch(app: &AppHandle, op: &str, args: &Value) -> Result<String, String> {
    match op {
        "list" => list(app),
        "downloads" => Ok(crate::downloads::list_text()),
        "record_start" => {
            let id = existing(app, args)?;
            crate::recording::start(app, id, &browser(app, id)?)
        }
        "record_stop" => crate::recording::stop(app, existing(app, args)?),
        "screenshot" => screenshot(app, existing(app, args)?, args),
        "tabs" => tabs_text(app, existing(app, args)?, args.get("tab").and_then(Value::as_u64)),
        "new_tab" => {
            let id = existing(app, args)?;
            let tab = new_tab(app, id, args.get("url").and_then(Value::as_str))?;
            if args.get("foreground").and_then(Value::as_bool).unwrap_or(false) {
                reveal(app, id);
            }
            Ok(format!("瀏覽器 {id} 已開新分頁 {tab}（目前分頁已切過去，使用者看的畫面不變）。用 browser_read 讀內容。"))
        }
        "close_tab" => {
            let id = existing(app, args)?;
            let mut requested: Vec<u64> = args.get("tabs").and_then(Value::as_array).map(|tabs| tabs.iter().filter_map(Value::as_u64).collect()).unwrap_or_default();
            requested.sort_unstable();
            requested.dedup();
            if requested.is_empty() {
                return Err("缺少 tabs（要關的分頁編號，用 browser_tabs 看）".to_string());
            }
            close_tabs(app, id, &requested)
        }
        "open" => open(app, args),
        "read" => read(app, existing(app, args)?, args),
        "find" => find(app, existing(app, args)?, args),
        "extract" => extract(app, existing(app, args)?, args),
        "wait" => wait(app, existing(app, args)?, args),
        "eval" => eval_in_page(app, existing(app, args)?, args),
        "eval_target" => eval_target(app, existing(app, args)?),
        "do" => do_steps(app, existing(app, args)?, args),
        "show" => {
            let id = existing(app, args)?;
            reveal(app, id);
            Ok(format!("已讓瀏覽器 {id} 所在的視窗在工作列閃爍提示使用者；不會切畫面也不會搶焦點，使用者有空才會過去。需要使用者操作（登入、驗證碼、確認）時用，之後用 browser_read 或 browser_screenshot 確認他做完了沒。"))
        }
        "console" => crate::browser_devtools::console(existing(app, args)?, args),
        "network" => crate::browser_devtools::network(existing(app, args)?, args),
        "hover" => crate::browser_devtools::hover(app, existing(app, args)?, args),
        "press_key" => crate::browser_devtools::press_key(app, existing(app, args)?, args),
        "drag" => crate::browser_devtools::drag(app, existing(app, args)?, args),
        "dialog" => crate::browser_devtools::dialog(existing(app, args)?, args),
        "upload" => crate::browser_devtools::upload(app, existing(app, args)?, args),
        "emulate" => crate::browser_devtools::emulate(app, existing(app, args)?, args),
        "click" => click_args(app, existing(app, args)?, args),
        "scroll" => scroll(app, existing(app, args)?, args),
        "type" => type_text(
            app,
            existing(app, args)?,
            arg_u64(args, "ref")?,
            arg_str(args, "text")?,
            args.get("submit").and_then(Value::as_bool).unwrap_or(false),
        ),
        "back" => {
            let id = existing(app, args)?;
            let before = load_count(id);
            browser(app, id)?.eval("history.back()").map_err(|e| e.to_string())?;
            wait_for_load(id, before);
            Ok("已回上一頁。".to_string())
        }
        // 使用者自己的 Chrome（chrome.rs）
        other if other.starts_with("chrome_") => crate::chrome::handle(other, args),
        // LINE 遙控的引導設定（只接受引導對話那個 session，見 line::handle_control）
        other if other.starts_with("line_setup_") => crate::line::handle_control(app, other, args),
        other => crate::desktop_ops::handle(app, other, args),
    }
}

/// 控制埠讀一行請求的等待上限與長度上限
const CONTROL_READ_TIMEOUT: Duration = Duration::from_secs(10);
const CONTROL_MAX_LINE_BYTES: u64 = 4 * 1024 * 1024;

fn handle_connection(app: &AppHandle, token: &str, stream: TcpStream) {
    let Ok(writer) = stream.try_clone() else {
        return;
    };
    let mut writer = writer;
    let mut line = String::new();
    // 本機任何程序都連得上這個埠：不送資料的連線不能永遠佔著一條執行緒，一行也不能無限長
    let _ = stream.set_read_timeout(Some(CONTROL_READ_TIMEOUT));
    if BufReader::new(std::io::Read::take(stream, CONTROL_MAX_LINE_BYTES)).read_line(&mut line).is_err() {
        return;
    }
    let request: Value = serde_json::from_str(&line).unwrap_or(Value::Null);
    let response = if request.get("token").and_then(Value::as_str) != Some(token) {
        json!({ "ok": false, "error": "token 不對" })
    } else {
        let op = request
            .get("op")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let args = request.get("args").cloned().unwrap_or(Value::Null);
        // 呼叫的 session 放進 args，挑瀏覽器時用（見 session_target）
        let args = match (args, request.get("session").and_then(Value::as_str)) {
            (Value::Object(mut map), Some(session)) => {
                map.insert("__session".to_string(), Value::String(session.to_string()));
                map.insert("__session_cwd".to_string(), request.get("session_cwd").cloned().unwrap_or(Value::Null));
                Value::Object(map)
            }
            (args, _) => args,
        };
        let download_mark = crate::downloads::mark();
        let result = dispatch(app, op, &args);
        let result = match op {
            "open" | "click" | "type" | "do" | "new_tab" => result.map(|text| text + &crate::downloads::report_since(download_mark)),
            _ => result,
        };
        match result {
            Ok(text) => json!({ "ok": true, "text": text }),
            Err(error) => json!({ "ok": false, "error": error }),
        }
    };
    let _ = writeln!(writer, "{response}");
}

fn random_token() -> String {
    // 用作業系統的亂數（跟 lan.rs、ide.rs 一樣），不用雜湊表的種子湊
    let mut bytes = [0u8; 16];
    getrandom::fill(&mut bytes).expect("作業系統給不出亂數");
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// 控制檔指到的埠連不上（另一個工坊關掉時留下的）就是過期的（要連到本機，所以逾時設短）
fn is_control_file_stale(app_dir: &Path, own_port: u16) -> bool {
    let recorded = std::fs::read_to_string(app_dir.join(CONTROL_FILE))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .and_then(|control| control["port"].as_u64());
    match recorded {
        Some(port) if port == u64::from(own_port) => false,
        Some(port) => u16::try_from(port).map_or(true, |port| TcpStream::connect_timeout(&SocketAddr::from(([127, 0, 0, 1], port)), Duration::from_millis(300)).is_err()),
        None => true,
    }
}

fn write_control_file(app_dir: &Path, port: u16, token: &str) -> Result<(), String> {
    std::fs::create_dir_all(app_dir).map_err(|e| e.to_string())?;
    std::fs::write(app_dir.join(CONTROL_FILE), json!({ "port": port, "token": token }).to_string()).map_err(|e| e.to_string())
}

/// 開控制埠，寫出 browser-control.json 給 pixel-agents-mcp。
/// 同時開好幾個工坊（例如開發版）時檔案是後開的贏；後開的關掉後檔案會指向死掉的埠，
/// 所以還活著的工坊每 15 秒檢查一次，發現過期就改寫成自己的
pub fn start_control_server(app: AppHandle, app_dir: &Path) -> Result<(), String> {
    let listener = TcpListener::bind("127.0.0.1:0").map_err(|e| e.to_string())?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let token = random_token();
    write_control_file(app_dir, port, &token)?;
    let resting = app.clone();
    let (heal_dir, heal_token) = (app_dir.to_path_buf(), token.clone());
    std::thread::spawn(move || loop {
        std::thread::sleep(Duration::from_secs(15));
        if is_control_file_stale(&heal_dir, port) {
            let _ = write_control_file(&heal_dir, port, &heal_token);
        }
        rest_idle(&resting);
        suspend_idle_tabs(&resting);
    });
    std::thread::spawn(move || {
        listener.incoming().flatten().for_each(|stream| {
            let app = app.clone();
            let token = token.clone();
            std::thread::spawn(move || handle_connection(&app, &token, stream));
        });
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn insert_index_puts_link_tabs_right_of_opener_in_order() {
        // 沒有 opener：排最後
        assert_eq!(insert_index(&[1, 2, 3], None, &[]), 3);
        // 第一個從 1 點出來的：緊接在 1 右邊
        assert_eq!(insert_index(&[1, 2, 3], Some(1), &[]), 1);
        // 1 已經點出 4、5（排在 1 右邊）：下一個排在它們後面，不插到 2 前面以外的地方
        assert_eq!(insert_index(&[1, 4, 5, 2, 3], Some(1), &[4, 5]), 3);
        // opener 已經關掉：排最後
        assert_eq!(insert_index(&[2, 3], Some(1), &[]), 2);
    }

    #[test]
    fn viewport_too_small_is_unusable() {
        assert!(is_usable_viewport((800.0, 600.0)));
        assert!(!is_usable_viewport((1.0, 1.0)));
        assert!(!is_usable_viewport((800.0, 99.0)));
    }

    #[test]
    fn placement_shows_viewed_tab_keeps_working_tabs_running_offscreen() {
        let working = [(2, 5)];
        assert_eq!(placement_of((1, 1), Some((1, 1)), &working), Placement::Content);
        assert_eq!(placement_of((2, 5), Some((1, 1)), &working), Placement::Offscreen);
        assert_eq!(placement_of((2, 6), Some((1, 1)), &working), Placement::Hidden);
        // 使用者正在看的就是 agent 在操作的：放在畫面上就好
        assert_eq!(placement_of((2, 5), Some((2, 5)), &working), Placement::Content);
    }

    #[test]
    fn fallback_shown_keeps_existing_tab_then_group_then_shared_then_first() {
        let groups = vec![(1, vec![1, 2], 2), (3, vec![7], 7)];
        assert_eq!(fallback_shown(Some((1, 1)), &groups, Some(3)), Some((1, 1)));
        // 那一頁關了：改看同一組的目前分頁
        assert_eq!(fallback_shown(Some((1, 9)), &groups, Some(3)), Some((1, 2)));
        // 那一組整個沒了：看使用者自己那一組
        assert_eq!(fallback_shown(Some((5, 1)), &groups, Some(3)), Some((3, 7)));
        // 沒有使用者自己的組：看第一組
        assert_eq!(fallback_shown(None, &groups, None), Some((1, 2)));
        assert_eq!(fallback_shown(None, &[], None), None);
    }

    #[test]
    fn window_title_marks_claude_owner_only() {
        assert_eq!(pop_title("", "Google"), "Google — 瀏覽器 — 工坊");
        assert_eq!(pop_title("雪板", "表單"), "【雪板】表單 — 瀏覽器 — 工坊");
    }

    #[test]
    fn close_plan_keeps_active_when_it_survives() {
        let plan = plan_close(&[1, 2, 3, 4], 4, &[1, 2]).unwrap();
        assert_eq!(plan, ClosePlan { remaining: vec![3, 4], active: 4 });
    }

    #[test]
    fn close_plan_moves_active_to_next_remaining_or_last() {
        assert_eq!(plan_close(&[1, 2, 3, 4], 2, &[2, 3]).unwrap().active, 4);
        assert_eq!(plan_close(&[1, 2, 3, 4], 4, &[3, 4]).unwrap().active, 2);
    }

    #[test]
    fn close_plan_refuses_missing_tab_and_closing_everything() {
        assert!(plan_close(&[1, 2], 1, &[9]).is_err());
        assert!(plan_close(&[1, 2], 1, &[1, 2]).is_err());
        assert!(plan_close(&[1], 1, &[1]).is_err());
    }

    #[test]
    fn report_is_only_taken_from_the_webview_it_was_sent_to() {
        let (sender, receiver) = mpsc::channel();
        let mut pending = HashMap::from([(7, PendingReport { sender, label: "main".to_string() })]);
        // 外部網站的分頁拿主畫面請求的編號來回覆：不收，請求還留著
        assert!(take_report(&mut pending, ReportClaim { id: 7, caller: "browser-1-1" }).is_none());
        assert!(pending.contains_key(&7));
        // 編號不存在：不收
        assert!(take_report(&mut pending, ReportClaim { id: 8, caller: "main" }).is_none());
        // 從當初送去的 webview 回來：收下並拿掉登記
        let taken = take_report(&mut pending, ReportClaim { id: 7, caller: "main" }).expect("expected reply accepted");
        taken.send(Ok("true".to_string())).unwrap();
        assert_eq!(receiver.recv().unwrap(), Ok("true".to_string()));
        assert!(pending.is_empty());
    }

    #[test]
    fn eval_result_is_truncated_with_remaining_count() {
        assert_eq!(truncate_result("abc", 3), "abc");
        let truncated = truncate_result("abcdef", 4);
        assert!(truncated.starts_with("abcd…"), "{truncated}");
        assert!(truncated.contains("還有 2 字"), "{truncated}");
        // 以字元計，不會把中文切到一半
        assert!(truncate_result("你好世界", 2).starts_with("你好…"));
    }

    #[test]
    fn tabs_only_navigate_to_web_pages() {
        ["https://example.com/", "http://localhost:5173/", "about:blank", "blob:https://example.com/1234"]
            .iter()
            .for_each(|url| assert!(is_web_navigation(&url.parse().unwrap()), "{url} should be allowed"));
        ["file:///C:/Users/me/Downloads/x.html", "ms-settings:privacy", "javascript:alert(1)", "data:text/html,hi"]
            .iter()
            .for_each(|url| assert!(!is_web_navigation(&url.parse().unwrap()), "{url} should be blocked"));
    }

    #[test]
    fn selection_is_only_accepted_once_from_the_picking_tab() {
        let mut picking = HashMap::from([(3, "browser-3-2".to_string())]);
        // 別的瀏覽器的分頁替 3 號送：不收
        assert!(!take_pick(&mut picking, PickClaim { id: 3, caller: "browser-5-1" }));
        // 沒在選取的瀏覽器：不收
        assert!(!take_pick(&mut picking, PickClaim { id: 5, caller: "browser-5-1" }));
        // 同一個瀏覽器但不是注入選取腳本的那個分頁：不收
        assert!(!take_pick(&mut picking, PickClaim { id: 3, caller: "browser-3-1" }));
        // 正確的分頁：收一次，之後再送就不收
        assert!(take_pick(&mut picking, PickClaim { id: 3, caller: "browser-3-2" }));
        assert!(!take_pick(&mut picking, PickClaim { id: 3, caller: "browser-3-2" }));
    }

    fn png_of(width: u32, height: u32) -> Vec<u8> {
        let image = image::RgbaImage::from_fn(width, height, |x, y| image::Rgba([x as u8, y as u8, 0, 255]));
        let mut out = Vec::new();
        image.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png).unwrap();
        out
    }

    fn size_of(png: &[u8]) -> (u32, u32) {
        let image = image::load_from_memory(png).unwrap();
        (image.width(), image.height())
    }

    #[test]
    fn crop_scales_page_coordinates_to_screenshot_pixels() {
        // 截圖是網頁的 2 倍大（高 DPI）：網頁上的 10×5 要裁出 20×10 像素
        let cropped = crop_png(&png_of(200, 100), CropArea { x: 10.0, y: 5.0, width: 10.0, height: 5.0 }, 100.0).unwrap();
        assert_eq!(size_of(&cropped), (20, 10));
        let pixel = image::load_from_memory(&cropped).unwrap().to_rgba8().get_pixel(0, 0).0;
        assert_eq!((pixel[0], pixel[1]), (20, 10));
    }

    #[test]
    fn page_pieces_are_scaled_down_and_later_ones_cover_the_overlap() {
        // 頁面 4×6、一次看得到 4 高、捲軸佔 1 寬；Retina 截到兩倍大（10×8）。第二段捲到底是從 2 開始
        let solid = |color: [u8; 4]| {
            let mut png = Vec::new();
            image::RgbaImage::from_pixel(10, 8, image::Rgba(color)).write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
            png
        };
        let (red, blue) = ([255, 0, 0, 255], [0, 0, 255, 255]);
        let page = stitch_page(&[PagePiece { top: 0.0, png: solid(red) }, PagePiece { top: 2.0, png: solid(blue) }], PageSize { width: 4.0, height: 6.0, view: 4.0 }).unwrap();
        let page = image::load_from_memory(&page).unwrap().to_rgba8();
        assert_eq!(page.dimensions(), (4, 6));
        assert_eq!([page.get_pixel(0, 1).0, page.get_pixel(0, 2).0, page.get_pixel(3, 5).0], [red, blue, blue]);
    }

    #[test]
    fn screenshot_file_is_named_by_timestamp() {
        assert_eq!(screenshot_name(1_765_000_000_123), "browser-1765000000123.png");
    }

    #[test]
    fn crop_stays_inside_the_screenshot() {
        let cropped = crop_png(&png_of(50, 40), CropArea { x: 40.0, y: 30.0, width: 500.0, height: 500.0 }, 50.0).unwrap();
        assert_eq!(size_of(&cropped), (10, 10));
        let tiny = crop_png(&png_of(50, 40), CropArea { x: 999.0, y: 999.0, width: 0.0, height: 0.0 }, 50.0).unwrap();
        assert_eq!(size_of(&tiny), (1, 1));
    }

    #[test]
    fn hidden_tabs_are_suspended_once_after_the_idle_period() {
        let all = vec!["browser-901-1".to_string(), "browser-901-2".to_string()];
        let visible: std::collections::HashSet<String> = std::iter::once("browser-901-1".to_string()).collect();
        // 剛藏起來：還不暫停
        assert!(tabs_to_suspend(&all, &visible).is_empty());
        // 把「藏起來的時間」往前撥，超過閒置時間就該暫停，而且只叫一次
        HIDDEN_SINCE.lock().unwrap().as_mut().unwrap().insert("browser-901-2".to_string(), std::time::Instant::now() - SUSPEND_AFTER);
        assert_eq!(tabs_to_suspend(&all, &visible), ["browser-901-2"]);
        assert!(tabs_to_suspend(&all, &visible).is_empty());
        // 又看得到了：紀錄清掉，之後再藏起來要重新計時
        let both: std::collections::HashSet<String> = all.iter().cloned().collect();
        assert!(tabs_to_suspend(&all, &both).is_empty());
        assert!(tabs_to_suspend(&all, &visible).is_empty());
    }
}
