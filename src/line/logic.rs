//! LINE 遙控的純計算：驗簽章、拆 webhook 事件、判斷一則訊息要怎麼處理、組回覆文字。
//! 這裡不碰網路、檔案、時間，全部可以直接測。

use hmac::{Hmac, Mac};
use serde_json::Value;
use sha2::Sha256;

/// 綁定碼幾位數
pub const BIND_CODE_DIGITS: usize = 6;
/// 推到 LINE 的終端機畫面最多幾行、幾個字（LINE 一則文字上限 5000 字，留空間給說明）
const EXCERPT_LINES: usize = 30;
const EXCERPT_CHARS: usize = 1500;
/// 選項最多到 9：Claude Code 的選單按數字鍵就是選第幾個
const MAX_CHOICE: u8 = 9;
const CANCEL_WORDS: [&str; 4] = ["取消", "esc", "Esc", "ESC"];

/// webhook 裡一則使用者傳來的訊息
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Inbound {
    pub user_id: String,
    pub content: Content,
    pub reply_token: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    Text(String),
    /// 圖片、影片本身不在 webhook 裡，要拿訊息 id 另外向 LINE 下載
    Image { message_id: String },
    Video { message_id: String },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    Image,
    Video,
}

/// 使用者傳來的文字代表什麼
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// 單一數字：選單上的第幾個選項
    Choice(u8),
    /// 「取消」：按 Esc（選單是關掉，工作中是中斷）
    Cancel,
    /// 其他文字：交給 Claude
    Text(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    /// 不是本人、或還沒綁定時傳錯碼：不處理也不回
    Ignore,
    /// 還沒綁定、傳對了綁定碼：記住這個人
    Bind,
    Handle(Command),
}

/// LINE 用 Channel secret 對整段 body 算 HMAC-SHA256，base64 後放在 X-Line-Signature
pub fn is_signature_valid(SignatureCheck { secret, body, signature }: SignatureCheck) -> bool {
    use base64::Engine;
    let Ok(expected) = base64::engine::general_purpose::STANDARD.decode(signature.trim()) else {
        return false;
    };
    let Ok(mut mac) = Hmac::<Sha256>::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(body);
    // verify_slice 是固定時間比對，不會因為比對時間洩漏簽章
    mac.verify_slice(&expected).is_ok()
}

pub struct SignatureCheck<'a> {
    pub secret: &'a str,
    pub body: &'a [u8],
    pub signature: &'a str,
}

