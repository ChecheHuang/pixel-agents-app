//! token、Host、Origin 的判斷：`server/src/wsAuth.ts`。所有入口（hook 的 Bearer、`/ws`、`/terminal/<id>`）
//! 都用這一份，免得某個入口長出一份不一樣的檢查。全部是純函式。
//!
//! 兩道關卡（跟 Node 版相同）：
//! 1. 連線關卡 [`is_allowed_websocket_origin`]：Origin 的 host 要等於請求的 Host（同源）。WebSocket 不受 CORS 管，
//!    沒有這一關，使用者隨便開的網頁都能連上 127.0.0.1。沒帶 Origin 的（非瀏覽器的本機程式）放行。
//!    這一關擋不住 DNS rebinding（兩個標頭都是攻擊者給的），所以不能拿來判斷權限。
//! 2. 權限關卡 [`standalone_handshake_verdict`]：`?token=` 要對，而且 Host 是 loopback。先驗 token，
//!    讓沒 token 的探測拿不到 Host 白名單的任何資訊。
//!
//! 沒搬的：`--host`（綁別的位址）與 `--allowed-host`（反向代理的名字）——工坊永遠綁 127.0.0.1、不經代理，
//! 所以權限只認 loopback 的 Host（`privilegedHostnames` 因此不需要）。內嵌模式的 Bearer `/ws` 也沒搬，
//! 但 [`bearer_token_valid`] 仍給 hook 端點與用量端點用。

use std::sync::LazyLock;

use regex::Regex;
use url::Url;

use super::constants::LOOPBACK_HOSTNAMES;

/// 等長才逐位元組比對，比對時間不依內容而變（長度本身不是秘密）。
pub fn timing_safe_eq(actual: &str, expected: &str) -> bool {
    let (a, b) = (actual.as_bytes(), expected.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |diff, (x, y)| diff | (x ^ y)) == 0
}

/// `Authorization: Bearer <token>`（hook 與用量端點）。
pub fn bearer_token_valid(authorization: Option<&str>, expected: &str) -> bool {
    timing_safe_eq(authorization.unwrap_or(""), &format!("Bearer {expected}"))
}

/// handshake 的 url（路徑＋查詢，例如 `/ws?token=...`）帶的 token 是否正確。
pub fn standalone_token_valid(url: Option<&str>, expected: &str) -> bool {
    // 設定的 token 是空字串時，沒帶 token 的連線兩邊都是 ''，會被當成有權限。
    if expected.is_empty() {
        return false;
    }
    let Some(provided) = token_query(url.unwrap_or("")) else { return false };
    timing_safe_eq(&provided, expected)
}

/// 跟 Node 的 `new URL(url, 'http://localhost').searchParams.get('token') ?? ''` 一樣：取第一個 token，沒有就是空字串；
/// url 解析失敗回 None。
fn token_query(url: &str) -> Option<String> {
    let base = Url::parse("http://localhost").ok()?;
    let parsed = base.join(url).ok()?;
    let token = parsed.query_pairs().find(|(key, _)| key == "token").map(|(_, value)| value.into_owned());
    Some(token.unwrap_or_default())
}

/// 連線關卡：同源（Origin 的 host[:port] 等於 Host 標頭）或沒有 Origin。
pub fn is_allowed_websocket_origin(origin: Option<&str>, host: Option<&str>) -> bool {
    let Some(origin) = origin.filter(|o| !o.is_empty()) else { return true };
    // 解析不了的 Origin（例如 "null"）不是同源瀏覽器發的。
    let Ok(parsed) = Url::parse(origin) else { return false };
    let Some(origin_host) = parsed.host_str() else { return false };
    // Node 的 URL.host：預設埠省略，其他埠附上。
    let origin_authority = match parsed.port() {
        Some(port) => format!("{origin_host}:{port}"),
        None => origin_host.to_owned(),
    };
    host == Some(origin_authority.as_str())
}

const TOKEN_QUERY_REDACTED: &str = "[redacted]";

static TOKEN_QUERY: LazyLock<Regex> = LazyLock::new(|| {
    // 常數 pattern，測試涵蓋；編譯失敗是程式寫錯，不是執行期狀況。
    Regex::new(r"([?&]token=)[^&#]*").expect("token 查詢的 regex 是常數")
});

/// 寫 log 前把 url 裡的 token 值遮掉（每次重連都會記一行請求）。只做字串取代，不重新編碼。
pub fn redact_token_query(url: &str) -> String {
    TOKEN_QUERY.replace_all(url, format!("${{1}}{TOKEN_QUERY_REDACTED}")).into_owned()
}

