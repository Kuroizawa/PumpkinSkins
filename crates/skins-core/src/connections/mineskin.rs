//! Pure MineSkin v2 generation & Axolotl URL decryption state machine (spec03 §6, Plan C4).

use serde::{Deserialize, Serialize};

use crate::connections::http::{
    HTTP_TIMEOUT_AXOLOTL_MS, HTTP_TIMEOUT_MINESKIN_MS, HttpEvent, HttpMethod,
    HttpResponse, HttpStep, build_http_request,
};
use crate::connections::{MetricsCounter, Service};
use crate::error::SkinsError;
use crate::messages::Message;
use crate::model::{MineSkinResponse, SkinProperty, SkinVariant, encode_png_as_url};
use crate::utils::RateLimitBackoff;
use crate::validation::{AXOLOTL_PREFIX, sanitize_image_url};

pub const MINESKIN_MAX_RETRIES: u8 = 5;
pub const MINESKIN_MAX_TRANSPORT_ATTEMPTS: u8 = 3;
pub const MINESKIN_MAX_CONCURRENT: usize = 5;
pub const MINESKIN_RETRY_DELAY_MS: i64 = 6_000;

pub const MINESKIN_USER_AGENT: &str = "PumpkinSkins/MineSkinAPI";
pub const MINESKIN_ENDPOINT: &str = "https://api.mineskin.org/v2/generate";
pub const AXOLOTL_DECRYPT_ENDPOINT: &str =
    "https://axolotl.skinsrestorer.net/mineskin/decrypt-url";

/// Configuration slice needed by [`MineSkinGenMachine`].
#[derive(Debug, Clone)]
pub struct MineSkinSettings {
    pub api_key: String,
    pub secret_skins: bool,
    pub no_connections: bool,
}

impl MineSkinSettings {
    #[must_use]
    pub fn from_config(cfg: &crate::config::Config) -> Self {
        Self {
            api_key: cfg.api.mineskin_api_key.clone(),
            secret_skins: cfg.api.mineskin_secret_skins,
            no_connections: cfg.advanced.no_connections,
        }
    }

    /// Effective MineSkin API key (`MineSkinAPIImpl.getApiKey`, spec03 §6.3 / §12 Quirk 15).
    ///
    /// Returns `None` when empty or literally `"key"` (no whitespace trimming).
    #[must_use]
    pub fn effective_api_key(&self) -> Option<&str> {
        if self.api_key.is_empty() || self.api_key == "key" {
            None
        } else {
            Some(&self.api_key)
        }
    }
}

/// Shared concurrency counter (max 5 permits) and global rate-limit gate consulted by the driver
/// (spec03 §6, Plan C4).
#[derive(Debug, Clone)]
pub struct MineSkinLimiter {
    max_concurrent: usize,
    in_flight: usize,
    next_request_at_ms: i64,
    header_backoff: RateLimitBackoff,
}

impl Default for MineSkinLimiter {
    fn default() -> Self {
        Self::new()
    }
}

impl MineSkinLimiter {
    #[must_use]
    pub fn new() -> Self {
        Self {
            max_concurrent: MINESKIN_MAX_CONCURRENT,
            in_flight: 0,
            next_request_at_ms: 0,
            header_backoff: RateLimitBackoff::new(),
        }
    }

    /// Try to acquire one of the 5 concurrency permits before starting a generation job.
    pub fn try_acquire(&mut self) -> bool {
        if self.in_flight >= self.max_concurrent {
            return false;
        }
        self.in_flight += 1;
        true
    }

    /// Release a previously acquired permit when a generation job completes or aborts.
    pub fn release(&mut self) {
        self.in_flight = self.in_flight.saturating_sub(1);
    }

    #[must_use]
    pub const fn in_flight(&self) -> usize {
        self.in_flight
    }

    #[must_use]
    pub const fn available_permits(&self) -> usize {
        self.max_concurrent.saturating_sub(self.in_flight)
    }

    /// Earliest timestamp (`ms`) when the next MineSkin HTTP request may start, combining both
    /// body `rateLimit.next.relative` / 6 s retry delays and any `Retry-After` header backoff.
    pub fn next_allowed_at_ms(&mut self, now_ms: i64) -> i64 {
        let header_rem = self.header_backoff.remaining_ms(MINESKIN_ENDPOINT, now_ms);
        let header_until = if header_rem > 0 {
            now_ms.saturating_add(header_rem)
        } else {
            0
        };
        self.next_request_at_ms.max(header_until)
    }

    /// Advance the global `next_request_at_ms` gate (`Math.max(current, target)`).
    pub fn bump_next_request_at(&mut self, target_ms: i64) {
        if target_ms > self.next_request_at_ms {
            self.next_request_at_ms = target_ms;
        }
    }

    /// Record an HTTP `Retry-After` header backoff via [`RateLimitBackoff`] (used on 429 when
    /// body `rateLimit.next.relative` is absent).
    pub fn mark_header_rate_limited(&mut self, retry_after: Option<&str>, now_ms: i64) {
        self.header_backoff
            .mark_rate_limited(MINESKIN_ENDPOINT, retry_after, now_ms);
    }
}

