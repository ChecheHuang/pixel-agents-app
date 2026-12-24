//! LINE 遙控：用手機 LINE 傳訊息給「自己建的 LINE bot」，工坊收到後交給一個 LINE 專用的 Claude agent。
//!
//! 流程：LINE → webhook → Dev Tunnels 固定通道（tunnel.rs）→ 本機接收端（receiver.rs）→ 驗簽章 → 依序處理（worker）
//! - 只接受綁定的本人：設定面板產生 6 位數綁定碼，手機傳給 bot 就記住那個 userId；其他人傳的不處理也不回
//! - 一般訊息送進 LINE 專用 agent（不在就在設定選的專案資料夾開一個），用免費的 reply 回「已交給 Claude」
//! - agent 停下來問問題、等權限：頁面（line.js）偵測到就呼叫 line_agent_waiting，這裡把畫面上的選單 push 到 LINE；
//!   使用者回數字就按那個數字鍵，回「取消」按 Esc
//! - 金鑰存在系統認證管理員；webhook 網址由 LINE API 自動設到後台
//!
//! 預留：之後要接「共用 bot＋中繼伺服器」時，只要換掉收訊息的那一層（receiver＋tunnel），
//! 交給 worker 的 Job 與後面的處理（handle_message）不用改。
//!
//! 時間線：webhook（每個連線一條執行緒）與頁面的通知都只把 Job 丟進同一條 worker 佇列，依序處理，
//! 不會兩則訊息同時對終端機打字。

mod api;
// 手機連線（lan.rs）傳上來的圖片、影片也存進同一個資料夾
pub(crate) mod images;
mod inbox;
// 選單摘錄（screen_excerpt）手機連線（lan.rs）也用
pub(crate) mod logic;
mod receiver;
mod store;
mod tunnel;

use serde_json::{json, Value};
use std::{
    path::Path,
    process::Child,
    sync::{mpsc, Arc, Mutex, OnceLock},
    time::{Duration, Instant},
};
use tauri::AppHandle;

use crate::browser::run_in_main;
use crate::office::{self, Status};
use crate::terminal;
use logic::{Command, Decision};

/// 綁定碼多久內有效
const BIND_CODE_TTL: Duration = Duration::from_secs(10 * 60);
const AGENT_NAME: &str = "LINE";
const PAGE_TIMEOUT: Duration = Duration::from_secs(10);
/// 選單出現後等畫面畫完再讀
const MENU_RENDER_WAIT: Duration = Duration::from_millis(800);
/// 按了選項之後等畫面換掉再看還有沒有選單
const AFTER_KEY_WAIT: Duration = Duration::from_millis(1500);
const SCREEN_LINES: usize = 40;
const SETTLE_POLL: Duration = Duration::from_millis(600);
const SETTLE_QUIET_POLLS: u32 = 3;
const SETTLE_MAX_POLLS: u32 = 60;
const ESC: &str = "\x1b";

struct Bind {
    code: String,
    expires_at: Instant,
    /// 這組碼已經被猜錯幾次（滿了就作廢，見 logic::is_bind_exhausted）
    failures: u32,
}

#[derive(Default)]
struct Runtime {
    host: Option<Child>,
    receiver: Option<receiver::Receiver>,
    webhook_url: Option<String>,
    is_webhook_active: Option<bool>,
    bot_name: Option<String>,
    bot_basic_id: Option<String>,
    /// 最近一次出錯（啟動失敗、送不出去）；給設定面板看
    error: Option<String>,
    agent_id: Option<u64>,
    bind: Option<Bind>,
    /// 引導設定對話的資料夾：line_setup_* 只接受工作資料夾是這裡的 session
    guide_path: Option<String>,
}

static RUNTIME: Mutex<Option<Runtime>> = Mutex::new(None);
/// 同時只能有一個啟動或關閉在進行
static SWITCHING: Mutex<()> = Mutex::new(());
static APP: OnceLock<AppHandle> = OnceLock::new();
/// 收件匣是「讀出來、改、寫回去」：worker 收訊息與頁面派工移除可能同時發生，用這把鎖排隊
static INBOX_LOCK: Mutex<()> = Mutex::new(());
static JOBS: OnceLock<Mutex<mpsc::Sender<Job>>> = OnceLock::new();

enum Job {
    Webhook(receiver::Webhook),
    Waiting { agent_id: u64, kind: String },
}

fn with_runtime<T>(change: impl FnOnce(&mut Runtime) -> T) -> T {
    let mut guard = RUNTIME.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    change(guard.get_or_insert_with(Runtime::default))
}

fn record_error(error: &str) {
    eprintln!("[line] {error}");
    with_runtime(|runtime| runtime.error = Some(error.to_owned()));
}