/// 只留「使用者一對一傳來的文字與圖片訊息」；群組、貼圖、語音、加好友等事件都略過
pub fn user_messages(body: &[u8]) -> Vec<Inbound> {
    let Ok(parsed) = serde_json::from_slice::<Value>(body) else {
        return Vec::new();
    };
    let str_at = |value: &Value, pointer: &str| value.pointer(pointer).and_then(Value::as_str).map(str::to_owned);
    let content_of = |event: &Value| match str_at(event, "/message/type")?.as_str() {
        "text" => str_at(event, "/message/text").map(Content::Text),
        // id 之後會拿來組網址與檔名，只收純數字（LINE 的訊息 id 就是數字）
        "image" => str_at(event, "/message/id").filter(|id| is_message_id(id)).map(|message_id| Content::Image { message_id }),
        "video" => str_at(event, "/message/id").filter(|id| is_message_id(id)).map(|message_id| Content::Video { message_id }),
        _ => None,
    };
    parsed
        .get("events")
        .and_then(Value::as_array)
        .map(|events| {
            events
                .iter()
                .filter(|event| str_at(event, "/type").as_deref() == Some("message"))
                .filter(|event| str_at(event, "/source/type").as_deref() == Some("user"))
                .filter_map(|event| {
                    Some(Inbound {
                        user_id: str_at(event, "/source/userId")?,
                        content: content_of(event)?,
                        reply_token: str_at(event, "/replyToken")?,
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

fn is_message_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 32 && id.chars().all(|c| c.is_ascii_digit())
}

/// 圖片或影片存好後，交給 agent（或收進收件匣）的那一行字；收件匣面板（inbox.js）靠開頭的標記認出要顯示圖片還是影片
pub fn media_note(MediaNote { kind, path }: MediaNote) -> String {
    let label = match kind {
        MediaKind::Image => "圖片",
        MediaKind::Video => "影片",
    };
    format!("[LINE {label}] {path}")
}

pub struct MediaNote<'a> {
    pub kind: MediaKind,
    pub path: &'a str,
}

/// 看檔案開頭的幾個位元組決定副檔名（圖片多半是 jpeg，但使用者可能傳 png／gif／webp；影片是 mp4）
pub fn media_extension(bytes: &[u8]) -> &'static str {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => "png",
        [b'G', b'I', b'F', b'8', ..] => "gif",
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => "webp",
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => "mp4",
        _ => "jpg",
    }
}

pub fn parse_command(text: &str) -> Command {
    let trimmed = text.trim();
    if CANCEL_WORDS.contains(&trimmed) {
        return Command::Cancel;
    }
    let choice = trimmed.parse::<u8>().ok().filter(|n| (1..=MAX_CHOICE).contains(n) && trimmed.len() == 1);
    match choice {
        Some(n) => Command::Choice(n),
        None => Command::Text(text.to_owned()),
    }
}

#[derive(Clone, Copy)]
pub struct Incoming<'a> {
    /// 已綁定的本人 userId
    pub owner: Option<&'a str>,
    /// 還在有效期間內的綁定碼
    pub bind_code: Option<&'a str>,
    pub user_id: &'a str,
    pub text: &'a str,
}

pub fn decide(Incoming { owner, bind_code, user_id, text }: Incoming) -> Decision {
    match owner {
        Some(owner) if owner == user_id => Decision::Handle(parse_command(text)),
        Some(_) => Decision::Ignore,
        None if bind_code.is_some_and(|code| code == text.trim()) => Decision::Bind,
        None => Decision::Ignore,
    }
}

/// 一組綁定碼最多容許幾次猜錯：6 位數只有 100 萬種，沒有上限的話加了好友的人可以慢慢猜
pub const MAX_BIND_FAILURES: u32 = 5;

/// 綁定期間（還沒有本人、碼還有效）有人傳了「長得像綁定碼」但不對的數字，算一次猜錯。
/// 一般聊天文字不算，免得使用者綁定前先說幾句話就把碼用完
pub fn is_wrong_code_guess(Incoming { owner, bind_code, text, .. }: Incoming) -> bool {
    let guess = text.trim();
    let is_code_shaped = guess.len() == BIND_CODE_DIGITS && guess.chars().all(|c| c.is_ascii_digit());
    owner.is_none() && bind_code.is_some_and(|code| code != guess) && is_code_shaped
}

pub fn is_bind_exhausted(failures: u32) -> bool {
    failures >= MAX_BIND_FAILURES
}

/// 開機自動啟動失敗（例如網路還沒好）後，第 N 次重試前要等幾秒；回 None 就是不再試。
/// 逐步拉長、總共約 8 分鐘：夠網路恢復，又不會一直打 devtunnel 與 LINE
pub fn start_retry_delay_secs(attempt: usize) -> Option<u64> {
    const DELAYS: [u64; 5] = [10, 30, 60, 120, 300];
    DELAYS.get(attempt).copied()
}

/// devtunnel 回的錯誤是不是「這條通道不存在」。只有明確找不到才能建新通道：
/// 斷網、逾時、未登入這類錯誤也會讓 update 失敗，這時建新通道會害網址變掉、舊通道變殘留
pub fn is_tunnel_missing(error: &str) -> bool {
    let lower = error.to_lowercase();
    ["not found", "does not exist", "404"].iter().any(|marker| lower.contains(marker))
}

/// 4 個隨機位元組 → 6 位數字（前面補 0）
pub fn bind_code_from(random: [u8; 4]) -> String {
    let modulus = 10u32.pow(BIND_CODE_DIGITS as u32);
    format!("{:0width$}", u32::from_le_bytes(random) % modulus, width = BIND_CODE_DIGITS)
}

/// 通道 id 是「名字.地區」（例如 fun-ocean-lkcwwz7.jpe1），對外網址是 https://名字-連接埠.地區.devtunnels.ms
pub fn webhook_url(WebhookAddress { tunnel_id, port, path }: WebhookAddress) -> Option<String> {
    let (name, region) = tunnel_id.split_once('.')?;
    let is_plain = |part: &str| !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if !is_plain(name) || !is_plain(region) {
        return None;
    }
    Some(format!("https://{name}-{port}.{region}.devtunnels.ms{path}"))
}

pub struct WebhookAddress<'a> {
    pub tunnel_id: &'a str,
    pub port: u16,
    pub path: &'a str,
}

/// 終端機畫面最後一段（選單或問題），去掉行尾空白與多餘空行，限制長度
pub fn screen_excerpt(screen: &str) -> String {
    let lines: Vec<&str> = screen.lines().map(str::trim_end).collect();
    let start = lines.len().saturating_sub(EXCERPT_LINES);
    let kept = lines[start..].iter().fold(Vec::<&str>::new(), |mut kept, line| {
        // 連續空行只留一行
        if !(line.is_empty() && kept.last().is_some_and(|last| last.is_empty())) {
            kept.push(line);
        }
        kept
    });
    let text = kept.join("\n").trim().to_owned();
    let count = text.chars().count();
    if count <= EXCERPT_CHARS {
        return text;
    }
    // 太長就留後面（選項在最下面）
    let tail: String = text.chars().skip(count - EXCERPT_CHARS).collect();
    format!("…{tail}")
}

/// agent 停下來等人時推到 LINE 的文字
pub fn waiting_message(WaitingNotice { kind, excerpt }: WaitingNotice) -> String {
    let heading = match kind {
        "permission" => "❗ Claude 需要你核准：",
        _ => "❓ Claude 在問你問題：",
    };
    format!("{heading}\n\n{excerpt}\n\n回選項數字作答；回「取消」按 Esc。")
}

pub struct WaitingNotice<'a> {
    pub kind: &'a str,
    pub excerpt: &'a str,
}