static HOST_CHARS: LazyLock<Regex> = LazyLock::new(|| {
    // 常數 pattern，同上。
    Regex::new(r"^[A-Za-z0-9.\-:\[\]]+$").expect("Host 字元的 regex 是常數")
});

/// Host 標頭的主機名：去掉埠與 IPv6 的中括號、轉小寫；空的或不像主機名的回 None。
pub fn normalize_hostname(host: Option<&str>) -> Option<String> {
    // 只收主機名該有的字元：URL 解析會把 `evil@127.0.0.1`、`127.0.0.1/x` 讀成 127.0.0.1。
    let host = host.filter(|h| !h.is_empty() && HOST_CHARS.is_match(h))?;
    // 沒加中括號的 IPv6（`::1`）URL 解析不了。
    let bracketed = if !host.starts_with('[') && host.split(':').count() > 2 { format!("[{host}]") } else { host.to_owned() };
    let parsed = Url::parse(&format!("http://{bracketed}")).ok()?;
    let name = parsed.host_str()?;
    let bare = name.strip_prefix('[').and_then(|n| n.strip_suffix(']')).unwrap_or(name);
    (!bare.is_empty()).then(|| bare.to_owned())
}

/// Host 是否是本機 loopback。
pub fn is_loopback_host(host: Option<&str>) -> bool {
    normalize_hostname(host).is_some_and(|name| LOOPBACK_HOSTNAMES.contains(&name.as_str()))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandshakeVerdict {
    Privileged,
    BadToken,
    /// token 對但 Host 不是 loopback：DNS rebinding 的頁面就是這樣（Host 還是攻擊者的網域）。
    UntrustedHost,
}

#[derive(Debug, Clone, Copy)]
pub struct Handshake<'a> {
    /// 路徑＋查詢。
    pub url: Option<&'a str>,
    pub host: Option<&'a str>,
}