/// 處理 Job 的唯一一條執行緒；閒置時卡在 recv，不吃 CPU
fn jobs() -> mpsc::Sender<Job> {
    JOBS.get_or_init(|| {
        let (sender, receiver) = mpsc::channel::<Job>();
        std::thread::spawn(move || {
            for job in receiver {
                match job {
                    Job::Webhook(webhook) => {
                        handle_webhook(webhook);
                        PENDING_WEBHOOKS.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
                    }
                    Job::Waiting { agent_id, kind } => handle_waiting(agent_id, &kind),
                }
            }
        });
        Mutex::new(sender)
    })
    .lock()
    .unwrap_or_else(|poisoned| poisoned.into_inner())
    .clone()
}

/// 排隊等處理的 webhook 數量上限：驗簽在處理那一端做，偽造的請求不能無限堆積、把真正的訊息擠到後面
const MAX_PENDING_WEBHOOKS: usize = 32;
static PENDING_WEBHOOKS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

fn enqueue(job: Job) {
    if matches!(job, Job::Webhook(_)) && PENDING_WEBHOOKS.fetch_add(1, std::sync::atomic::Ordering::SeqCst) >= MAX_PENDING_WEBHOOKS {
        PENDING_WEBHOOKS.fetch_sub(1, std::sync::atomic::Ordering::SeqCst);
        return eprintln!("[line] 排隊的請求太多，略過一筆");
    }
    if jobs().send(job).is_err() {
        record_error("LINE 的處理佇列停了");
    }
}

// ---- 頁面（line.js、設定面板）----

fn tell_page(script: &str) {
    if let Some(app) = APP.get() {
        if let Err(e) = run_in_main(app, script, PAGE_TIMEOUT) {
            eprintln!("[line] 通知頁面失敗：{e}");
        }
    }
}

fn tell_page_changed() {
    tell_page("window.__paLine?.changed(); return true;");
}

// ---- agent ----

/// LINE 專用 agent 目前的狀態：（狀態、畫面上是不是選單）
fn agent_state(agent_id: u64) -> Result<Option<(Status, bool)>, String> {
    let office = office::open_session()?.finish();
    let Some(agent) = office.agents.get(&agent_id).filter(|agent| agent.has_terminal) else {
        return Ok(None);
    };
    let status = agent.status();
    let is_menu = matches!(status, Status::Question | Status::Permission) || terminal::shows_menu(agent_id);
    Ok(Some((status, is_menu)))
}

/// 等新 agent 的畫面連續幾次都沒變（啟動畫面跑完），太早打字會被吃掉
fn wait_until_screen_settles(agent_id: u64) {
    let mut last = String::new();
    let mut quiet = 0;
    for _ in 0..SETTLE_MAX_POLLS {
        std::thread::sleep(SETTLE_POLL);
        let screen = terminal::read_output(agent_id, SCREEN_LINES).unwrap_or_default();
        if !screen.trim().is_empty() && screen == last {
            quiet += 1;
            if quiet >= SETTLE_QUIET_POLLS {
                return;
            }
        } else {
            quiet = 0;
            last = screen;
        }
    }
}

fn launch_agent(project_path: Option<&str>) -> Result<u64, String> {
    let path = project_path.ok_or("還沒選 LINE agent 的專案資料夾：請到工坊「設定 → LINE 遙控」選一個")?;
    if !Path::new(path).is_dir() {
        return Err(format!("LINE agent 的專案資料夾不在了：{path}"));
    }
    let agent_id = office::open_session()?.launch(Path::new(path))?;
    with_runtime(|runtime| runtime.agent_id = Some(agent_id));
    tell_page(&format!("window.__paDesktop?.nameAgent({{ agentId: {agent_id}, name: {} }}); window.__paLine?.changed(); return true;", json!(AGENT_NAME)));
    wait_until_screen_settles(agent_id);
    Ok(agent_id)
}

/// 找到還活著的 LINE agent，沒有就開一個。回傳（id、是不是剛開的、狀態）
fn ensure_agent(project_path: Option<&str>) -> Result<(u64, bool, Status, bool), String> {
    let known = with_runtime(|runtime| runtime.agent_id);
    if let Some(agent_id) = known {
        if let Some((status, is_menu)) = agent_state(agent_id)? {
            return Ok((agent_id, false, status, is_menu));
        }
    }
    let agent_id = launch_agent(project_path)?;
    let (status, is_menu) = agent_state(agent_id)?.ok_or("新開的 agent 不見了")?;
    Ok((agent_id, true, status, is_menu))
}

fn screen_excerpt(agent_id: u64) -> String {
    logic::screen_excerpt(&terminal::read_output(agent_id, SCREEN_LINES).unwrap_or_default())
}

// ---- 收到訊息 ----