/// 選單還在畫面上時，使用者卻傳了一般文字
pub fn menu_reminder(excerpt: &str) -> String {
    format!("Claude 正在等你從選單選一個：\n\n{excerpt}\n\n請回選項數字；回「取消」按 Esc。")
}

/// Channel secret：32 個十六進位字元
fn is_channel_secret(text: &str) -> bool {
    text.len() == 32 && text.chars().all(|c| c.is_ascii_hexdigit())
}

const TOKEN_MIN_CHARS: usize = 100;

/// 長期的 Channel access token：一長串 base64 字元（實際約 170 字）
fn is_access_token(text: &str) -> bool {
    text.len() >= TOKEN_MIN_CHARS && text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '/' | '='))
}

struct PickRequest<'a> {
    candidates: &'a [String],
    matches: fn(&str) -> bool,
    what: &'a str,
}

/// 從頁面上抓到的一堆字串裡挑出唯一一個符合格式的；沒有或不只一個都回錯（錯誤訊息不帶內容，金鑰不會進到對話紀錄）
fn pick_one(PickRequest { candidates, matches, what }: PickRequest) -> Result<String, String> {
    let mut found: Vec<&String> = candidates.iter().filter(|text| matches(text)).collect();
    found.sort();
    found.dedup();
    match found.as_slice() {
        [only] => Ok((*only).clone()),
        [] => Err(format!("這一頁找不到 {what}：確認已經在正確的頁面、值有顯示出來（有些要先按 Issue）")),
        many => Err(format!("這一頁有 {} 個像 {what} 的值，分不出是哪一個", many.len())),
    }
}

pub fn pick_channel_secret(candidates: &[String]) -> Result<String, String> {
    pick_one(PickRequest { candidates, matches: is_channel_secret, what: "Channel secret" })
}

pub fn pick_access_token(candidates: &[String]) -> Result<String, String> {
    pick_one(PickRequest { candidates, matches: is_access_token, what: "Channel access token" })
}

pub struct FolderPair<'a> {
    pub left: &'a str,
    pub right: &'a str,
}

