//! 工坊對外的埠（主畫面、`/ws`、`/terminal/<id>` 都連這裡）。
//! 主程式與 pixel-agents-mcp 共用這一份（mcp 用 `#[path]` 引入），兩邊才不會一個連 3100、一個連開發版的埠。

pub const DEFAULT_PORT: u16 = 3100;
/// 開發版沒指定時用的埠：跟正式版分開，才不會一開就連進使用者正在用的正式版 server。
pub const DEV_DEFAULT_PORT: u16 = 3199;
/// 開發版可以改埠；要連進正式版的 server（swap-version 的驗收）就明確設成 3100。
pub const PORT_ENV: &str = "PIXEL_AGENTS_APP_PORT";

/// 環境變數的值 → 埠；不是數字（或是 0）就當沒設（純計算）
pub fn parse_override(value: Option<&str>) -> Option<u16> {
    value.and_then(|text| text.trim().parse().ok()).filter(|port| *port != 0)
}

/// 發布版固定 3100：capabilities 只信任固定的埠，不給環境變數改。
/// mcp 是由工坊裡的 agent（終端機繼承工坊的環境）或 Claude Desktop（沒有這個變數）啟動，讀同一個變數就會連到同一個 server
pub fn port() -> u16 {
    if !cfg!(debug_assertions) {
        return DEFAULT_PORT;
    }
    parse_override(std::env::var(PORT_ENV).ok().as_deref()).unwrap_or(DEV_DEFAULT_PORT)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_real_port_overrides_the_default() {
        assert_eq!(parse_override(Some("3199")), Some(3199));
        assert_eq!(parse_override(Some(" 3199 ")), Some(3199));
        assert_eq!(parse_override(None), None);
        assert_eq!(parse_override(Some("")), None);
        assert_eq!(parse_override(Some("0")), None);
        assert_eq!(parse_override(Some("70000")), None);
        assert_eq!(parse_override(Some("abc")), None);
    }
}
