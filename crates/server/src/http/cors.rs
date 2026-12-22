//! CORS：`httpServer.ts` 的 `app.register(fastifyCors, { origin: true })`。
//!
//! `origin: true` 的意思是「把請求的 Origin 原樣寫回 Access-Control-Allow-Origin」，每個回應都加 `Vary: Origin`，
//! OPTIONS 預檢直接在這裡回 204（不進路由）。照搬的原因是行為要跟 Node 版一樣（conformance 比對這些標頭）；
//! 這不會放寬權限：hook／用量端點靠 Bearer token，`/ws`、`/terminal` 靠 `?token=` 與 Host／Origin 檢查，
//! 靜態檔本來就是公開的網頁。

use axum::extract::Request;
use axum::http::{header, HeaderMap, HeaderValue, Method, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use super::reply;

/// `@fastify/cors` 預設允許的方法。
const ALLOWED_METHODS: &str = "GET,HEAD,POST";
const INVALID_PREFLIGHT_BODY: &str = "Invalid Preflight Request";
const VARY_ORIGIN: &str = "Origin";
/// 預檢回應的 Vary：Fastify 寫成一個標頭（多個 Vary 標頭語意相同，但有些客戶端只讀最後一個）。
const VARY_PREFLIGHT: &str = "Origin, Access-Control-Request-Headers";

/// 這個請求要怎麼處理（純計算，好測）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CorsDecision {
    /// 一般請求：交給路由，回應補上 Vary 與（有 Origin 時）ACAO。
    Annotate { origin: Option<HeaderValue> },
    /// 合格的預檢：直接回 204。
    Preflight { origin: HeaderValue, allow_headers: Option<HeaderValue> },
    /// 嚴格預檢（`strictPreflight`）：OPTIONS 卻沒有 Origin 或 Access-Control-Request-Method → 400。
    InvalidPreflight { origin: Option<HeaderValue> },
}

pub fn decide(method: &Method, headers: &HeaderMap) -> CorsDecision {
    let origin = headers.get(header::ORIGIN).cloned();
    if method != Method::OPTIONS {
        return CorsDecision::Annotate { origin };
    }
    let has_request_method = headers.contains_key(header::ACCESS_CONTROL_REQUEST_METHOD);
    match origin {
        Some(origin) if has_request_method => CorsDecision::Preflight {
            origin,
            allow_headers: headers.get(header::ACCESS_CONTROL_REQUEST_HEADERS).cloned(),
        },
        origin => CorsDecision::InvalidPreflight { origin },
    }
}

/// axum 中介層：包住整個路由（含 `/ws`、`/terminal`、靜態檔）。
pub async fn layer(request: Request, next: Next) -> Response {
    match decide(request.method(), request.headers()) {
        CorsDecision::Annotate { origin } => {
            let mut response = next.run(request).await;
            annotate(response.headers_mut(), origin);
            response
        }
        CorsDecision::Preflight { origin, allow_headers } => preflight(origin, allow_headers),
        CorsDecision::InvalidPreflight { origin } => {
            let mut response = reply::text(StatusCode::BAD_REQUEST, INVALID_PREFLIGHT_BODY);
            annotate(response.headers_mut(), origin);
            response
        }
    }
}

fn annotate(headers: &mut HeaderMap, origin: Option<HeaderValue>) {
    headers.append(header::VARY, HeaderValue::from_static(VARY_ORIGIN));
    if let Some(origin) = origin {
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
    }
}

fn preflight(origin: HeaderValue, allow_headers: Option<HeaderValue>) -> Response {
    let mut response = (StatusCode::NO_CONTENT, [(header::CONTENT_LENGTH, HeaderValue::from_static("0"))]).into_response();
    let headers = response.headers_mut();
    // allowedHeaders 沒設定：把預檢要求的標頭原樣允許，並讓快取依它區分。
    headers.insert(header::VARY, HeaderValue::from_static(VARY_PREFLIGHT));
    headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin);
    headers.insert(header::ACCESS_CONTROL_ALLOW_METHODS, HeaderValue::from_static(ALLOWED_METHODS));
    if let Some(allow_headers) = allow_headers {
        headers.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, allow_headers);
    }
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        pairs.iter().map(|(name, value)| (header::HeaderName::from_static(name), HeaderValue::from_static(value))).collect()
    }

    #[test]
    fn ordinary_requests_echo_the_origin() {
        let decision = decide(&Method::GET, &headers(&[("origin", "http://example.com")]));
        assert_eq!(decision, CorsDecision::Annotate { origin: Some(HeaderValue::from_static("http://example.com")) });
        assert_eq!(decide(&Method::POST, &HeaderMap::new()), CorsDecision::Annotate { origin: None });
    }

    #[test]
    fn preflight_needs_origin_and_request_method() {
        let ok = decide(
            &Method::OPTIONS,
            &headers(&[
                ("origin", "http://example.com"),
                ("access-control-request-method", "POST"),
                ("access-control-request-headers", "authorization"),
            ]),
        );
        assert_eq!(
            ok,
            CorsDecision::Preflight {
                origin: HeaderValue::from_static("http://example.com"),
                allow_headers: Some(HeaderValue::from_static("authorization")),
            }
        );
        assert_eq!(
            decide(&Method::OPTIONS, &headers(&[("origin", "http://example.com")])),
            CorsDecision::InvalidPreflight { origin: Some(HeaderValue::from_static("http://example.com")) }
        );
        assert_eq!(decide(&Method::OPTIONS, &HeaderMap::new()), CorsDecision::InvalidPreflight { origin: None });
    }

    #[test]
    fn preflight_response_lists_methods_and_vary() {
        let response = preflight(HeaderValue::from_static("http://a"), None);
        assert_eq!(response.status(), StatusCode::NO_CONTENT);
        let vary: Vec<_> = response.headers().get_all(header::VARY).iter().collect();
        assert_eq!(vary, vec![VARY_PREFLIGHT]);
        assert_eq!(response.headers().get(header::ACCESS_CONTROL_ALLOW_METHODS).map(HeaderValue::as_bytes), Some(&b"GET,HEAD,POST"[..]));
    }
}