fn handle_command(command: Command, project_path: Option<&str>) -> Result<String, String> {
    let (agent_id, is_new, status, is_menu) = ensure_agent(project_path)?;
    match (command, is_menu) {
        (Command::Choice(n), true) => {
            terminal::send_key(agent_id, &n.to_string())?;
            std::thread::sleep(AFTER_KEY_WAIT);
            let is_still_menu = agent_state(agent_id)?.is_some_and(|(_, is_menu)| is_menu);
            Ok(if is_still_menu { logic::menu_reminder(&screen_excerpt(agent_id)) } else { format!("✅ 已選 {n}，Claude 繼續工作") })
        }
        (Command::Cancel, _) => {
            terminal::send_key(agent_id, ESC)?;
            Ok(if is_menu { "已按 Esc 關掉選單".to_string() } else { "已按 Esc（Claude 目前的工作會中斷）".to_string() })
        }
        (Command::Text(_), true) if is_new => Ok(format!(
            "新的 Claude 開好了，但畫面上有一個選單要先處理：\n\n{}\n\n請回選項數字；處理完再把剛剛的訊息傳一次。",
            screen_excerpt(agent_id)
        )),
        (Command::Text(_), true) => Ok(logic::menu_reminder(&screen_excerpt(agent_id))),
        (Command::Choice(n), false) => send_text(agent_id, &n.to_string(), status),
        (Command::Text(text), false) => send_text(agent_id, &text, status),
    }
}

/// 先收件匣模式：文字存進收件匣，等使用者在工坊派工。
/// 選單數字與「取消」是遙控 LINE agent 的按鍵，所以 agent 還活著才照舊處理；agent 不在時數字當一般文字收進去，「取消」沒有對象
fn handle_in_inbox_mode(command: Command, project_path: Option<&str>) -> Result<String, String> {
    let known = with_runtime(|runtime| runtime.agent_id);
    let is_agent_alive = known.map(agent_state).transpose()?.flatten().is_some();
    match command {
        Command::Cancel if !is_agent_alive => Ok("目前沒有進行中的 LINE agent，沒有可以取消的。".to_string()),
        Command::Choice(n) if !is_agent_alive => stash_in_inbox(&n.to_string()),
        Command::Text(text) => stash_in_inbox(&text),
        command => handle_command(command, project_path),
    }
}

fn stash_in_inbox(text: &str) -> Result<String, String> {
    let received_at_ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_millis() as u64);
    let _guard = INBOX_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let items = inbox::add(&inbox::read(), inbox::NewItem { text, received_at_ms });
    inbox::write(&items)?;
    tell_page_inbox_changed(&items);
    Ok(format!("📥 已收進工坊的收件匣（現在有 {} 則待派）。到工坊選要派給誰。", items.len()))
}

fn tell_page_inbox_changed(items: &[inbox::Item]) {
    tell_page(&format!("window.__paLine?.inboxChanged({}); return true;", inbox::to_json(items)));
}

fn send_text(agent_id: u64, text: &str, status: Status) -> Result<String, String> {
    terminal::send_to_claude(agent_id, &terminal::sanitize_input(text)?)?;
    Ok(if status == Status::Working { "📨 已交給 Claude（它正在忙，做完這輪就會處理）".to_string() } else { "📨 已交給 Claude".to_string() })
}

fn reply(access_token: &str, reply_token: &str, text: &str) {
    if let Err(e) = api::reply(api::Reply { token: access_token, reply_token, text }) {
        record_error(&format!("回覆 LINE 失敗：{e}"));
    }
}

fn valid_bind_code() -> Option<String> {
    with_runtime(|runtime| runtime.bind.as_ref().filter(|bind| bind.expires_at > Instant::now()).map(|bind| bind.code.clone()))
}

/// 記一次猜錯；滿了就作廢這組碼，使用者要重新產生。不回覆猜的人，免得告訴他碼已經換了或還剩幾次。
/// 只有一條 worker 執行緒處理訊息，所以不會有兩個人同時猜而漏算
fn record_wrong_guess() {
    let is_voided = with_runtime(|runtime| {
        let Some(bind) = runtime.bind.as_mut() else { return false };
        bind.failures += 1;
        let is_exhausted = logic::is_bind_exhausted(bind.failures);
        if is_exhausted {
            runtime.bind = None;
        }
        is_exhausted
    });
    if is_voided {
        record_error("綁定碼被猜錯太多次，已經作廢（可能有別人在亂猜）。要綁定請重新產生綁定碼");
        tell_page_changed();
    }
}

/// 圖片、影片先下載存檔，換成一行指向檔案的文字，之後跟一般文字走同一條路。
/// 不是本人傳的不下載：陌生人不能讓這台電腦去抓檔案存起來
fn text_of(message: &logic::Inbound, owner: Option<&str>, access_token: &str) -> Option<String> {
    let (kind, message_id, max_bytes) = match &message.content {
        logic::Content::Text(text) => return Some(text.clone()),
        logic::Content::Image { message_id } => (logic::MediaKind::Image, message_id, api::MAX_IMAGE_BYTES),
        logic::Content::Video { message_id } => (logic::MediaKind::Video, message_id, api::MAX_VIDEO_BYTES),
    };
    if owner != Some(message.user_id.as_str()) {
        return None;
    }
    let saved = api::download_media(api::MediaRequest { token: access_token, message_id, max_bytes })
        .and_then(|bytes| images::save(images::Media { message_id, bytes: &bytes }));
    match saved {
        Ok(path) => Some(logic::media_note(logic::MediaNote { kind, path: &path })),
        Err(e) => {
            record_error(&format!("收檔案失敗：{e}"));
            reply(access_token, &message.reply_token, &format!("⚠️ 檔案沒收到：{e}"));
            None
        }
    }
}

