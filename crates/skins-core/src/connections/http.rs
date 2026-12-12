//! Pure HTTP request/response abstractions and client rules (spec03 §2, Plan C1).
//!
//! No network I/O happens in `skins-core`. Every lookup state machine yields [`HttpStep`]
//! values so the WASM host driver (step 03) can execute non-blocking `wasi:http` calls
//! and timers without stalling the server permit (rule R3).

use std::fmt;

use url::Url;

use crate::error::SkinsError;

/// Default connect/read timeout for Mojang, Ely.by, and Eclipse endpoints (5 s, spec03 §1).
pub const HTTP_TIMEOUT_MOJANG_MS: u32 = 5_000;

/// Timeout for MineSkin v2 `/generate` endpoint (90 s, spec03 §1).
pub const HTTP_TIMEOUT_MINESKIN_MS: u32 = 90_000;

/// Timeout for Axolotl URL decryption endpoint (30 s, spec03 §1).
pub const HTTP_TIMEOUT_AXOLOTL_MS: u32 = 30_000;

/// Timeout for recommendations list and bytebin dump uploads (20 s, spec03 §1).
pub const HTTP_TIMEOUT_SERVICES_MS: u32 = 20_000;

/// Content-Type / Accept value used by all SkinsRestorer HTTP calls (`HttpClient.HttpType.JSON`).
pub const CONTENT_TYPE_JSON: &str = "application/json";

/// Platform identifier embedded in the plugin `User-Agent` header (spec03 §1, Plan C1).
pub const PLUGIN_PLATFORM: &str = "PUMPKIN";

/// Format the plugin `User-Agent` string: `"PumpkinSkins/<version> (PUMPKIN)"`. Java sends
/// `SkinsRestorer/<version> (<platform>)`; the port names itself so the services can tell it apart.
#[must_use]
pub fn plugin_user_agent(version: &str) -> String {
    format!("PumpkinSkins/{version} ({PLUGIN_PLATFORM})")
}

/// HTTP request method (`HttpClient.HttpMethod`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HttpMethod {
    Get,
    Post,
    Put,
    Delete,
}

impl HttpMethod {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Delete => "DELETE",
        }
    }
}

impl fmt::Display for HttpMethod {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Outbound HTTP request emitted by a state machine for the host driver to perform.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: HttpMethod,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
    pub timeout_ms: u32,
}

impl HttpRequest {
    /// Look up a header value by exact name (case-sensitive).
    #[must_use]
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .rfind(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }
}

/// Inbound HTTP response fed back into a state machine by the host driver (`HttpResponse`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl HttpResponse {
    /// Construct a new `HttpResponse`.
    #[must_use]
    pub fn new(status: u16, body: impl Into<String>, headers: Vec<(String, String)>) -> Self {
        Self {
            status,
            headers,
            body: body.into(),
        }
    }

    /// Look up the first header value matching `name` **case-sensitively**.
    ///
    /// Matches Java `Map<String, List<String>>` lookup used by `RateLimitBackoff`
    /// (spec03 §5.5 / §12 Quirk 19: checks `"Retry-After"` then `"retry-after"`).
    #[must_use]
    pub fn header_exact(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    }

    /// Look up `"Retry-After"` then `"retry-after"` matching Java `RateLimitBackoff.parseRetryAfter`.
    #[must_use]
    pub fn retry_after_header(&self) -> Option<&str> {
        self.header_exact("Retry-After")
            .or_else(|| self.header_exact("retry-after"))
    }
}

/// Input event delivered by the host driver to advance a state machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpEvent {
    /// HTTP response received for the previously yielded [`HttpRequest`].
    Response(HttpResponse),
    /// Network/transport failure (connect error, DNS failure, timeout, TLS error).
    TransportError(String),
    /// Timer expired after [`HttpStep::WaitUntil`].
    Wake,
}

/// Step result returned by pure connection and lookup state machines.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpStep<T> {
    /// Driver must issue this HTTP request and resume with [`HttpEvent::Response`]
    /// or [`HttpEvent::TransportError`].
    Request(HttpRequest),
    /// Driver must wait until `now_ms >= wake_at_ms` and resume with [`HttpEvent::Wake`].
    WaitUntil { wake_at_ms: i64 },
    /// Machine completed with final output `T`.
    Done(T),
}