/// 兩個路徑是不是同一個資料夾：不分大小寫、斜線方向，忽略 \\?\ 前綴與結尾的斜線
pub fn is_same_folder(FolderPair { left, right }: FolderPair) -> bool {
    let normalize = |path: &str| {
        let unified = path.trim().replace('/', r"\");
        unified.strip_prefix(r"\\?\").unwrap_or(&unified).trim_end_matches('\\').to_lowercase()
    };
    !normalize(left).is_empty() && normalize(left) == normalize(right)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_secrets_by_format() {
        let secret = "0123456789abcdef0123456789ABCDEF".to_string();
        let token = "A".repeat(150) + "+/=";
        let page = vec![
            "Channel ID".to_string(),
            "2001234567".to_string(),
            secret.clone(),
            secret.clone(),
            token.clone(),
            // Your user ID 是 U 開頭，不是十六進位
            "U0123456789abcdef0123456789abcdef".to_string(),
        ];
        assert_eq!(pick_channel_secret(&page), Ok(secret.clone()));
        assert_eq!(pick_access_token(&page), Ok(token));
        assert!(pick_channel_secret(&["nothing".to_string()]).is_err());
        let error = pick_channel_secret(&[secret, "ffffffffffffffffffffffffffffffff".to_string()]).unwrap_err();
        assert!(error.contains("2 個") && !error.contains("ffff"));
    }

    #[test]
    fn compares_folders_loosely() {
        let same = |left, right| is_same_folder(FolderPair { left, right });
        assert!(same(r"C:\Users\me\chats\2026-12-13-113000", "c:/users/me/chats/2026-12-13-113000/"));
        assert!(same(r"\\?\C:\a\b", r"C:\a\b"));
        assert!(!same(r"C:\a\b", r"C:\a\bc"));
        assert!(!same("", ""));
    }

    #[test]
    fn signature_matches_line_spec() {
        use base64::Engine;
        let body = br#"{"events":[]}"#;
        let mut mac = Hmac::<Sha256>::new_from_slice(b"secret").unwrap();
        mac.update(body);
        let signature = base64::engine::general_purpose::STANDARD.encode(mac.finalize().into_bytes());
        assert!(is_signature_valid(SignatureCheck { secret: "secret", body, signature: &signature }));
        assert!(!is_signature_valid(SignatureCheck { secret: "other", body, signature: &signature }));
        assert!(!is_signature_valid(SignatureCheck { secret: "secret", body: b"{}", signature: &signature }));
        assert!(!is_signature_valid(SignatureCheck { secret: "secret", body, signature: "not base64!" }));
    }

    #[test]
    fn keeps_only_user_text_and_image_messages() {
        let body = br#"{"events":[
            {"type":"message","replyToken":"r1","source":{"type":"user","userId":"U1"},"message":{"type":"text","text":"hi"}},
            {"type":"message","replyToken":"r2","source":{"type":"group","userId":"U1","groupId":"G"},"message":{"type":"text","text":"group"}},
            {"type":"message","replyToken":"r3","source":{"type":"user","userId":"U1"},"message":{"type":"sticker"}},
            {"type":"follow","replyToken":"r4","source":{"type":"user","userId":"U2"}},
            {"type":"message","replyToken":"r5","source":{"type":"user","userId":"U1"},"message":{"type":"image","id":"4567"}},
            {"type":"message","replyToken":"r6","source":{"type":"group","userId":"U1","groupId":"G"},"message":{"type":"image","id":"4568"}},
            {"type":"message","replyToken":"r7","source":{"type":"user","userId":"U1"},"message":{"type":"image","id":"../x"}},
            {"type":"message","replyToken":"r8","source":{"type":"user","userId":"U1"},"message":{"type":"video","id":"4569"}}
        ]}"#;
        assert_eq!(
            user_messages(body),
            vec![
                Inbound { user_id: "U1".into(), content: Content::Text("hi".into()), reply_token: "r1".into() },
                Inbound { user_id: "U1".into(), content: Content::Image { message_id: "4567".into() }, reply_token: "r5".into() },
                Inbound { user_id: "U1".into(), content: Content::Video { message_id: "4569".into() }, reply_token: "r8".into() },
            ]
        );
        assert!(user_messages(b"not json").is_empty());
        // LINE 後台按「Verify」送來的是空的 events
        assert!(user_messages(br#"{"destination":"x","events":[]}"#).is_empty());
    }

    #[test]
    fn picks_media_extension_from_magic_bytes() {
        assert_eq!(media_extension(&[0x89, b'P', b'N', b'G', 0, 0]), "png");
        assert_eq!(media_extension(b"GIF89a"), "gif");
        assert_eq!(media_extension(b"RIFF\0\0\0\0WEBPVP8 "), "webp");
        assert_eq!(media_extension(b"\0\0\0\x18ftypmp42"), "mp4");
        assert_eq!(media_extension(&[0xff, 0xd8, 0xff, 0xe0]), "jpg");
        assert_eq!(media_extension(&[]), "jpg");
    }

    #[test]
    fn media_note_marks_the_kind() {
        assert_eq!(media_note(MediaNote { kind: MediaKind::Image, path: r"C:\a\1.jpg" }), r"[LINE 圖片] C:\a\1.jpg");
        assert_eq!(media_note(MediaNote { kind: MediaKind::Video, path: r"C:\a\1.mp4" }), r"[LINE 影片] C:\a\1.mp4");
    }

    #[test]
    fn parses_commands() {
        assert_eq!(parse_command(" 2 "), Command::Choice(2));
        assert_eq!(parse_command("0"), Command::Text("0".into()));
        assert_eq!(parse_command("12"), Command::Text("12".into()));
        assert_eq!(parse_command("取消"), Command::Cancel);
        assert_eq!(parse_command("esc"), Command::Cancel);
        assert_eq!(parse_command("幫我跑測試"), Command::Text("幫我跑測試".into()));
    }

    #[test]
    fn only_the_owner_is_handled() {
        let incoming = |owner, bind_code, user_id, text| decide(Incoming { owner, bind_code, user_id, text });
        assert_eq!(incoming(Some("U1"), None, "U1", "1"), Decision::Handle(Command::Choice(1)));
        assert_eq!(incoming(Some("U1"), Some("123456"), "U2", "123456"), Decision::Ignore);
        assert_eq!(incoming(None, Some("123456"), "U2", " 123456 "), Decision::Bind);
        assert_eq!(incoming(None, Some("123456"), "U2", "654321"), Decision::Ignore);
        assert_eq!(incoming(None, None, "U2", "123456"), Decision::Ignore);
    }

    #[test]
    fn only_code_shaped_wrong_guesses_count() {
        let guess = |owner, bind_code, text| is_wrong_code_guess(Incoming { owner, bind_code, user_id: "U2", text });
        assert!(guess(None, Some("123456"), "654321"));
        assert!(guess(None, Some("123456"), " 000000 "));
        // 猜對的是綁定、不是猜錯
        assert!(!guess(None, Some("123456"), "123456"));
        // 一般聊天、不是 6 位數字都不算
        assert!(!guess(None, Some("123456"), "你好"));
        assert!(!guess(None, Some("123456"), "12345"));
        assert!(!guess(None, Some("123456"), "12345a"));
        // 已經有本人、或根本沒在綁定
        assert!(!guess(Some("U1"), Some("123456"), "654321"));
        assert!(!guess(None, None, "654321"));
    }

    #[test]
    fn bind_code_is_voided_after_max_failures() {
        assert!(!is_bind_exhausted(MAX_BIND_FAILURES - 1));
        assert!(is_bind_exhausted(MAX_BIND_FAILURES));
    }

    #[test]
    fn start_retries_back_off_then_stop() {
        let delays: Vec<u64> = (0..).map_while(start_retry_delay_secs).collect();
        assert_eq!(delays, vec![10, 30, 60, 120, 300]);
        assert!(delays.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    fn only_a_clear_not_found_means_the_tunnel_is_gone() {
        assert!(is_tunnel_missing("devtunnel update 失敗：Tunnel not found"));
        assert!(is_tunnel_missing("devtunnel show 失敗：The tunnel does not exist (404)"));
        assert!(!is_tunnel_missing("devtunnel update 失敗：A connection attempt failed"));
        assert!(!is_tunnel_missing("devtunnel update 失敗：Not logged in"));
    }

    #[test]
    fn bind_code_is_six_digits() {
        assert_eq!(bind_code_from([0, 0, 0, 0]), "000000");
        assert_eq!(bind_code_from([0xff; 4]).len(), BIND_CODE_DIGITS);
        assert!(bind_code_from([7, 1, 2, 3]).chars().all(|c| c.is_ascii_digit()));
    }

    #[test]
    fn builds_the_public_url() {
        let url = |tunnel_id| webhook_url(WebhookAddress { tunnel_id, port: 38211, path: "/line" });
        assert_eq!(url("fun-ocean-lkcwwz7.jpe1").as_deref(), Some("https://fun-ocean-lkcwwz7-38211.jpe1.devtunnels.ms/line"));
        assert_eq!(url("no-region"), None);
        assert_eq!(url("bad/name.jpe1"), None);
    }

    #[test]
    fn excerpt_keeps_the_bottom() {
        let screen = (1..=40).map(|i| format!("line{i}   ")).collect::<Vec<_>>().join("\n");
        let excerpt = screen_excerpt(&screen);
        assert!(excerpt.starts_with("line11") && excerpt.ends_with("line40"));
        assert_eq!(screen_excerpt("a\n\n\n\nb\n"), "a\n\nb");
        let long = "字".repeat(EXCERPT_CHARS + 10);
        assert_eq!(screen_excerpt(&long).chars().count(), EXCERPT_CHARS + 1);
    }
}