/// 自訂協定 pa-line：收件匣面板顯示 LINE 傳來的圖片與影片（見 images.rs）。
/// 讀檔放進 spawn_blocking，不卡住主執行緒
pub fn serve_media(request: tauri::http::Request<Vec<u8>>, responder: tauri::UriSchemeResponder) {
    tauri::async_runtime::spawn_blocking(move || {
        let range = request.headers().get("range").and_then(|value| value.to_str().ok());
        responder.respond(images::serve(images::Served { path: request.uri().path(), range }));
    });
}

pub const MEDIA_SCHEME: &str = images::MEDIA_SCHEME;

fn handle_message(message: logic::Inbound, access_token: &str) {
    let config = store::read_config();
    let Some(text) = text_of(&message, config.owner.as_deref(), access_token) else { return };
    let bind_code = valid_bind_code();
    let incoming = logic::Incoming {
        owner: config.owner.as_deref(),
        bind_code: bind_code.as_deref(),
        user_id: &message.user_id,
        text: &text,
    };
    match logic::decide(incoming) {
        Decision::Ignore => {
            if logic::is_wrong_code_guess(incoming) {
                record_wrong_guess();
            }
        }
        Decision::Bind => {
            let owner = message.user_id.clone();
            match store::update_config(|config| store::Config { owner: Some(owner), ..config }) {
                Ok(_) => {
                    with_runtime(|runtime| runtime.bind = None);
                    reply(access_token, &message.reply_token, "✅ 綁定完成！之後傳給我的訊息都會交給工坊裡的 Claude。");
                    tell_page_changed();
                }
                Err(e) => reply(access_token, &message.reply_token, &format!("⚠️ 綁定沒有存起來：{e}")),
            }
        }
        Decision::Handle(command) => {
            let routed = if config.is_inbox_mode { handle_in_inbox_mode(command, config.project_path.as_deref()) } else { handle_command(command, config.project_path.as_deref()) };
            let text = routed.unwrap_or_else(|e| {
                record_error(&e);
                format!("⚠️ 沒送成：{e}")
            });
            reply(access_token, &message.reply_token, &text);
        }
    }
}

fn handle_webhook(webhook: receiver::Webhook) {
    let secrets = match store::read_secrets() {
        Ok(Some(secrets)) => secrets,
        Ok(None) => return record_error("收到 LINE 訊息，但金鑰已經被刪掉了"),
        Err(e) => return record_error(&e),
    };
    let is_valid = logic::is_signature_valid(logic::SignatureCheck { secret: &secrets.channel_secret, body: &webhook.body, signature: &webhook.signature });
    // 簽章不對：不是 LINE 送的（有人知道網址亂打），不處理
    if !is_valid {
        return eprintln!("[line] 收到簽章不對的請求，略過");
    }
    logic::user_messages(&webhook.body).into_iter().for_each(|message| handle_message(message, &secrets.access_token));
}

fn handle_waiting(agent_id: u64, kind: &str) {
    if with_runtime(|runtime| runtime.agent_id != Some(agent_id) || runtime.host.is_none()) {
        return;
    }
    let Some(owner) = store::read_config().owner else { return };
    let Ok(Some(secrets)) = store::read_secrets() else { return };
    std::thread::sleep(MENU_RENDER_WAIT);
    let text = logic::waiting_message(logic::WaitingNotice { kind, excerpt: &screen_excerpt(agent_id) });
    if let Err(e) = api::push(api::Push { token: &secrets.access_token, to: &owner, text: &text }) {
        record_error(&format!("推播到 LINE 失敗：{e}"));
    }
}

// ---- 啟動、關閉 ----

fn stop_running() {
    let (host, receiver) = with_runtime(|runtime| {
        runtime.webhook_url = None;
        runtime.is_webhook_active = None;
        (runtime.host.take(), runtime.receiver.take())
    });
    if let Some(mut host) = host {
        let _ = host.kill();
        let _ = host.wait();
    }
    if let Some(receiver) = receiver {
        receiver.stop();
    }
}