/// Validate and build an [`HttpRequest`] enforcing all spec03 §2.1 client rules:
/// 1. `no_connections == true` → `Err(SkinsError::DataRequest("Connections are disabled."))`
/// 2. Non-HTTPS URL → `Err(SkinsError::DataRequest("Only HTTPS is supported."))`
/// 3. Headers in Java order (later overrides earlier for identical key):
///    - `Accept: application/json`
///    - `User-Agent: <user_agent>`
///    - `extra_headers`
///    - `Content-Type: application/json` (only when `body.is_some()`)
pub fn build_http_request(
    no_connections: bool,
    method: HttpMethod,
    url: &str,
    user_agent: &str,
    extra_headers: &[(String, String)],
    body: Option<String>,
    timeout_ms: u32,
) -> Result<HttpRequest, SkinsError> {
    if no_connections {
        return Err(SkinsError::data_request("Connections are disabled."));
    }

    let parsed = Url::parse(url).map_err(|e| SkinsError::data_request(format!("Invalid URL: {e}")))?;
    if parsed.scheme() != "https" {
        return Err(SkinsError::data_request("Only HTTPS is supported."));
    }

    let mut headers: Vec<(String, String)> = Vec::with_capacity(extra_headers.len() + 3);
    set_header(&mut headers, "Accept", CONTENT_TYPE_JSON);
    set_header(&mut headers, "User-Agent", user_agent);
    for (k, v) in extra_headers {
        set_header(&mut headers, k, v);
    }
    if body.is_some() {
        set_header(&mut headers, "Content-Type", CONTENT_TYPE_JSON);
    }

    Ok(HttpRequest {
        method,
        url: url.to_string(),
        headers,
        body,
        timeout_ms,
    })
}

fn set_header(headers: &mut Vec<(String, String)>, name: &str, value: &str) {
    if let Some((_, existing)) = headers.iter_mut().find(|(k, _)| k == name) {
        existing.clear();
        existing.push_str(value);
    } else {
        headers.push((name.to_string(), value.to_string()));
    }
}

/// Classify an HTTP status code as 2xx success.
#[must_use]
pub const fn is_success_status(status: u16) -> bool {
    status >= 200 && status < 300
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn no_connections_throws_exact_java_message() {
        let err = build_http_request(
            true,
            HttpMethod::Get,
            "https://sessionserver.mojang.com/session/minecraft/profile/abc",
            &plugin_user_agent("0.1.0"),
            &[],
            None,
            HTTP_TIMEOUT_MOJANG_MS,
        )
        .unwrap_err();
        assert_eq!(err, SkinsError::data_request("Connections are disabled."));
    }

    #[test]
    fn non_https_rejected_with_exact_java_message() {
        let err = build_http_request(
            false,
            HttpMethod::Get,
            "http://example.com/skin.png",
            &plugin_user_agent("0.1.0"),
            &[],
            None,
            HTTP_TIMEOUT_MOJANG_MS,
        )
        .unwrap_err();
        assert_eq!(err, SkinsError::data_request("Only HTTPS is supported."));
    }

    #[test]
    fn headers_order_override_and_content_type() {
        let req = build_http_request(
            false,
            HttpMethod::Post,
            "https://api.mineskin.org/v2/generate",
            "SkinsRestorer/MineSkinAPI",
            &[("Authorization".to_string(), "Bearer secret".to_string())],
            Some(r#"{"url":"https://example.com/a.png"}"#.to_string()),
            HTTP_TIMEOUT_MINESKIN_MS,
        )
        .unwrap();

        assert_eq!(req.header("Accept"), Some("application/json"));
        assert_eq!(req.header("User-Agent"), Some("SkinsRestorer/MineSkinAPI"));
        assert_eq!(req.header("Authorization"), Some("Bearer secret"));
        assert_eq!(req.header("Content-Type"), Some("application/json"));
        assert_eq!(req.timeout_ms, 90_000);
    }

    #[test]
    fn get_request_omits_content_type_and_plugin_ua_matches_format() {
        let ua = plugin_user_agent("15.12.7");
        assert_eq!(ua, "PumpkinSkins/15.12.7 (PUMPKIN)");
        let req = build_http_request(
            false,
            HttpMethod::Get,
            "https://eclipse.skinsrestorer.net/mojang/uuid/Notch",
            &ua,
            &[],
            None,
            HTTP_TIMEOUT_MOJANG_MS,
        )
        .unwrap();
        assert_eq!(req.header("Content-Type"), None);
        assert_eq!(req.header("User-Agent"), Some("PumpkinSkins/15.12.7 (PUMPKIN)"));
    }

    #[test]
    fn retry_after_header_matches_exact_two_spellings_quirk19() {
        let r1 = HttpResponse::new(429, "", vec![("Retry-After".into(), "12".into())]);
        assert_eq!(r1.retry_after_header(), Some("12"));

        let r2 = HttpResponse::new(429, "", vec![("retry-after".into(), "7".into())]);
        assert_eq!(r2.retry_after_header(), Some("7"));

        // Quirk 19: other casings like "RETRY-AFTER" are NOT matched by Java's Map lookup.
        let r3 = HttpResponse::new(429, "", vec![("RETRY-AFTER".into(), "5".into())]);
        assert_eq!(r3.retry_after_header(), None);
    }
}