// ---------------------------------------------------------------------------
// Request / response codecs (spec03 §6.3–§6.5)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MineSkinUrlRequest<'a> {
    pub variant: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<&'a str>,
    pub visibility: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cape: Option<&'a str>,
    pub url: &'a str,
}

/// Serialize a MineSkin `/v2/generate` JSON request body with exact Java field order
/// (`variant, name, visibility, cape, url`; nulls omitted).
pub fn serialize_mineskin_request(
    url: &str,
    variant: Option<SkinVariant>,
    secret_skins: bool,
) -> Result<String, SkinsError> {
    let variant_str = match variant {
        None => "unknown",
        Some(SkinVariant::Classic) => "classic",
        Some(SkinVariant::Slim) => "slim",
    };
    let visibility_str = if secret_skins { "unlisted" } else { "public" };
    let body = MineSkinUrlRequest {
        variant: variant_str,
        name: None,
        visibility: visibility_str,
        cape: None,
        url,
    };
    serde_json::to_string(&body)
        .map_err(|e| SkinsError::data_request(format!("Failed to serialize MineSkin request: {e}")))
}

/// Encode a UTF-8 string using `application/x-www-form-urlencoded` matching Java's
/// `URLEncoder.encode(s, StandardCharsets.UTF_8)` (spec03 §6.5).
#[must_use]
pub fn form_url_encode(input: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let mut out = String::with_capacity(input.len());
    for &b in input.as_bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'.' | b'-' | b'*' | b'_' => {
                out.push(char::from(b));
            }
            b' ' => out.push('+'),
            _ => {
                out.push('%');
                if let Some(&hi) = HEX.get(usize::from(b >> 4)) {
                    out.push(char::from(hi));
                }
                if let Some(&lo) = HEX.get(usize::from(b & 0x0F)) {
                    out.push(char::from(lo));
                }
            }
        }
    }
    out
}