fn start_running() -> Result<(), String> {
    if with_runtime(|runtime| runtime.host.is_some()) {
        return Ok(());
    }
    let secrets = store::read_secrets()?.ok_or("先填 LINE 的 Channel secret 與 Channel access token")?;
    if !crate::devtunnels::is_ready() {
        return Err("先登入 Dev Tunnels（LINE 要透過它把訊息送進這台電腦）".into());
    }
    let config = store::read_config();
    let port = match config.port {
        Some(port) => port,
        None => receiver::free_port()?,
    };
    let on_webhook: Arc<dyn Fn(receiver::Webhook) + Send + Sync> = Arc::new(|webhook| enqueue(Job::Webhook(webhook)));
    let receiver = receiver::start(receiver::Start { port, on_webhook })?;
    let started = tunnel::ensure(tunnel::Wanted { tunnel_id: config.tunnel_id.as_deref(), port }).and_then(|tunnel_id| {
        store::update_config(|config| store::Config { tunnel_id: Some(tunnel_id.clone()), port: Some(port), ..config })?;
        let host = tunnel::host(&tunnel_id)?;
        Ok((tunnel_id, host))
    });
    let (tunnel_id, host) = match started {
        Ok(started) => started,
        Err(e) => {
            receiver.stop();
            return Err(e);
        }
    };
    let url = logic::webhook_url(logic::WebhookAddress { tunnel_id: &tunnel_id, port, path: receiver::WEBHOOK_PATH });
    // 網址設不進 LINE、或查不到後台狀態都不擋啟動：通道已經通了，設定面板會顯示原因
    let webhook_error = url
        .as_deref()
        .ok_or_else(|| format!("看不懂通道 id：{tunnel_id}"))
        .and_then(|endpoint| api::set_webhook(api::WebhookSetting { token: &secrets.access_token, endpoint }))
        .err();
    let is_active = api::is_webhook_active(&secrets.access_token).ok();
    let bot = api::bot_info(&secrets.access_token).ok();
    with_runtime(|runtime| {
        runtime.host = Some(host);
        runtime.receiver = Some(receiver);
        runtime.webhook_url = url;
        runtime.is_webhook_active = is_active;
        runtime.bot_name = bot.as_ref().map(|bot| bot.name.clone());
        runtime.bot_basic_id = bot.map(|bot| bot.basic_id);
        runtime.error = webhook_error.map(|e| format!("webhook 網址沒設進 LINE：{e}"));
    });
    Ok(())
}

fn switch(is_on: bool) -> Result<(), String> {
    let _switching = SWITCHING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    if !is_on {
        stop_running();
        return Ok(());
    }
    let result = start_running();
    if let Err(e) = &result {
        record_error(e);
    }
    result
}

/// 啟動時：上次是開著的就接上（在背景執行緒呼叫）。
/// 開機時網路常常還沒好，失敗就等一下再試；睡眠等待，不是輪詢，次數用完才放棄
pub fn start_if_enabled(app: AppHandle) {
    let _ = APP.set(app);
    if store::read_config().is_enabled {
        start_with_retry(0);
    }
}

fn start_with_retry(attempt: usize) {
    let result = switch(true);
    tell_page_changed();
    let Err(error) = result else { return };
    let Some(wait_secs) = logic::start_retry_delay_secs(attempt) else {
        return record_error(&format!("{error}（開機後自動重試 {attempt} 次都失敗；請到設定把 LINE 遙控關掉再打開）"));
    };
    std::thread::sleep(Duration::from_secs(wait_secs));
    // 等的時候使用者關掉了、或已經手動打開成功，就不再重試
    let is_still_wanted = store::read_config().is_enabled && with_runtime(|runtime| runtime.host.is_none());
    if is_still_wanted {
        start_with_retry(attempt + 1);
    }
}

/// 工坊結束時：結束 devtunnel host（通道本身留著，下次網址一樣）
pub fn shutdown() {
    stop_running();
}

// ---- tauri 指令（設定面板、line.js）----

fn is_host_alive() -> bool {
    with_runtime(|runtime| runtime.host.as_mut().is_some_and(|host| matches!(host.try_wait(), Ok(None))))
}

