//! 手機通知：agent 做完一輪、或停下來等你回答／核准時，推到手機（LINE 與 ntfy 兩個管道，可同時開）。
//! 頁面（phone-push.js）偵測到事件、合併短時間內的幾則後呼叫 phone_push_send；這裡決定要不要推（開關、人在不在電腦前）並送出。
//! 設定存在小程式資料夾的 phone-push.json。ntfy 的主題名稱就是密碼，預設自動產生一組猜不到的。

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{path::PathBuf, time::Duration};

const CONFIG_FILE: &str = "phone-push.json";
const NTFY_URL: &str = "https://ntfy.sh/";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
const TOPIC_MAX_LENGTH: usize = 64;
const TOPIC_RANDOM_BYTES: usize = 10;
/// 這段時間內有鍵盤滑鼠操作，就當作人在電腦前（跟著設定「電腦前有操作就不推」才用）
const ACTIVE_WITHIN_SECS: u64 = 120;
const NOTIFY_TITLE: &str = "工坊";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Config {
    pub is_line_on: bool,
    pub is_ntfy_on: bool,
    pub ntfy_topic: String,
    pub on_done: bool,
    pub on_waiting: bool,
    pub skip_when_active: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self { is_line_on: false, is_ntfy_on: false, ntfy_topic: String::new(), on_done: true, on_waiting: true, skip_when_active: true }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Done,
    Question,
    Permission,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Item {
    pub name: String,
    pub kind: Kind,
    /// 具體內容：做完 → 回覆開頭；問問題、等核准 → 問題文字或要執行的工具。讀不到就沒有（頁面 phone-push.js 從對話紀錄讀）
    #[serde(default)]
    pub detail: Option<String>,
}

/// ntfy 的主題只收英數、底線、減號（網址的一部分）
fn is_valid_topic(topic: &str) -> bool {
    !topic.is_empty() && topic.len() <= TOPIC_MAX_LENGTH && topic.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn is_wanted(kind: Kind, config: &Config) -> bool {
    match kind {
        Kind::Done => config.on_done,
        Kind::Question | Kind::Permission => config.on_waiting,
    }
}

/// 推播裡每則內容最多這麼多字：手機通知只露前面幾行，太長沒意義
const DETAIL_MAX_CHARS: usize = 80;

/// 內容壓成一行並截短（純計算）；空白的回 None
fn clipped_detail(detail: &str) -> Option<String> {
    let one_line = detail.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.is_empty() {
        return None;
    }
    let clipped: String = one_line.chars().take(DETAIL_MAX_CHARS).collect();
    Some(if one_line.chars().count() > DETAIL_MAX_CHARS { format!("{clipped}…") } else { clipped })
}

fn line_of(Item { name, kind, detail }: &Item) -> String {
    let what = match kind {
        Kind::Done => "做完了",
        Kind::Question => "在問你問題",
        Kind::Permission => "在等你核准權限",
    };
    match detail.as_deref().and_then(clipped_detail) {
        Some(detail) => format!("• {name} {what}：{detail}"),
        None => format!("• {name} {what}"),
    }
}

/// 同一個 agent 同時有「做完」和「在等你」時只留「在等你」（那才是它現在需要你的事）；依設定濾掉不要的種類。
/// 回 None 代表沒有要推的
fn message_of(items: &[Item], config: &Config) -> Option<String> {
    let wanted: Vec<&Item> = items.iter().filter(|item| is_wanted(item.kind, config)).collect();
    let is_superseded = |item: &Item| item.kind == Kind::Done && wanted.iter().any(|other| other.name == item.name && other.kind != Kind::Done);
    let lines: Vec<String> = wanted.iter().copied().filter(|item| !is_superseded(item)).map(line_of).collect();
    (!lines.is_empty()).then(|| lines.join("\n"))
}

fn config_path() -> Option<PathBuf> {
    Some(crate::mcp_bridge::app_dir()?.join(CONFIG_FILE))
}

fn read_config() -> Config {
    config_path().and_then(|path| std::fs::read_to_string(path).ok()).and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
}

fn write_config(config: &Config) -> Result<(), String> {
    let path = config_path().ok_or("找不到小程式資料夾")?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("建不了小程式資料夾：{e}"))?;
    }
    let temp = path.with_extension("json.tmp");
    std::fs::write(&temp, serde_json::to_string_pretty(config).map_err(|e| e.to_string())?).map_err(|e| format!("存不了手機通知設定：{e}"))?;
    std::fs::rename(&temp, &path).map_err(|e| format!("存不了手機通知設定：{e}"))
}

