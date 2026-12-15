//! 手機連線的加密（https）：手機瀏覽器只在 https 頁面才肯開相機（getUserMedia），
//! 但區網的 IP 沒辦法申請正式憑證，所以每次開手機連線現做一張自簽憑證（只含這台電腦的區網 IP，兩天有效）。
//! 手機第一次連會跳「不是私人連線」，按「進階 → 繼續前往」即可；憑證只用在這次開的手機連線，關掉就丟。
//! 同一個埠同時收 http 與 https：看連線的第一個位元組是不是 TLS 的 ClientHello（0x16）分開，
//! 所以原本掃 QR Code 開的 http 頁面照舊，不會多一道警告。

use std::{net::IpAddr, sync::Arc};

use rcgen::{CertificateParams, KeyPair, SanType};
use rustls::{
    pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer},
    ServerConfig,
};

/// TLS 連線的第一個位元組是 handshake 記錄（0x16）；HTTP 請求的第一個字是方法名（G、P…）
const TLS_HANDSHAKE_RECORD: u8 = 0x16;
const VALID_BEFORE: time::Duration = time::Duration::days(1);
const VALID_AFTER: time::Duration = time::Duration::days(2);

pub(crate) fn is_tls_hello(first_byte: u8) -> bool {
    first_byte == TLS_HANDSHAKE_RECORD
}

// ring 的 default_provider 被標成棄用只因為「沒有後量子金鑰交換」（要換成需要 cmake 的 aws-lc）；
// 區網一次性的自簽連線用傳統金鑰交換就夠，不值得多一個 C 編譯依賴
#[allow(deprecated)]
pub(crate) fn server_config(ip: IpAddr) -> Result<Arc<ServerConfig>, String> {
    let mut params = CertificateParams::new(Vec::<String>::new()).map_err(|e| format!("做不出憑證：{e}"))?;
    params.subject_alt_names.push(SanType::IpAddress(ip));
    let now = time::OffsetDateTime::now_utc();
    params.not_before = now - VALID_BEFORE;
    params.not_after = now + VALID_AFTER;
    let key = KeyPair::generate().map_err(|e| format!("做不出憑證金鑰：{e}"))?;
    let cert = params.self_signed(&key).map_err(|e| format!("做不出憑證：{e}"))?;
    let key_der = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()));
    // 明確指定加密套件，不依賴整個程式共用的預設（別的元件用的是系統 TLS）
    let config = ServerConfig::builder_with_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .with_no_client_auth()
        .with_single_cert(vec![cert.der().clone()], key_der)
        .map_err(|e| format!("憑證設定失敗：{e}"))?;
    Ok(Arc::new(config))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_config_can_be_made_for_a_lan_ip() {
        assert!(server_config("192.168.1.20".parse().unwrap()).is_ok());
        assert!(server_config("fe80::1".parse().unwrap()).is_ok());
    }

    #[test]
    fn tls_is_told_apart_from_http_by_the_first_byte() {
        assert!(is_tls_hello(0x16));
        assert!(!is_tls_hello(b'G'));
        assert!(!is_tls_hello(b'P'));
    }
}
