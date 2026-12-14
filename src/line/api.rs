//! 呼叫 LINE Messaging API（https://api.line.me）。每個函式都是一次同步的 HTTPS 請求，要在 spawn_blocking 或背景執行緒裡呼叫。

use serde_json::{json, Value};
use std::{sync::OnceLock, time::Duration};

const API_BASE: &str = "https://api.line.me/v2/bot";
const CONTENT_BASE: &str = "https://api-data.line.me/v2/bot";
const REQUEST_TIMEOUT: Duration = Duration::from_secs(15);
/// 影片可能幾十 MB，下載給比一般請求長的時間
const MEDIA_TIMEOUT: Duration = Duration::from_secs(120);
/// 圖片（LINE 本身上限 10 MB）與影片（自己訂的上限）最多下載多大
pub const MAX_IMAGE_BYTES: u64 = 10 << 20;
pub const MAX_VIDEO_BYTES: u64 = 50 << 20;
/// LINE 一則文字訊息的上限
const MAX_TEXT_CHARS: usize = 5000;

fn agent() -> &'static ureq::Agent {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        let tls = ureq::tls::TlsConfig::builder().provider(ureq::tls::TlsProvider::NativeTls).build();
        ureq::Agent::config_builder()
            .tls_config(tls)
            .timeout_global(Some(REQUEST_TIMEOUT))
            // 4xx／5xx 也要讀回應內容，才能把 LINE 說的原因帶給使用者
            .http_status_as_error(false)
            .build()
            .into()
    })
}

/// LINE 的錯誤回應是 {"message": "..."}；讀不到就附上狀態碼
fn explain(status: u16, body: &str) -> String {
    let reason = serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|value| value.get("message").and_then(Value::as_str).map(str::to_owned))
        .unwrap_or_else(|| body.chars().take(200).collect());
    match status {
        401 => "LINE 說 Channel access token 不對（401），請到 LINE Developers 重新複製".to_string(),
        429 => format!("LINE 說這個月的訊息額度用完了或太頻繁（429）：{reason}"),
        _ => format!("LINE 回了 {status}：{reason}"),
    }
}

fn finish(result: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<String, String> {
    let mut response = result.map_err(|e| format!("連不上 LINE：{e}"))?;
    let status = response.status().as_u16();
    let body = response.body_mut().read_to_string().unwrap_or_default();
    if (200..300).contains(&status) {
        return Ok(body);
    }
    Err(explain(status, &body))
}

fn bearer(token: &str) -> String {
    format!("Bearer {token}")
}

fn send_json(Request { method, path, token, body }: Request) -> Result<String, String> {
    let url = format!("{API_BASE}{path}");
    let text = body.to_string();
    let builder = match method {
        Method::Post => agent().post(&url),
        Method::Put => agent().put(&url),
    };
    finish(builder.header("Authorization", bearer(token)).content_type("application/json").send(text.as_str()))
}

enum Method {
    Post,
    Put,
}

struct Request<'a> {
    method: Method,
    path: &'a str,
    token: &'a str,
    body: Value,
}

fn get(GetRequest { path, token }: GetRequest) -> Result<Value, String> {
    let body = finish(agent().get(format!("{API_BASE}{path}")).header("Authorization", bearer(token)).call())?;
    serde_json::from_str(&body).map_err(|e| format!("LINE 的回應看不懂：{e}"))
}

struct GetRequest<'a> {
    path: &'a str,
    token: &'a str,
}

fn text_message(text: &str) -> Value {
    json!({ "type": "text", "text": text.chars().take(MAX_TEXT_CHARS).collect::<String>() })
}

/// 用 reply token 回覆（免費，不算額度）；token 收到後約一分鐘內有效、只能用一次
pub fn reply(Reply { token, reply_token, text }: Reply) -> Result<(), String> {
    let body = json!({ "replyToken": reply_token, "messages": [text_message(text)] });
    send_json(Request { method: Method::Post, path: "/message/reply", token, body }).map(|_| ())
}