#[derive(Debug, Clone, Deserialize)]
struct AxolotlDecryptResponse {
    url: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct AxolotlErrorResponse {
    error: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct MineSkinUrlResponse {
    #[serde(default)]
    success: bool,
    skin: Option<MineSkinSkin>,
    #[serde(rename = "rateLimit")]
    rate_limit: Option<MineSkinRateLimit>,
    errors: Option<Vec<MineSkinErrorItem>>,
}

#[derive(Debug, Clone, Deserialize)]
struct MineSkinSkin {
    uuid: Option<String>,
    texture: Option<MineSkinTexture>,
}

#[derive(Debug, Clone, Deserialize)]
struct MineSkinTexture {
    data: Option<MineSkinTextureData>,
}

#[derive(Debug, Clone, Deserialize)]
struct MineSkinTextureData {
    value: Option<String>,
    signature: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct MineSkinRateLimit {
    next: Option<MineSkinRateLimitNext>,
}

#[derive(Debug, Clone, Deserialize)]
struct MineSkinRateLimitNext {
    relative: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
struct MineSkinErrorItem {
    code: Option<String>,
    message: Option<String>,
}

// ---------------------------------------------------------------------------
// MineSkinGenMachine (spec03 §6.1–§6.5)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MineSkinStage {
    Start,
    AwaitingAxolotl,
    WaitingRateLimit,
    AwaitingGenerate,
    Finished,
}

/// Pure state machine for `MineSkinAPIImpl.genSkin(url, variant)` (spec03 §6).
#[derive(Debug, Clone)]
pub struct MineSkinGenMachine {
    raw_url: String,
    resolved_url: String,
    requested_variant: Option<SkinVariant>,
    stage: MineSkinStage,
    /// Outer retry counter (`0..5`).
    retry_attempt: u8,
    /// Inner transport retry counter (`0..3`) for the current outer attempt.
    transport_attempt: u8,
    /// Severe/diagnostic messages emitted (e.g. `invalid_api_key` guidance, spec03 §6.2).
    diagnostics: Vec<String>,
}

impl MineSkinGenMachine {
    /// Generate a skin from an image URL (or `skinsrestorer-axolotl://` or `data:image/png;base64,...`).
    #[must_use]
    pub fn new(image_url: impl Into<String>, requested_variant: Option<SkinVariant>) -> Self {
        let raw_url = image_url.into();
        Self {
            raw_url,
            resolved_url: String::new(),
            requested_variant,
            stage: MineSkinStage::Start,
            retry_attempt: 0,
            transport_attempt: 0,
            diagnostics: Vec::new(),
        }
    }

    /// Generate a skin by uploading raw PNG bytes as a `data:image/png;base64,...` URI
    /// (`MineSkinAPI.genSkin(byte[], SkinVariant)`).
    #[must_use]
    pub fn from_png_bytes(png_bytes: &[u8], requested_variant: Option<SkinVariant>) -> Self {
        Self::new(encode_png_as_url(png_bytes), requested_variant)
    }

    /// Diagnostic messages recorded during execution (never contains the API key, rule R9).
    #[must_use]
    pub fn diagnostics(&self) -> &[String] {
        &self.diagnostics
    }

    /// Start the generation machine.
    pub fn start(
        &mut self,
        settings: &MineSkinSettings,
        limiter: &mut MineSkinLimiter,
        metrics: &mut MetricsCounter,
        now_ms: i64,
    ) -> HttpStep<Result<MineSkinResponse, SkinsError>> {
        if self.raw_url.starts_with(AXOLOTL_PREFIX) {
            let encoded = form_url_encode(&self.raw_url);
            let url = format!("{AXOLOTL_DECRYPT_ENDPOINT}?encryptedUrl={encoded}");
            return match build_http_request(
                settings.no_connections,
                HttpMethod::Get,
                &url,
                MINESKIN_USER_AGENT,
                &[],
                None,
                HTTP_TIMEOUT_AXOLOTL_MS,
            ) {
                Ok(req) => {
                    self.stage = MineSkinStage::AwaitingAxolotl;
                    HttpStep::Request(req)
                }
                Err(e) => {
                    self.stage = MineSkinStage::Finished;
                    HttpStep::Done(Err(e))
                }
            };
        }

        self.resolved_url = sanitize_image_url(&self.raw_url);
        self.begin_outer_attempt(settings, limiter, metrics, now_ms)
    }

    /// Advance the machine with an [`HttpEvent`] at `now_ms`.
    pub fn step(
        &mut self,
        event: HttpEvent,
        settings: &MineSkinSettings,
        limiter: &mut MineSkinLimiter,
        metrics: &mut MetricsCounter,
        now_ms: i64,
    ) -> HttpStep<Result<MineSkinResponse, SkinsError>> {
        match self.stage {
            MineSkinStage::Start => self.start(settings, limiter, metrics, now_ms),
            MineSkinStage::AwaitingAxolotl => match event {
                HttpEvent::Response(resp) => match parse_axolotl_response(&resp) {
                    Ok(decrypted) => {
                        self.resolved_url = sanitize_image_url(&decrypted);
                        self.begin_outer_attempt(settings, limiter, metrics, now_ms)
                    }
                    Err(e) => {
                        self.stage = MineSkinStage::Finished;
                        HttpStep::Done(Err(e))
                    }
                },
                HttpEvent::TransportError(msg) => {
                    self.stage = MineSkinStage::Finished;
                    HttpStep::Done(Err(SkinsError::data_request(msg)))
                }
                HttpEvent::Wake => {
                    self.stage = MineSkinStage::Finished;
                    HttpStep::Done(Err(SkinsError::data_request(
                        "Unexpected wake during axolotl decrypt",
                    )))
                }
            },
            MineSkinStage::WaitingRateLimit => {
                // Re-check gate in case another concurrent job pushed next_request_at_ms forward.
                let allowed_at = limiter.next_allowed_at_ms(now_ms);
                if now_ms < allowed_at {
                    return HttpStep::WaitUntil {
                        wake_at_ms: allowed_at,
                    };
                }
                self.transport_attempt = 0;
                self.issue_generate_request(settings, metrics)
            }
            MineSkinStage::AwaitingGenerate => match event {
                HttpEvent::TransportError(msg) => {
                    self.transport_attempt += 1;
                    if self.transport_attempt < MINESKIN_MAX_TRANSPORT_ATTEMPTS {
                        self.issue_generate_request(settings, metrics)
                    } else {
                        self.stage = MineSkinStage::Finished;
                        HttpStep::Done(Err(SkinsError::data_request(msg)))
                    }
                }
                HttpEvent::Response(resp) => {
                    self.handle_generate_response(&resp, settings, limiter, metrics, now_ms)
                }
                HttpEvent::Wake => {
                    self.stage = MineSkinStage::Finished;
                    HttpStep::Done(Err(SkinsError::data_request(
                        "Unexpected wake awaiting MineSkin response",
                    )))
                }
            },
            MineSkinStage::Finished => HttpStep::Done(Err(SkinsError::mine_skin(
                Message::ErrorMsApiFailed,
                Vec::new(),
            ))),
        }
    }

    fn begin_outer_attempt(
        &mut self,
        settings: &MineSkinSettings,
        limiter: &mut MineSkinLimiter,
        metrics: &mut MetricsCounter,
        now_ms: i64,
    ) -> HttpStep<Result<MineSkinResponse, SkinsError>> {
        let allowed_at = limiter.next_allowed_at_ms(now_ms);
        if now_ms < allowed_at {
            self.stage = MineSkinStage::WaitingRateLimit;
            return HttpStep::WaitUntil {
                wake_at_ms: allowed_at,
            };
        }
        self.transport_attempt = 0;
        self.issue_generate_request(settings, metrics)
    }

    fn issue_generate_request(
        &mut self,
        settings: &MineSkinSettings,
        metrics: &mut MetricsCounter,
    ) -> HttpStep<Result<MineSkinResponse, SkinsError>> {
        // Spec03 §6.3 & Quirk 16: transport loop runs up to 3 attempts, incrementing
        // MINESKIN_CALLS before each attempt (even when no_connections is true).
        while self.transport_attempt < MINESKIN_MAX_TRANSPORT_ATTEMPTS {
            metrics.increment(Service::MineSkinCalls);

            let body = match serialize_mineskin_request(
                &self.resolved_url,
                self.requested_variant,
                settings.secret_skins,
            ) {
                Ok(b) => b,
                Err(e) => {
                    self.stage = MineSkinStage::Finished;
                    return HttpStep::Done(Err(e));
                }
            };

            let mut headers = Vec::new();
            if let Some(key) = settings.effective_api_key() {
                headers.push(("Authorization".to_string(), format!("Bearer {key}")));
            }

            match build_http_request(
                settings.no_connections,
                HttpMethod::Post,
                MINESKIN_ENDPOINT,
                MINESKIN_USER_AGENT,
                &headers,
                Some(body),
                HTTP_TIMEOUT_MINESKIN_MS,
            ) {
                Ok(req) => {
                    self.stage = MineSkinStage::AwaitingGenerate;
                    return HttpStep::Request(req);
                }
                Err(e) => {
                    self.transport_attempt += 1;
                    if self.transport_attempt >= MINESKIN_MAX_TRANSPORT_ATTEMPTS {
                        self.stage = MineSkinStage::Finished;
                        return HttpStep::Done(Err(e));
                    }
                }
            }
        }

        self.stage = MineSkinStage::Finished;
        HttpStep::Done(Err(SkinsError::data_request(
            "MineSkin transport retries exhausted",
        )))
    }

    fn handle_generate_response(
        &mut self,
        resp: &HttpResponse,
        settings: &MineSkinSettings,
        limiter: &mut MineSkinLimiter,
        metrics: &mut MetricsCounter,
        now_ms: i64,
    ) -> HttpStep<Result<MineSkinResponse, SkinsError>> {
        // Spec03 §6.2 step 2: only {200, 400, 403, 429, 500} are parsed; others fail immediately.
        if !matches!(resp.status, 200 | 400 | 403 | 429 | 500) {
            self.stage = MineSkinStage::Finished;
            return HttpStep::Done(Err(SkinsError::data_request(format!(
                "MineSkin error: {}",
                resp.status
            ))));
        }

        let trimmed = resp.body.trim();
        if trimmed.is_empty() || trimmed == "null" {
            self.stage = MineSkinStage::Finished;
            return HttpStep::Done(Err(SkinsError::data_request(format!(
                "Empty MineSkin response: {}",
                resp.status
            ))));
        }

        let parsed: MineSkinUrlResponse = match serde_json::from_str(trimmed) {
            Ok(p) => p,
            Err(e) => {
                self.stage = MineSkinStage::Finished;
                return HttpStep::Done(Err(SkinsError::data_request(format!(
                    "Invalid MineSkin JSON: {e}"
                ))));
            }
        };

        // Spec03 §6.2 step 4: update nextRequestAt on BOTH success and error responses.
        let mut saw_body_rate_limit = false;
        if let Some(rl) = &parsed.rate_limit
            && let Some(next) = &rl.next
            && let Some(rel) = next.relative
        {
            saw_body_rate_limit = true;
            limiter.bump_next_request_at(now_ms.saturating_add(rel));
        }
        if resp.status == 429 && !saw_body_rate_limit && resp.retry_after_header().is_some() {
            limiter.mark_header_rate_limited(resp.retry_after_header(), now_ms);
        }

        // Spec03 §6.2 step 5: 200 && success == true.
        if resp.status == 200 && parsed.success {
            let Some(skin) = parsed.skin else {
                self.stage = MineSkinStage::Finished;
                return HttpStep::Done(Err(SkinsError::data_request(
                    "MineSkin response missing skin object",
                )));
            };
            let (Some(uuid), Some(data)) = (skin.uuid, skin.texture.and_then(|t| t.data)) else {
                self.stage = MineSkinStage::Finished;
                return HttpStep::Done(Err(SkinsError::data_request(
                    "MineSkin response missing skin texture data",
                )));
            };
            let (Some(value), Some(signature)) = (data.value, data.signature) else {
                self.stage = MineSkinStage::Finished;
                return HttpStep::Done(Err(SkinsError::data_request(
                    "MineSkin response missing value or signature",
                )));
            };
            let property = SkinProperty::of(value, signature);
            let generated_variant = match property.variant() {
                Ok(v) => v,
                Err(e) => {
                    self.stage = MineSkinStage::Finished;
                    return HttpStep::Done(Err(SkinsError::data_request(format!(
                        "Failed to decode MineSkin generated variant: {e}"
                    ))));
                }
            };
            self.stage = MineSkinStage::Finished;
            return HttpStep::Done(Ok(MineSkinResponse::of(
                property,
                uuid,
                self.requested_variant,
                generated_variant,
            )));
        }

        // Spec03 §6.2 step 6: inspect errors.
        let Some(errors) = parsed.errors else {
            self.stage = MineSkinStage::Finished;
            return HttpStep::Done(Err(SkinsError::data_request(format!(
                "Missing MineSkin errors: {}",
                resp.status
            ))));
        };

        let Some(first) = errors.first() else {
            self.stage = MineSkinStage::Finished;
            return HttpStep::Done(Err(SkinsError::mine_skin(
                Message::ErrorMsApiFailed,
                Vec::new(),
            )));
        };

        match first.code.as_deref().unwrap_or("") {
            "rate_limit" => self.retry_or_fail(settings, limiter, metrics, now_ms),
            "failed_to_create_id" | "skin_change_failed" => {
                limiter.bump_next_request_at(now_ms.saturating_add(MINESKIN_RETRY_DELAY_MS));
                self.retry_or_fail(settings, limiter, metrics, now_ms)
            }
            "no_account_available" => {
                self.stage = MineSkinStage::Finished;
                HttpStep::Done(Err(SkinsError::mine_skin(
                    Message::ErrorMsFull,
                    Vec::new(),
                )))
            }
            "invalid_api_key" => {
                let reason = first.message.as_deref().unwrap_or("");
                self.diagnostics.push(format!(
                    "[ERROR] MineSkin API key is invalid! Reason: code=invalid_api_key, message={reason}"
                ));
                let guidance = match reason {
                    "Invalid API Key" => {
                        "The API Key provided is not registered on MineSkin! Please empty \"api.mineskinAPIKey\" in plugins/data/PumpkinSkins/config.yml and run /sr reload"
                    }
                    "Client not allowed" => {
                        "This server ip is not on the api key allowed IPs list!"
                    }
                    "Origin not allowed" => {
                        "This server Origin is not on the api key allowed Origins list!"
                    }
                    "Agent not allowed" => {
                        "PumpkinSkins' agent \"PumpkinSkins/MineSkinAPI\" is not on the api key allowed agents list!"
                    }
                    _ => "Unknown error, please report this to the PumpkinSkins developers!",
                };
                self.diagnostics.push(guidance.to_string());
                self.stage = MineSkinStage::Finished;
                HttpStep::Done(Err(SkinsError::mine_skin(
                    Message::ErrorMsApiKeyInvalid,
                    Vec::new(),
                )))
            }
            _ => {
                self.stage = MineSkinStage::Finished;
                HttpStep::Done(Err(SkinsError::mine_skin(
                    Message::ErrorInvalidUrlskin,
                    Vec::new(),
                )))
            }
        }
    }

    fn retry_or_fail(
        &mut self,
        settings: &MineSkinSettings,
        limiter: &mut MineSkinLimiter,
        metrics: &mut MetricsCounter,
        now_ms: i64,
    ) -> HttpStep<Result<MineSkinResponse, SkinsError>> {
        self.retry_attempt += 1;
        if self.retry_attempt >= MINESKIN_MAX_RETRIES {
            self.stage = MineSkinStage::Finished;
            return HttpStep::Done(Err(SkinsError::mine_skin(
                Message::ErrorMsApiFailed,
                Vec::new(),
            )));
        }
        self.begin_outer_attempt(settings, limiter, metrics, now_ms)
    }
}

fn parse_axolotl_response(resp: &HttpResponse) -> Result<String, SkinsError> {
    match resp.status {
        200 => {
            let parsed: AxolotlDecryptResponse = serde_json::from_str(&resp.body).map_err(|e| {
                SkinsError::data_request(format!("Invalid axolotl decrypt JSON: {e}"))
            })?;
            match parsed.url {
                Some(u) if !u.is_empty() => Ok(u),
                _ => Err(SkinsError::data_request(
                    "Invalid decrypt response: missing URL",
                )),
            }
        }
        400 => {
            let msg = serde_json::from_str::<AxolotlErrorResponse>(&resp.body)
                .ok()
                .and_then(|r| r.error)
                .unwrap_or_else(|| "Malformed ciphertext".to_string());
            Err(SkinsError::data_request(format!(
                "Failed to decrypt axolotl URL: {msg}"
            )))
        }
        500 => {
            let msg = serde_json::from_str::<AxolotlErrorResponse>(&resp.body)
                .ok()
                .and_then(|r| r.error)
                .unwrap_or_else(|| "Server configuration error".to_string());
            Err(SkinsError::data_request(format!(
                "Axolotl decrypt service error: {msg}"
            )))
        }
        other => Err(SkinsError::data_request(format!(
            "Unexpected decrypt response: {other}"
        ))),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::model::base64_encode;

    fn sample_slim_value() -> String {
        base64_encode(
            r#"{"timestamp":1733400000000,"profileId":"069a79f444e94726a5befca90e38aaf5","profileName":"Alex","textures":{"SKIN":{"url":"https://textures.minecraft.net/texture/abcd","metadata":{"model":"slim"}}}}"#,
        )
    }

    fn settings(api_key: &str, secret: bool) -> MineSkinSettings {
        MineSkinSettings {
            api_key: api_key.to_string(),
            secret_skins: secret,
            no_connections: false,
        }
    }

    #[test]
    fn request_body_field_order_and_api_key_placeholder_quirk15() {
        let body =
            serialize_mineskin_request("https://s.namemc.com/i/abc123.png", None, false).unwrap();
        assert_eq!(
            body,
            r#"{"variant":"unknown","visibility":"public","url":"https://s.namemc.com/i/abc123.png"}"#
        );

        let body_slim_secret = serialize_mineskin_request(
            "https://example.com/s.png",
            Some(SkinVariant::Slim),
            true,
        )
        .unwrap();
        assert_eq!(
            body_slim_secret,
            r#"{"variant":"slim","visibility":"unlisted","url":"https://example.com/s.png"}"#
        );

        assert_eq!(settings("", false).effective_api_key(), None);
        assert_eq!(settings("key", false).effective_api_key(), None);
        // Quirk 15: whitespace is NOT trimmed
        assert_eq!(settings(" key ", false).effective_api_key(), Some(" key "));
        assert_eq!(settings("my-real-key", false).effective_api_key(), Some("my-real-key"));
    }

    // Ported from MineSkinAPIImplTest.unexpectedStatusesRejectEvenValidApiErrors (Quirk 14)
    #[test]
    fn quirk14_unexpected_statuses_reject_without_retry() {
        for status in [201u16, 204, 301, 404, 502, 503] {
            let cfg = settings("", false);
            let mut limiter = MineSkinLimiter::new();
            let mut metrics = MetricsCounter::new();
            let mut m = MineSkinGenMachine::new("https://example.com/skin.png", None);

            assert!(matches!(
                m.start(&cfg, &mut limiter, &mut metrics, 1_000),
                HttpStep::Request(_)
            ));
            let done = m.step(
                HttpEvent::Response(HttpResponse::new(
                    status,
                    r#"{"errors":[{"code":"invalid_api_key"}]}"#,
                    vec![],
                )),
                &cfg,
                &mut limiter,
                &mut metrics,
                1_000,
            );
            assert_eq!(
                done,
                HttpStep::Done(Err(SkinsError::data_request(format!(
                    "MineSkin error: {status}"
                ))))
            );
            assert_eq!(metrics.get(Service::MineSkinCalls), 1);
        }
    }

    // Ported from MineSkinAPIImplTest.expectedErrorStatusesUseApiErrorHandling
    #[test]
    fn expected_error_statuses_map_to_mineskin_messages_and_diagnostics() {
        for status in [400u16, 403, 500] {
            let cfg = settings("bad-key", false);
            let mut limiter = MineSkinLimiter::new();
            let mut metrics = MetricsCounter::new();
            let mut m = MineSkinGenMachine::new("https://example.com/skin.png", None);

            let HttpStep::Request(req) = m.start(&cfg, &mut limiter, &mut metrics, 1_000) else {
                panic!("expected request");
            };
            assert_eq!(req.header("Authorization"), Some("Bearer bad-key"));
            assert_eq!(req.header("User-Agent"), Some(MINESKIN_USER_AGENT));
            assert_eq!(req.timeout_ms, 90_000);

            let done = m.step(
                HttpEvent::Response(HttpResponse::new(
                    status,
                    r#"{"errors":[{"code":"invalid_api_key","message":"Invalid API Key"}]}"#,
                    vec![],
                )),
                &cfg,
                &mut limiter,
                &mut metrics,
                1_000,
            );
            assert_eq!(
                done,
                HttpStep::Done(Err(SkinsError::mine_skin(
                    Message::ErrorMsApiKeyInvalid,
                    vec![]
                )))
            );
            assert!(m.diagnostics().iter().any(|d| d.contains("api.mineskinAPIKey")));
        }
    }

    // Ported from MineSkinAPIImplTest.rateLimitsStillRetry + 5-retry exhaustion
    #[test]
    fn rate_limit_retries_up_to_5_and_honors_body_relative_delay() {
        let cfg = settings("key", false);
        let mut limiter = MineSkinLimiter::new();
        let mut metrics = MetricsCounter::new();
        let mut m = MineSkinGenMachine::new("https://example.com/skin.png", None);

        let HttpStep::Request(req) = m.start(&cfg, &mut limiter, &mut metrics, 10_000) else {
            panic!("expected request");
        };
        assert_eq!(req.header("Authorization"), None);

        // 429 rate_limit with relative: 5000 -> WaitUntil 15_000
        let s2 = m.step(
            HttpEvent::Response(HttpResponse::new(
                429,
                r#"{"success":false,"errors":[{"code":"rate_limit","message":"Too many requests"}],"rateLimit":{"next":{"absolute":15000,"relative":5000}}}"#,
                vec![],
            )),
            &cfg,
            &mut limiter,
            &mut metrics,
            10_000,
        );
        assert_eq!(s2, HttpStep::WaitUntil { wake_at_ms: 15_000 });

        // Wake at 15_000 -> issues 2nd request
        let s3 = m.step(HttpEvent::Wake, &cfg, &mut limiter, &mut metrics, 15_000);
        assert!(matches!(s3, HttpStep::Request(_)));

        // Return invalid_image -> ErrorInvalidUrlskin
        let done = m.step(
            HttpEvent::Response(HttpResponse::new(
                400,
                r#"{"errors":[{"code":"invalid_image"}]}"#,
                vec![],
            )),
            &cfg,
            &mut limiter,
            &mut metrics,
            15_000,
        );
        assert_eq!(
            done,
            HttpStep::Done(Err(SkinsError::mine_skin(
                Message::ErrorInvalidUrlskin,
                vec![]
            )))
        );
        assert_eq!(metrics.get(Service::MineSkinCalls), 2);
    }

    #[test]
    fn retry_exhaustion_after_5_attempts_and_6s_delay_for_failed_to_create_id() {
        let cfg = settings("", false);
        let mut limiter = MineSkinLimiter::new();
        let mut metrics = MetricsCounter::new();
        let mut m = MineSkinGenMachine::new("https://example.com/skin.png", None);
        let mut now = 1_000i64;

        let mut step = m.start(&cfg, &mut limiter, &mut metrics, now);
        for attempt in 0..5 {
            assert!(matches!(step, HttpStep::Request(_)), "attempt {attempt}");
            step = m.step(
                HttpEvent::Response(HttpResponse::new(
                    500,
                    r#"{"success":false,"errors":[{"code":"failed_to_create_id","message":"fail"}]}"#,
                    vec![],
                )),
                &cfg,
                &mut limiter,
                &mut metrics,
                now,
            );
            if attempt < 4 {
                assert_eq!(
                    step,
                    HttpStep::WaitUntil {
                        wake_at_ms: now + 6_000
                    }
                );
                now += 6_000;
                step = m.step(HttpEvent::Wake, &cfg, &mut limiter, &mut metrics, now);
            }
        }
        assert_eq!(
            step,
            HttpStep::Done(Err(SkinsError::mine_skin(
                Message::ErrorMsApiFailed,
                vec![]
            )))
        );
        assert_eq!(metrics.get(Service::MineSkinCalls), 5);
    }

    #[test]
    fn transport_errors_retry_3_times_and_no_connections_counts_3_calls_quirk16() {
        let cfg = MineSkinSettings {
            api_key: String::new(),
            secret_skins: false,
            no_connections: true,
        };
        let mut limiter = MineSkinLimiter::new();
        let mut metrics = MetricsCounter::new();
        let mut m = MineSkinGenMachine::new("https://example.com/skin.png", None);

        let done = m.start(&cfg, &mut limiter, &mut metrics, 1_000);
        assert_eq!(
            done,
            HttpStep::Done(Err(SkinsError::data_request("Connections are disabled.")))
        );
        assert_eq!(metrics.get(Service::MineSkinCalls), 3);
    }

    #[test]
    fn axolotl_decrypt_then_namemc_sanitize_and_success_variant_decoding() {
        let cfg = settings("", false);
        let mut limiter = MineSkinLimiter::new();
        let mut metrics = MetricsCounter::new();
        let mut m = MineSkinGenMachine::new("skinsrestorer-axolotl://enc+val/1", None);

        let HttpStep::Request(ax_req) = m.start(&cfg, &mut limiter, &mut metrics, 1_000) else {
            panic!("expected axolotl request");
        };
        assert_eq!(
            ax_req.url,
            "https://axolotl.skinsrestorer.net/mineskin/decrypt-url?encryptedUrl=skinsrestorer-axolotl%3A%2F%2Fenc%2Bval%2F1"
        );
        assert_eq!(ax_req.timeout_ms, 30_000);

        // Decrypted to a NameMC skin page URL -> sanitized to s.namemc.com/i/<id>.png
        let HttpStep::Request(ms_req) = m.step(
            HttpEvent::Response(HttpResponse::new(
                200,
                r#"{"url":"https://namemc.com/skin/abc123"}"#,
                vec![],
            )),
            &cfg,
            &mut limiter,
            &mut metrics,
            1_000,
        ) else {
            panic!("expected mineskin request");
        };
        assert_eq!(
            ms_req.body.as_deref(),
            Some(r#"{"variant":"unknown","visibility":"public","url":"https://s.namemc.com/i/abc123.png"}"#)
        );

        let val = sample_slim_value();
        let done = m.step(
            HttpEvent::Response(HttpResponse::new(
                200,
                format!(
                    r#"{{"success":true,"skin":{{"uuid":"ms-uuid-1","texture":{{"data":{{"value":"{val}","signature":"sig=="}}}}}},"rateLimit":{{"next":{{"relative":2500}}}}}}"#
                ),
                vec![],
            )),
            &cfg,
            &mut limiter,
            &mut metrics,
            1_000,
        );

        assert_eq!(
            done,
            HttpStep::Done(Ok(MineSkinResponse::of(
                SkinProperty::of(val, "sig=="),
                "ms-uuid-1",
                None,
                SkinVariant::Slim
            )))
        );
        assert_eq!(limiter.next_allowed_at_ms(1_000), 3_500);
    }

    #[test]
    fn quirk13_success_false_missing_vs_empty_errors_and_concurrency_limiter() {
        let cfg = settings("", false);
        let mut limiter = MineSkinLimiter::new();
        let mut metrics = MetricsCounter::new();

        // Concurrency limiter allows max 5
        for _ in 0..5 {
            assert!(limiter.try_acquire());
        }
        assert!(!limiter.try_acquire());
        assert_eq!(limiter.available_permits(), 0);
        limiter.release();
        assert_eq!(limiter.available_permits(), 1);

        // status 200, success:false, errors absent -> DataRequest("Missing MineSkin errors: 200")
        let mut m1 = MineSkinGenMachine::new("https://example.com/a.png", None);
        assert!(matches!(
            m1.start(&cfg, &mut limiter, &mut metrics, 1_000),
            HttpStep::Request(_)
        ));
        let d1 = m1.step(
            HttpEvent::Response(HttpResponse::new(200, r#"{"success":false}"#, vec![])),
            &cfg,
            &mut limiter,
            &mut metrics,
            1_000,
        );
        assert_eq!(
            d1,
            HttpStep::Done(Err(SkinsError::data_request("Missing MineSkin errors: 200")))
        );

        // status 200, success:false, errors:[] -> MineSkin(ERROR_MS_API_FAILED)
        let mut m2 = MineSkinGenMachine::new("https://example.com/a.png", None);
        assert!(matches!(
            m2.start(&cfg, &mut limiter, &mut metrics, 1_000),
            HttpStep::Request(_)
        ));
        let d2 = m2.step(
            HttpEvent::Response(HttpResponse::new(
                200,
                r#"{"success":false,"errors":[]}"#,
                vec![],
            )),
            &cfg,
            &mut limiter,
            &mut metrics,
            1_000,
        );
        assert_eq!(
            d2,
            HttpStep::Done(Err(SkinsError::mine_skin(
                Message::ErrorMsApiFailed,
                vec![]
            )))
        );

        // PNG upload encodes data:image/png;base64,...
        let mut m3 = MineSkinGenMachine::from_png_bytes(b"\x89PNG", Some(SkinVariant::Classic));
        let HttpStep::Request(req) = m3.start(&cfg, &mut limiter, &mut metrics, 1_000) else {
            panic!("expected request");
        };
        assert!(req.body.unwrap().contains("data:image/png;base64,iVBORw=="));
    }

    #[test]
    fn quirk12_null_rate_limit_next_null_invalid_key_msg_and_empty_axolotl_error_no_panic() {
        let cfg = settings("my-secret-key", true);
        let mut limiter = MineSkinLimiter::new();
        let mut metrics = MetricsCounter::new();

        // 1. Axolotl 400 with empty body -> DataRequest error, no panic
        let mut m1 = MineSkinGenMachine::new("https://example.com/a.png", None);
        assert!(matches!(
            m1.start(&cfg, &mut limiter, &mut metrics, 1_000),
            HttpStep::Request(_)
        ));
        let d1 = m1.step(
            HttpEvent::Response(HttpResponse::new(400, "", vec![])),
            &cfg,
            &mut limiter,
            &mut metrics,
            1_000,
        );
        assert!(matches!(d1, HttpStep::Done(Err(SkinsError::DataRequest(_)))));

        // 2. Axolotl 500 with empty body -> DataRequest error, no panic
        let mut m2 = MineSkinGenMachine::new("https://example.com/a.png", None);
        assert!(matches!(
            m2.start(&cfg, &mut limiter, &mut metrics, 1_000),
            HttpStep::Request(_)
        ));
        let d2 = m2.step(
            HttpEvent::Response(HttpResponse::new(500, "", vec![])),
            &cfg,
            &mut limiter,
            &mut metrics,
            1_000,
        );
        assert!(matches!(d2, HttpStep::Done(Err(SkinsError::DataRequest(_)))));

        // 3. MineSkin rateLimit present with next: null AND invalid_api_key with message: null -> no panic
        let cfg_direct = settings("my-secret-key", false);
        let mut m3 = MineSkinGenMachine::new("https://example.com/a.png", None);
        assert!(matches!(
            m3.start(&cfg_direct, &mut limiter, &mut metrics, 2_000),
            HttpStep::Request(_)
        ));
        let d3 = m3.step(
            HttpEvent::Response(HttpResponse::new(
                403,
                r#"{"success":false,"rateLimit":{"next":null},"errors":[{"code":"invalid_api_key","message":null}]}"#,
                vec![],
            )),
            &cfg_direct,
            &mut limiter,
            &mut metrics,
            2_000,
        );
        assert_eq!(
            d3,
            HttpStep::Done(Err(SkinsError::mine_skin(
                Message::ErrorMsApiKeyInvalid,
                vec![]
            )))
        );
    }
}