fn random_topic() -> Result<String, String> {
    let mut random = [0u8; TOPIC_RANDOM_BYTES];
    getrandom::fill(&mut random).map_err(|e| format!("產生不了主題名稱：{e}"))?;
    let hex: String = random.iter().map(|byte| format!("{byte:02x}")).collect();
    Ok(format!("pixel-agents-{hex}"))
}

/// 距離上次鍵盤滑鼠操作幾秒；系統問不到（非 Windows）回 None
#[cfg(windows)]
fn seconds_since_input() -> Option<u64> {
    use windows::Win32::{System::SystemInformation::GetTickCount, UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO}};
    let mut info = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    // SAFETY: info 是區域變數，cbSize 已填好
    unsafe { GetLastInputInfo(&mut info) }.as_bool().then(|| {
        // GetTickCount 約 49 天會繞回 0，用 wrapping_sub 算差距
        let elapsed_ms = unsafe { GetTickCount() }.wrapping_sub(info.dwTime);
        u64::from(elapsed_ms) / 1000
    })
}

#[cfg(not(windows))]
fn seconds_since_input() -> Option<u64> {
    None
}

fn is_user_at_computer() -> bool {
    seconds_since_input().is_some_and(|seconds| seconds < ACTIVE_WITHIN_SECS)
}

fn send_ntfy(topic: &str, message: &str) -> Result<(), String> {
    let tls = ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).build();
    let agent: ureq::Agent = ureq::Agent::config_builder().tls_config(tls).timeout_global(Some(REQUEST_TIMEOUT)).build().into();
    // 用 JSON 發佈：標題與內文有中文，放在 HTTP 標頭會被擋
    let body = json!({ "topic": topic, "title": NOTIFY_TITLE, "message": message }).to_string();
    agent.post(NTFY_URL).header("Content-Type", "application/json").send(body).map(|_| ()).map_err(|e| format!("ntfy 沒送出去：{e}"))
}

/// 照設定送到每個開著的管道；每個管道各自回結果，一個失敗不影響另一個
fn deliver(message: &str, config: &Config) -> Vec<String> {
    let line = config.is_line_on.then(|| ("LINE", crate::line::push_to_owner(&format!("{NOTIFY_TITLE}\n{message}"))));
    let ntfy = config.is_ntfy_on.then(|| ("ntfy", if is_valid_topic(&config.ntfy_topic) { send_ntfy(&config.ntfy_topic, message) } else { Err("ntfy 主題名稱不對".into()) }));
    [line, ntfy].into_iter().flatten().filter_map(|(channel, result)| result.err().map(|error| format!("{channel}：{error}"))).collect()
}

/// 手機訂閱用的網址（純計算）：手機打開它就是這個主題
fn subscribe_url(topic: &str) -> String {
    format!("{NTFY_URL}{topic}")
}

/// ntfy 開著而且主題有效時的訂閱網址（純計算）
fn ready_url(config: &Config) -> Option<String> {
    (config.is_ntfy_on && is_valid_topic(&config.ntfy_topic)).then(|| subscribe_url(&config.ntfy_topic))
}

// App 裡顯示的訂閱名稱
const APP_DISPLAY_NAME: &str = "工坊";

/// 網址的查詢參數：英數與 -_.~ 以外的位元組都編成 %XX（純計算）
fn percent_encode(text: &str) -> String {
    text.bytes().map(|byte| if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) { (byte as char).to_string() } else { format!("%{byte:02X}") }).collect()
}

