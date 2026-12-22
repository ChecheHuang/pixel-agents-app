//! 回應的固定格式：Node 版由 Fastify 產生，前端與 hook 程式看的是狀態碼與純文字內容，這裡照它的樣子回。

use axum::body::Body;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use serde_json::json;

/// Fastify 的 `reply.send('<字串>')`：`text/plain; charset=utf-8`。
pub const TEXT_PLAIN_UTF8: &str = "text/plain; charset=utf-8";
/// Fastify 回 JSON（健康檢查、錯誤）時的型別。
pub const JSON_UTF8: &str = "application/json; charset=utf-8";

/// hook 與用量端點成功時的內容（hook 程式不看，但 conformance 會比）。
pub const OK_BODY: &str = "ok";
/// Bearer 不對（hook 程式只看狀態碼；字串照 TS）。
pub const UNAUTHORIZED_BODY: &str = "unauthorized";

pub fn text(status: StatusCode, body: &'static str) -> Response {
    (status, [(header::CONTENT_TYPE, HeaderValue::from_static(TEXT_PLAIN_UTF8))], body).into_response()
}

pub fn json_body(status: StatusCode, body: String) -> Response {
    (status, [(header::CONTENT_TYPE, HeaderValue::from_static(JSON_UTF8))], body).into_response()
}

/// Fastify 的錯誤格式 `{statusCode, error, message}`（4xx／5xx）。內容不必一字不差（conformance 只比狀態碼與型別），
/// 但要是 JSON：Node 版的前端與工具沒有依賴它，留一樣的形狀免得誤判成別種錯誤。
pub fn error(status: StatusCode) -> Response {
    let reason = status.canonical_reason().unwrap_or("Error");
    json_body(status, json!({ "statusCode": status.as_u16(), "error": reason, "message": reason }).to_string())
}

/// `@fastify/websocket` 的 websocket 路由收到普通 GET：`reply.code(404).send()`，沒有內容。
pub fn empty(status: StatusCode) -> Response {
    (status, Body::empty()).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_are_fastify_shaped_json() {
        let response = error(StatusCode::FORBIDDEN);
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        assert_eq!(response.headers().get(header::CONTENT_TYPE).map(HeaderValue::as_bytes), Some(JSON_UTF8.as_bytes()));
    }
}