pub struct Reply<'a> {
    pub token: &'a str,
    pub reply_token: &'a str,
    pub text: &'a str,
}

/// 主動推播（算免費方案每月的額度）
pub fn push(Push { token, to, text }: Push) -> Result<(), String> {
    let body = json!({ "to": to, "messages": [text_message(text)] });
    send_json(Request { method: Method::Post, path: "/message/push", token, body }).map(|_| ())
}

pub struct Push<'a> {
    pub token: &'a str,
    pub to: &'a str,
    pub text: &'a str,
}

/// 下載使用者傳來的圖片或影片（內容走另一個網域 api-data.line.me）；超過 max_bytes 就當失敗
pub fn download_media(MediaRequest { token, message_id, max_bytes }: MediaRequest) -> Result<Vec<u8>, String> {
    let url = format!("{CONTENT_BASE}/message/{message_id}/content");
    let mut response = agent()
        .get(&url)
        .config()
        .timeout_global(Some(MEDIA_TIMEOUT))
        .build()
        .header("Authorization", bearer(token))
        .call()
        .map_err(|e| format!("連不上 LINE：{e}"))?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        let body = response.body_mut().read_to_string().unwrap_or_default();
        return Err(explain(status, &body));
    }
    response
        .body_mut()
        .with_config()
        .limit(max_bytes)
        .read_to_vec()
        .map_err(|e| format!("下載失敗（檔案可能超過 {} MB）：{e}", max_bytes >> 20))
}

pub struct MediaRequest<'a> {
    pub token: &'a str,
    pub message_id: &'a str,
    pub max_bytes: u64,
}

/// 把 webhook 網址設到 LINE 後台（網址變了也不用使用者自己去改）
pub fn set_webhook(WebhookSetting { token, endpoint }: WebhookSetting) -> Result<(), String> {
    let body = json!({ "endpoint": endpoint });
    send_json(Request { method: Method::Put, path: "/channel/webhook/endpoint", token, body }).map(|_| ())
}

pub struct WebhookSetting<'a> {
    pub token: &'a str,
    pub endpoint: &'a str,
}

/// LINE 後台的「Use webhook」有沒有打開（API 改不到，只能請使用者自己開）
pub fn is_webhook_active(token: &str) -> Result<bool, String> {
    let info = get(GetRequest { path: "/channel/webhook/endpoint", token })?;
    Ok(info.get("active").and_then(Value::as_bool).unwrap_or(false))
}

/// bot 的名字與 basic ID（@ 開頭），順便確認 token 有效
pub fn bot_info(token: &str) -> Result<BotInfo, String> {
    let info = get(GetRequest { path: "/info", token })?;
    let field = |key: &str| info.get(key).and_then(Value::as_str).unwrap_or_default().to_owned();
    Ok(BotInfo { name: field("displayName"), basic_id: field("basicId") })
}

pub struct BotInfo {
    pub name: String,
    pub basic_id: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explains_line_errors() {
        assert!(explain(401, "{}").contains("access token"));
        assert_eq!(explain(400, r#"{"message":"Invalid reply token"}"#), "LINE 回了 400：Invalid reply token");
        assert!(explain(429, r#"{"message":"You have reached your monthly limit."}"#).contains("額度"));
    }

    #[test]
    fn long_text_is_clipped() {
        let message = text_message(&"a".repeat(MAX_TEXT_CHARS + 5));
        assert_eq!(message["text"].as_str().unwrap().len(), MAX_TEXT_CHARS);
    }

    /// 真的連到 api.line.me（要網路，手動跑：cargo test reaches_line -- --ignored）：確認系統 TLS 可用、錯誤訊息讀得懂
    #[test]
    #[ignore]
    fn reaches_line_over_tls() {
        let error = bot_info("not-a-real-token").err().unwrap();
        assert!(error.contains("401"), "{error}");
    }
}