/// 一點就訂閱的連結（純計算）：在手機的瀏覽器點它，ntfy App 會直接訂閱這個主題（Android 官方支援；iPhone 未確認）。
/// 手機連線的網頁用；QR Code 不用它（相機多半不認這種連結）
fn app_link(topic: &str) -> String {
    format!("ntfy://ntfy.sh/{topic}?display={}", percent_encode(APP_DISPLAY_NAME))
}

// 訂閱助手頁（repo 的 docs/ntfy.html，GitHub Pages）：主題放在 # 後面，瀏覽器不會送給 GitHub
const HELPER_PAGE: &str = "https://chechehuang.github.io/pixel-agents-app/ntfy.html";

/// QR Code 的內容（純計算）：手機相機只肯打開 https 網址（ntfy:// 的 App 連結、純文字都會說「不支援」），
/// 所以先開訂閱助手頁，在那頁的瀏覽器裡按「在 ntfy App 訂閱」就會交給 App
fn helper_url(topic: &str) -> String {
    format!("{HELPER_PAGE}#{topic}")
}

/// 設定視窗要的：設定、LINE 能不能用、ntfy 的訂閱網址與它的 QR Code（手機掃了直接打開主題）
#[tauri::command]
pub async fn phone_push_config() -> Result<Value, String> {
    let config = read_config();
    let url = ready_url(&config);
    let link = url.as_ref().map(|_| app_link(&config.ntfy_topic));
    let qr = url.as_ref().map(|_| crate::lan::qr_svg(&helper_url(&config.ntfy_topic))).transpose()?;
    Ok(json!({ "config": config, "isLineReady": crate::line::can_push(), "subscribeUrl": url, "appLink": link, "subscribeQr": qr }))
}

/// 手機連線的網頁要的：ntfy 開了沒、主題、訂閱網址
pub(crate) fn ntfy_status() -> Value {
    let config = read_config();
    let url = ready_url(&config);
    let link = url.as_ref().map(|_| app_link(&config.ntfy_topic));
    json!({ "isOn": url.is_some(), "topic": if url.is_some() { config.ntfy_topic.as_str() } else { "" }, "url": url, "appLink": link })
}

/// 手機連線的網頁按「開啟通知」：打開 ntfy，還沒有有效的主題就產生一組；其他設定不動
pub(crate) fn enable_ntfy() -> Result<Value, String> {
    let config = read_config();
    let ntfy_topic = if is_valid_topic(&config.ntfy_topic) { config.ntfy_topic.clone() } else { random_topic()? };
    write_config(&Config { is_ntfy_on: true, ntfy_topic, ..config })?;
    Ok(ntfy_status())
}

/// 傳一則測試通知（設定視窗與手機連線的網頁都用）：不看開關種類、也不管人在不在電腦前；回傳失敗的說明
pub(crate) fn send_test() -> Vec<String> {
    let config = read_config();
    if !config.is_line_on && !config.is_ntfy_on {
        return vec!["還沒開任何管道".to_string()];
    }
    deliver("• 這是一則測試通知", &config)
}

#[tauri::command]
pub async fn phone_push_save(config: Config) -> Result<Config, String> {
    // 開 ntfy 但還沒有主題：自動產生一組猜不到的；使用者自己改的要符合格式
    let ntfy_topic = if config.ntfy_topic.trim().is_empty() && config.is_ntfy_on { random_topic()? } else { config.ntfy_topic.trim().to_string() };
    if !ntfy_topic.is_empty() && !is_valid_topic(&ntfy_topic) {
        return Err("ntfy 主題名稱只能用英文、數字、底線和減號（最多 64 字）".into());
    }
    let saved = Config { ntfy_topic, ..config };
    write_config(&saved)?;
    Ok(saved)
}

/// 頁面合併好的一批事件。回送失敗的說明（空陣列＝沒事或不需要送）
#[tauri::command]
pub async fn phone_push_send(items: Vec<Item>) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let config = read_config();
        if config.skip_when_active && is_user_at_computer() {
            return Vec::new();
        }
        message_of(&items, &config).map_or_else(Vec::new, |message| deliver(&message, &config))
    })
    .await
    .map_err(|e| e.to_string())
}