/// 權限關卡（`/ws` 與 `/terminal/<id>` 共用）。
pub fn standalone_handshake_verdict(handshake: Handshake<'_>, token: &str) -> HandshakeVerdict {
    if !standalone_token_valid(handshake.url, token) {
        return HandshakeVerdict::BadToken;
    }
    if !is_loopback_host(handshake.host) {
        return HandshakeVerdict::UntrustedHost;
    }
    HandshakeVerdict::Privileged
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timing_safe_eq_accepts_only_the_exact_string() {
        assert!(timing_safe_eq("secret-token", "secret-token"));
        assert!(!timing_safe_eq("wrong-token!", "secret-token"));
        assert!(!timing_safe_eq("", "secret"));
        assert!(!timing_safe_eq("secret-but-longer", "secret"));
        assert!(!timing_safe_eq("sec", "secret"));
    }

    #[test]
    fn bearer_requires_the_scheme_and_exact_token() {
        assert!(bearer_token_valid(Some("Bearer tok"), "tok"));
        assert!(!bearer_token_valid(Some("tok"), "tok"));
        assert!(!bearer_token_valid(Some("Bearer other"), "tok"));
        assert!(!bearer_token_valid(None, "tok"));
    }

    #[test]
    fn token_query_is_accepted_on_any_path() {
        assert!(standalone_token_valid(Some("/ws?token=tok"), "tok"));
        assert!(standalone_token_valid(Some("/terminal/1?token=tok"), "tok"));
        assert!(standalone_token_valid(Some("/terminal/1?token=tok&x=1"), "tok"));
    }

    #[test]
    fn missing_wrong_or_empty_tokens_are_rejected() {
        assert!(!standalone_token_valid(Some("/ws"), "tok"));
        assert!(!standalone_token_valid(Some("/ws?token="), "tok"));
        assert!(!standalone_token_valid(Some("/ws?token=not"), "tok"));
        assert!(!standalone_token_valid(None, "tok"));
        assert!(!standalone_token_valid(Some("/ws"), ""));
        assert!(!standalone_token_valid(Some("/ws?token="), ""));
    }

    #[test]
    fn origin_gate_allows_same_origin_and_missing_origin() {
        assert!(is_allowed_websocket_origin(Some("http://127.0.0.1:3100"), Some("127.0.0.1:3100")));
        assert!(is_allowed_websocket_origin(Some("https://localhost:8080"), Some("localhost:8080")));
        assert!(is_allowed_websocket_origin(None, Some("127.0.0.1:3100")));
        assert!(is_allowed_websocket_origin(Some(""), Some("127.0.0.1:3100")));
    }

    #[test]
    fn origin_gate_rejects_cross_origin() {
        assert!(!is_allowed_websocket_origin(Some("http://evil.com"), Some("127.0.0.1:3100")));
        assert!(!is_allowed_websocket_origin(Some("http://127.0.0.1:9999"), Some("127.0.0.1:3100")));
    }

    #[test]
    fn origin_gate_alone_does_not_stop_dns_rebinding() {
        // 釘住這個行為：權限靠 token＋Host，不要在這一層「修」。
        assert!(is_allowed_websocket_origin(Some("http://evil.com"), Some("evil.com")));
    }

    #[test]
    fn origin_gate_rejects_unparseable_origins_and_missing_host() {
        assert!(!is_allowed_websocket_origin(Some("://nonsense"), Some("127.0.0.1:3100")));
        assert!(!is_allowed_websocket_origin(Some("http://127.0.0.1:3100"), None));
        assert!(!is_allowed_websocket_origin(Some("null"), Some("127.0.0.1:3100")));
    }

    #[test]
    fn origin_gate_keeps_ipv6_brackets_like_node() {
        assert!(is_allowed_websocket_origin(Some("http://[::1]:3100"), Some("[::1]:3100")));
    }

    #[test]
    fn redacts_the_token_wherever_it_sits() {
        assert_eq!(redact_token_query("/ws?token=abc-123"), "/ws?token=[redacted]");
        assert_eq!(redact_token_query("/terminal/1?token=abc-123"), "/terminal/1?token=[redacted]");
        assert_eq!(redact_token_query("/ws?x=1&token=abc&y=2"), "/ws?x=1&token=[redacted]&y=2");
        assert_eq!(redact_token_query("/ws?token=abc#frag"), "/ws?token=[redacted]#frag");
    }

    #[test]
    fn leaves_urls_without_a_token_untouched() {
        assert_eq!(redact_token_query("/ws"), "/ws");
        assert_eq!(redact_token_query("/api/health?tokens=3"), "/api/health?tokens=3");
    }

    #[test]
    fn normalize_hostname_strips_port_brackets_and_case() {
        assert_eq!(normalize_hostname(Some("127.0.0.1:3100")).as_deref(), Some("127.0.0.1"));
        assert_eq!(normalize_hostname(Some("[::1]:3100")).as_deref(), Some("::1"));
        assert_eq!(normalize_hostname(Some("::1")).as_deref(), Some("::1"));
        assert_eq!(normalize_hostname(Some("My-Mac.Tailnet.ts.net")).as_deref(), Some("my-mac.tailnet.ts.net"));
    }

    #[test]
    fn normalize_hostname_refuses_non_host_shapes() {
        assert_eq!(normalize_hostname(Some("evil@127.0.0.1")), None);
        assert_eq!(normalize_hostname(Some("127.0.0.1/x")), None);
        assert_eq!(normalize_hostname(Some("")), None);
        assert_eq!(normalize_hostname(None), None);
    }

    #[test]
    fn loopback_hosts() {
        for host in ["127.0.0.1", "localhost", "::1", "127.0.0.1:3100", "[::1]:3100", "LOCALHOST:3100"] {
            assert!(is_loopback_host(Some(host)), "{host}");
        }
        assert!(!is_loopback_host(Some("0.0.0.0")));
        assert!(!is_loopback_host(Some("evil.com:3100")));
        assert!(!is_loopback_host(Some("127.0.0.1.evil.com")));
        assert!(!is_loopback_host(None));
    }

    const TOKEN: &str = "secret-token-1234";

    fn verdict(url: &str, host: Option<&str>) -> HandshakeVerdict {
        standalone_handshake_verdict(Handshake { url: Some(url), host }, TOKEN)
    }

    #[test]
    fn verdict_privileges_the_token_under_loopback() {
        assert_eq!(verdict(&format!("/ws?token={TOKEN}"), Some("127.0.0.1:3100")), HandshakeVerdict::Privileged);
        assert_eq!(verdict(&format!("/terminal/1?token={TOKEN}"), Some("localhost:3100")), HandshakeVerdict::Privileged);
    }

    #[test]
    fn verdict_checks_the_token_before_the_host() {
        assert_eq!(verdict("/ws", Some("evil.com")), HandshakeVerdict::BadToken);
        assert_eq!(verdict("/ws?token=wrong", Some("127.0.0.1:3100")), HandshakeVerdict::BadToken);
    }

    #[test]
    fn verdict_refuses_a_valid_token_under_a_foreign_host() {
        assert_eq!(verdict(&format!("/ws?token={TOKEN}"), Some("evil.com:3100")), HandshakeVerdict::UntrustedHost);
        assert_eq!(verdict(&format!("/ws?token={TOKEN}"), Some("192.168.1.5:3100")), HandshakeVerdict::UntrustedHost);
        assert_eq!(verdict(&format!("/ws?token={TOKEN}"), None), HandshakeVerdict::UntrustedHost);
    }
}