fn status() -> Value {
    let config = store::read_config();
    let (has_channel_secret, has_access_token) = store::secrets_presence();
    let has_secrets = has_channel_secret && has_access_token;
    let is_alive = is_host_alive();
    with_runtime(|runtime| {
        let is_running = runtime.host.is_some();
        let bind = runtime.bind.as_ref().filter(|bind| bind.expires_at > Instant::now());
        json!({
            "hasSecrets": has_secrets,
            "hasChannelSecret": has_channel_secret,
            "hasAccessToken": has_access_token,
            "isEnabled": config.is_enabled,
            "isRunning": is_running,
            // devtunnel host 自己結束了（網路斷太久、帳號登出）：要關掉再打開
            "isTunnelLost": is_running && !is_alive,
            "webhookUrl": runtime.webhook_url,
            "isWebhookActive": runtime.is_webhook_active,
            "botName": runtime.bot_name,
            "botBasicId": runtime.bot_basic_id,
            "error": runtime.error,
            "isBound": config.owner.is_some(),
            "bindCode": bind.map(|bind| bind.code.clone()),
            "bindSecondsLeft": bind.map(|bind| bind.expires_at.saturating_duration_since(Instant::now()).as_secs()),
            "projectPath": config.project_path,
            "isInboxMode": config.is_inbox_mode,
            "agentId": runtime.agent_id,
        })
    })
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn line_status() -> Result<Value, String> {
    blocking(status).await
}

/// 存金鑰前先用 token 問一次 bot 資料，確認貼對了
#[tauri::command]
pub async fn line_save_secrets(channel_secret: String, access_token: String) -> Result<Value, String> {
    blocking(move || {
        let channel_secret = channel_secret.trim().to_owned();
        let access_token = access_token.trim().to_owned();
        if channel_secret.is_empty() || access_token.is_empty() {
            return Err("Channel secret 與 Channel access token 都要填".to_string());
        }
        let bot = api::bot_info(&access_token)?;
        store::write_secrets(&store::Secrets { channel_secret, access_token })?;
        with_runtime(|runtime| {
            runtime.bot_name = Some(bot.name.clone());
            runtime.bot_basic_id = Some(bot.basic_id.clone());
        });
        Ok(json!({ "botName": bot.name, "botBasicId": bot.basic_id }))
    })
    .await?
}

/// 刪金鑰：一併關掉、解除綁定（換一個 bot 時用）
#[tauri::command]
pub async fn line_clear_secrets() -> Result<(), String> {
    blocking(|| {
        switch(false)?;
        store::delete_secrets()?;
        store::update_config(|config| store::Config { is_enabled: false, owner: None, ..config })?;
        with_runtime(|runtime| {
            runtime.bot_name = None;
            runtime.bot_basic_id = None;
            runtime.error = None;
        });
        Ok(())
    })
    .await?
}

fn set_enabled(is_enabled: bool) -> Result<Value, String> {
    store::update_config(|config| store::Config { is_enabled, ..config })?;
    with_runtime(|runtime| runtime.error = None);
    switch(is_enabled)?;
    Ok(status())
}

#[tauri::command]
pub async fn line_set_enabled(app: AppHandle, is_enabled: bool) -> Result<Value, String> {
    let _ = APP.set(app);
    blocking(move || set_enabled(is_enabled)).await?
}

fn set_project(project_path: Option<String>) -> Result<(), String> {
    let project_path = project_path.map(|path| path.trim().to_owned()).filter(|path| !path.is_empty());
    if let Some(path) = &project_path {
        if !Path::new(path).is_dir() {
            return Err(format!("找不到資料夾：{path}"));
        }
    }
    store::update_config(|config| store::Config { project_path, ..config }).map(|_| ())
}

#[tauri::command]
pub async fn line_set_project(project_path: Option<String>) -> Result<(), String> {
    blocking(move || set_project(project_path)).await?
}

#[tauri::command]
pub async fn line_set_inbox_mode(is_inbox_mode: bool) -> Result<(), String> {
    blocking(move || store::update_config(|config| store::Config { is_inbox_mode, ..config }).map(|_| ())).await?
}

/// 收件匣目前的訊息（頁面啟動時問一次；之後有新的由 Rust 推 inboxChanged）
#[tauri::command]
pub async fn line_inbox() -> Result<Value, String> {
    blocking(|| inbox::to_json(&inbox::read())).await
}

/// 派出去（或不要了）之後把那則從收件匣拿掉；回傳剩下的
#[tauri::command]
pub async fn line_inbox_remove(item_id: u64) -> Result<Value, String> {
    blocking(move || {
        let _guard = INBOX_LOCK.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let items = inbox::remove(&inbox::read(), item_id);
        inbox::write(&items)?;
        Ok(inbox::to_json(&items))
    })
    .await?
}

/// 產生新的綁定碼（10 分鐘內有效）；已經綁定的人會被換掉
fn bind_start() -> Result<String, String> {
    let mut random = [0u8; 4];
    getrandom::fill(&mut random).map_err(|e| format!("產生不了綁定碼：{e}"))?;
    let code = logic::bind_code_from(random);
    store::update_config(|config| store::Config { owner: None, ..config })?;
    with_runtime(|runtime| {
        runtime.bind = Some(Bind { code: code.clone(), expires_at: Instant::now() + BIND_CODE_TTL, failures: 0 });
        // 上一組碼作廢的提示不用再留著
        runtime.error = None;
    });
    Ok(code)
}

#[tauri::command]
pub async fn line_bind_start() -> Result<String, String> {
    blocking(bind_start).await?
}

#[tauri::command]
pub async fn line_unbind() -> Result<(), String> {
    blocking(|| {
        with_runtime(|runtime| runtime.bind = None);
        store::update_config(|config| store::Config { owner: None, ..config }).map(|_| ())
    })
    .await?
}

/// 頁面偵測到 LINE agent 停下來在等人（line.js）；只排進佇列，馬上回
#[tauri::command]
pub fn line_agent_waiting(agent_id: u64, kind: String) {
    enqueue(Job::Waiting { agent_id, kind });
}

// ---- 引導設定：左邊一個 Claude、右邊內建瀏覽器，由 Claude 帶使用者把 LINE 設定好 ----
//
// 引導對話開在一個新的對話資料夾，資料夾裡放：
// - CLAUDE.md（guide.md）：步驟與規則（金鑰不能出現在對話裡）
// - .claude/settings.json：放行內建瀏覽器與 line_setup_* 工具，不必每一步都按允許
// line_setup_* 由 pixel-agents-mcp 經瀏覽器控制埠送來（browser.rs 轉交），只接受工作資料夾是引導資料夾的 session

const GUIDE_INSTRUCTIONS: &str = include_str!("guide.md");
const MCP_TOOL_PREFIX: &str = "mcp__plugin_pixel-agents-app_pixel-agents__";
const GUIDE_TOOLS: [&str; 23] = [
    "browser_list",
    "browser_open",
    "browser_read",
    "browser_click",
    "browser_type",
    "browser_back",
    "browser_tabs",
    "browser_new_tab",
    "browser_do",
    "browser_find",
    "browser_extract",
    "browser_wait",
    "browser_show",
    "browser_downloads",
    "list_projects",
    "line_setup_status",
    "line_setup_capture_secret",
    "line_setup_capture_token",
    "line_setup_devtunnel_login",
    "line_setup_devtunnel_wait",
    "line_setup_set_project",
    "line_setup_enable",
    "line_setup_bind_code",
];

fn guide_settings() -> Value {
    let allow: Vec<String> = GUIDE_TOOLS.iter().map(|tool| format!("{MCP_TOOL_PREFIX}{tool}")).collect();
    json!({ "permissions": { "allow": allow } })
}

fn prepare_guide(name: String) -> Result<String, String> {
    let path = crate::create_chat_folder(name)?;
    let folder = Path::new(&path);
    std::fs::write(folder.join("CLAUDE.md"), GUIDE_INSTRUCTIONS).map_err(|e| format!("寫不了引導說明：{e}"))?;
    let settings_dir = folder.join(".claude");
    std::fs::create_dir_all(&settings_dir).map_err(|e| format!("寫不了引導設定：{e}"))?;
    let settings = serde_json::to_string_pretty(&guide_settings()).map_err(|e| e.to_string())?;
    std::fs::write(settings_dir.join("settings.json"), settings).map_err(|e| format!("寫不了引導設定：{e}"))?;
    with_runtime(|runtime| runtime.guide_path = Some(path.clone()));
    Ok(path)
}

/// 「讓 Claude 帶我設定」：建引導資料夾，回傳路徑（頁面在那裡開一個新對話）
#[tauri::command]
pub async fn line_guide_prepare(app: AppHandle, name: String) -> Result<String, String> {
    let _ = APP.set(app);
    blocking(move || prepare_guide(name)).await?
}

fn is_guide_caller(args: &Value) -> bool {
    let cwd = args.get("__session_cwd").and_then(Value::as_str).unwrap_or_default();
    with_runtime(|runtime| runtime.guide_path.clone()).is_some_and(|guide| logic::is_same_folder(logic::FolderPair { left: cwd, right: &guide }))
}

fn capture_secret(app: &AppHandle, args: &Value) -> Result<String, String> {
    let secret = logic::pick_channel_secret(&crate::browser::key_candidates(app, args)?)?;
    store::write_channel_secret(&secret)?;
    Ok("已存好 Channel secret（存在系統認證管理員，內容不會顯示）。".to_string())
}

fn capture_token(app: &AppHandle, args: &Value) -> Result<String, String> {
    let token = logic::pick_access_token(&crate::browser::key_candidates(app, args)?)?;
    // 先用它問一次 bot 資料，確認是有效的 token 才存
    let bot = api::bot_info(&token)?;
    store::write_access_token(&token)?;
    with_runtime(|runtime| {
        runtime.bot_name = Some(bot.name.clone());
        runtime.bot_basic_id = Some(bot.basic_id.clone());
    });
    Ok(format!("已存好 Channel access token，bot 是「{}」（{}）。", bot.name, bot.basic_id))
}

fn devtunnel_login() -> Result<String, String> {
    if crate::devtunnels::is_ready() {
        return Ok("Dev Tunnels 已登入，這一步可以跳過。".to_string());
    }
    let login = tauri::async_runtime::block_on(crate::devtunnels::devtunnel_login_start())?;
    Ok(format!(
        "請用 browser_open 開 {}，輸入代碼 {} 按 Continue，再請使用者完成 GitHub 授權；接著呼叫 line_setup_devtunnel_wait。",
        login.get("url").and_then(Value::as_str).unwrap_or_default(),
        login.get("code").and_then(Value::as_str).unwrap_or_default()
    ))
}

/// MCP 等回應最多 45 秒，這裡最多等 40 秒就先回來；devtunnel 的登入程序在背景繼續等使用者
const LOGIN_POLL: Duration = Duration::from_secs(2);
const LOGIN_POLLS: u32 = 20;

fn wait_devtunnel_login() -> String {
    let is_done = (0..LOGIN_POLLS).any(|_| {
        std::thread::sleep(LOGIN_POLL);
        crate::devtunnels::is_ready()
    });
    if is_done {
        "Dev Tunnels 已登入。".to_string()
    } else {
        "還沒登入完成：確認使用者在 GitHub 頁面按了授權，再呼叫一次 line_setup_devtunnel_wait（代碼約 15 分鐘後過期，過期就重新 line_setup_devtunnel_login）。".to_string()
    }
}

/// 即時問 LINE 後台的「Use webhook」開了沒。只有引導工具會呼叫（使用者操作完才查，不輪詢）：
/// 啟動時查的值會過期，使用者是在啟用之後才去開開關的
fn refresh_webhook_active() {
    let Ok(Some(secrets)) = store::read_secrets() else { return };
    if !with_runtime(|runtime| runtime.host.is_some()) {
        return;
    }
    match api::is_webhook_active(&secrets.access_token) {
        Ok(is_active) => with_runtime(|runtime| runtime.is_webhook_active = Some(is_active)),
        Err(e) => record_error(&format!("查不到 LINE 後台的 Webhook 狀態：{e}")),
    }
}

fn enable_for_guide() -> Result<String, String> {
    set_enabled(true)?;
    refresh_webhook_active();
    let status = status();
    let note = match status.get("isWebhookActive").and_then(Value::as_bool) {
        Some(false) => "\n注意：LINE 後台的 Webhook 還沒打開，要到官方帳號管理後台 → 設定 → 回應設定把「Webhook」打開，再呼叫一次 line_setup_enable。",
        _ => "",
    };
    Ok(format!("LINE 遙控已啟用。{note}\n{}", serde_json::to_string_pretty(&status).unwrap_or_default()))
}

fn bind_code_for_guide() -> Result<String, String> {
    let code = bind_start()?;
    let friend = with_runtime(|runtime| runtime.bot_basic_id.clone())
        .filter(|id| !id.is_empty())
        .map(|id| format!("https://line.me/R/ti/p/{}", id.replace('@', "%40")))
        .unwrap_or_else(|| "（不知道 bot 的 ID，請使用者在 LINE 搜尋 bot 名字加好友）".to_string());
    Ok(format!("綁定碼：{code}（10 分鐘內有效）\n加好友網址：{friend}\n請使用者加好友後把綁定碼傳給 bot，再用 line_setup_status 等 isBound 變成 true。"))
}

/// pixel-agents-mcp 的 line_setup_* 工具（瀏覽器控制埠轉來的，在一般執行緒上）
pub fn handle_control(app: &AppHandle, op: &str, args: &Value) -> Result<String, String> {
    if !is_guide_caller(args) {
        return Err("line_setup_* 只能在工坊「設定 → LINE 遙控 → 讓 Claude 帶我設定」開的引導對話裡用".to_string());
    }
    let _ = APP.set(app.clone());
    let result = match op {
        "line_setup_status" => {
            refresh_webhook_active();
            Ok(serde_json::to_string_pretty(&status()).unwrap_or_default())
        }
        "line_setup_capture_secret" => capture_secret(app, args),
        "line_setup_capture_token" => capture_token(app, args),
        "line_setup_devtunnel_login" => devtunnel_login(),
        "line_setup_devtunnel_wait" => Ok(wait_devtunnel_login()),
        "line_setup_set_project" => {
            let path = args.get("path").and_then(Value::as_str).ok_or("缺少 path")?;
            set_project(Some(path.to_owned())).map(|()| format!("LINE 專用 Claude 的資料夾設成 {path}"))
        }
        "line_setup_enable" => enable_for_guide(),
        "line_setup_bind_code" => bind_code_for_guide(),
        _ => Err(format!("不認得的動作：{op}")),
    };
    // 設定視窗開著的話跟著更新
    if result.is_ok() && op != "line_setup_status" {
        tell_page_changed();
    }
    result
}

/// 推一則文字給綁定的本人（手機通知 phone_push.rs 用）。還沒存金鑰或還沒綁定本人就回說明
pub(crate) fn push_to_owner(text: &str) -> Result<(), String> {
    let secrets = store::read_secrets()?.ok_or("還沒設定 LINE 遙控的金鑰")?;
    let owner = store::read_config().owner.ok_or("還沒綁定 LINE（到「LINE 遙控」綁定本人）")?;
    api::push(api::Push { token: &secrets.access_token, to: &owner, text })
}

/// LINE 能不能用來推通知：有金鑰、也綁定了本人
pub(crate) fn can_push() -> bool {
    store::secrets_presence() == (true, true) && store::read_config().owner.is_some()
}