/// 設定視窗的「傳測試通知」：不看開關種類、也不管人在不在電腦前
#[tauri::command]
pub async fn phone_push_test() -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(send_test).await.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_link_subscribes_with_an_encoded_display_name() {
        assert_eq!(app_link("pa_abc"), "ntfy://ntfy.sh/pa_abc?display=%E5%B7%A5%E5%9D%8A");
        assert_eq!(percent_encode("a b-c"), "a%20b-c");
    }

    #[test]
    fn helper_url_keeps_the_topic_after_the_hash() {
        assert_eq!(helper_url("pa_abc"), "https://chechehuang.github.io/pixel-agents-app/ntfy.html#pa_abc");
    }

    #[test]
    fn subscribe_url_only_when_ntfy_is_on_with_a_valid_topic() {
        let on = Config { is_ntfy_on: true, ntfy_topic: "pa_abc123".to_string(), ..Config::default() };
        assert_eq!(ready_url(&on).as_deref(), Some("https://ntfy.sh/pa_abc123"));
        assert_eq!(ready_url(&Config { is_ntfy_on: false, ..on.clone() }), None);
        assert_eq!(ready_url(&Config { ntfy_topic: "壞 名字".to_string(), ..on }), None);
    }

    fn item(name: &str, kind: Kind) -> Item {
        Item { name: name.to_string(), kind, detail: None }
    }

    #[test]
    fn detail_is_appended_on_one_line_and_clipped() {
        let with = |detail: &str| Item { detail: Some(detail.to_string()), ..item("甲", Kind::Done) };
        assert_eq!(line_of(&with("改好了
共 3 個檔案")), "• 甲 做完了：改好了 共 3 個檔案");
        // 空白內容等於沒有
        assert_eq!(line_of(&with("  
 ")), "• 甲 做完了");
        let long = "字".repeat(DETAIL_MAX_CHARS + 5);
        assert_eq!(line_of(&with(&long)), format!("• 甲 做完了：{}…", "字".repeat(DETAIL_MAX_CHARS)));
    }

    #[test]
    fn topic_accepts_url_safe_names_only() {
        assert!(is_valid_topic("pixel-agents_01"));
        for bad in ["", "有中文", "a b", "a/b", &"x".repeat(65)] {
            assert!(!is_valid_topic(bad), "{bad}");
        }
    }

    #[test]
    fn message_lists_each_agent_once() {
        let items = [item("甲", Kind::Done), item("乙", Kind::Question)];
        assert_eq!(message_of(&items, &Config::default()), Some("• 甲 做完了\n• 乙 在問你問題".to_string()));
    }

    #[test]
    fn waiting_replaces_done_for_the_same_agent() {
        let items = [item("甲", Kind::Done), item("甲", Kind::Permission)];
        assert_eq!(message_of(&items, &Config::default()), Some("• 甲 在等你核准權限".to_string()));
    }

    #[test]
    fn respects_which_kinds_are_wanted() {
        let items = [item("甲", Kind::Done), item("乙", Kind::Question)];
        let only_done = Config { on_waiting: false, ..Config::default() };
        assert_eq!(message_of(&items, &only_done), Some("• 甲 做完了".to_string()));
        let nothing = Config { on_done: false, on_waiting: false, ..Config::default() };
        assert_eq!(message_of(&items, &nothing), None);
        assert_eq!(message_of(&[], &Config::default()), None);
    }

    #[test]
    fn done_is_kept_when_waiting_is_turned_off() {
        let items = [item("甲", Kind::Done), item("甲", Kind::Question)];
        let only_done = Config { on_waiting: false, ..Config::default() };
        assert_eq!(message_of(&items, &only_done), Some("• 甲 做完了".to_string()));
    }

    #[test]
    fn missing_fields_in_the_file_fall_back_to_defaults() {
        let config: Config = serde_json::from_str(r#"{"isNtfyOn":true}"#).unwrap();
        assert!(config.is_ntfy_on && config.on_done && config.on_waiting && config.skip_when_active && !config.is_line_on);
    }
}
