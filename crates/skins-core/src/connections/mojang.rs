//! Pure Mojang / Ely.by / Eclipse UUID and profile lookup state machines and JSON codecs
//! (spec03 §4, Plan C2).

use serde::Deserialize;
use uuid::Uuid;

use crate::connections::http::{
    HTTP_TIMEOUT_MOJANG_MS, HttpEvent, HttpMethod, HttpRequest, HttpResponse, HttpStep,
    build_http_request,
};
use crate::connections::{MetricsCounter, Service};
use crate::error::SkinsError;
use crate::model::{MojangSkinDataResult, SkinProperty};
use crate::utils::RateLimitBackoff;
use crate::uuid_utils::{convert_to_dashed, convert_to_no_dashes, format_dashed, try_parse_unique_id};
use crate::validation::invalid_minecraft_username;

pub const UUID_MOJANG_NEW: &str =
    "https://api.minecraftservices.com/minecraft/profile/lookup/bulk/byname";
pub const UUID_MOJANG_LEGACY: &str = "https://api.mojang.com/profiles/minecraft";
pub const UUID_ECLIPSE: &str = "https://eclipse.skinsrestorer.net/mojang/uuid/%playerName%";
pub const UUID_ELYBY: &str = "https://account.ely.by/api/mojang/profiles/%playerName%";

pub const PROFILE_ECLIPSE: &str = "https://eclipse.skinsrestorer.net/mojang/skin/%uuid%";
pub const PROFILE_MOJANG: &str =
    "https://sessionserver.mojang.com/session/minecraft/profile/%uuid%?unsigned=false";
pub const PROFILE_ELYBY: &str = "https://account.ely.by/api/minecraft/session/profile/%uuid%";
pub const PROFILE_ELYBY_SIGNED: &str = "https://skinsystem.ely.by/textures/signed/%playerName%";

/// Configuration and runtime state shared by Mojang/Ely.by/Eclipse lookup machines.
#[derive(Debug, Clone)]
pub struct MojangSettings {
    pub ely_by_enabled: bool,
    pub no_connections: bool,
    pub user_agent: String,
}

impl MojangSettings {
    #[must_use]
    pub fn from_config(cfg: &crate::config::Config, user_agent: impl Into<String>) -> Self {
        Self {
            ely_by_enabled: cfg.api.ely_by_enabled,
            no_connections: cfg.advanced.no_connections,
            user_agent: user_agent.into(),
        }
    }
}

// ---------------------------------------------------------------------------
// Response DTOs & parsers (spec03 §4.4, §4.7, §5.3)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum EclipseCacheState {
    Hit,
    Miss,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct EclipseCacheData {
    pub state: Option<EclipseCacheState>,
    #[serde(rename = "createdAt", default)]
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct EclipseUuidResponse {
    #[serde(rename = "cacheData", default)]
    pub cache_data: Option<EclipseCacheData>,
    #[serde(default)]
    pub exists: bool,
    #[serde(default)]
    pub uuid: Option<Uuid>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MojangUuidResponse {
    pub name: Option<String>,
    pub id: Option<String>,
    pub error: Option<String>,
    #[serde(rename = "errorMessage")]
    pub error_message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MojangBatchUuidEntry {
    pub id: Option<String>,
    pub name: Option<String>,
    pub legacy: Option<bool>,
    pub demo: Option<bool>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MojangPropertyEntry {
    pub name: Option<String>,
    pub value: Option<String>,
    pub signature: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct MojangProfileApiResponse {
    pub id: Option<String>,
    pub name: Option<String>,
    pub properties: Option<Vec<MojangPropertyEntry>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct EclipseSkinProperty {
    pub value: Option<String>,
    pub signature: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct EclipseProfileResponse {
    #[serde(rename = "cacheData", default)]
    pub cache_data: Option<EclipseCacheData>,
    #[serde(default)]
    pub exists: bool,
    #[serde(rename = "skinProperty", default)]
    pub skin_property: Option<EclipseSkinProperty>,
}

/// Parse an Eclipse UUID response body (spec03 §4.4).
pub fn parse_eclipse_uuid_response(resp: &HttpResponse) -> Result<Option<Uuid>, SkinsError> {
    if resp.status != 200 {
        return Err(SkinsError::data_request(format!(
            "Eclipse error: {}",
            resp.status
        )));
    }
    if resp.body.trim().is_empty() || resp.body.trim() == "null" {
        return Err(SkinsError::data_request("Empty Eclipse UUID response"));
    }
    let parsed: EclipseUuidResponse = serde_json::from_str(&resp.body)
        .map_err(|e| SkinsError::data_request(format!("Invalid Eclipse UUID JSON: {e}")))?;
    Ok(parsed.uuid)
}

/// Parse an Ely.by UUID response (spec03 §4.4).
pub fn parse_elyby_uuid_response(resp: &HttpResponse) -> Result<Option<Uuid>, SkinsError> {
    if resp.status == 204 {
        return Ok(None);
    }
    if resp.status != 200 {
        return Err(SkinsError::data_request(format!(
            "Ely.by error: {}",
            resp.status
        )));
    }
    if resp.body.trim().is_empty() || resp.body.trim() == "null" {
        return Ok(None);
    }
    let parsed: MojangUuidResponse = serde_json::from_str(&resp.body)
        .map_err(|e| SkinsError::data_request(format!("Invalid Ely.by UUID JSON: {e}")))?;
    let Some(id) = parsed.id else {
        return Ok(None);
    };
    if id.is_empty() {
        return Ok(None);
    }
    Ok(try_parse_unique_id(&id))
}

/// Parse a Mojang bulk UUID response for `requested_names` (spec03 §5.3–§5.4).
///
/// Updates `backoff` on HTTP 429 and returns one `Option<Uuid>` per requested name in order.
pub fn parse_mojang_batch_uuid_response(
    endpoint: &str,
    requested_names: &[String],
    resp: &HttpResponse,
    backoff: &mut RateLimitBackoff,
    now_ms: i64,
) -> Result<Vec<Option<Uuid>>, SkinsError> {
    if resp.status == 429 {
        backoff.mark_rate_limited(endpoint, resp.retry_after_header(), now_ms);
        return Err(SkinsError::data_request(
            "Please wait a minute before requesting that skin again. (Rate Limited)",
        ));
    }
    if resp.status != 200 || resp.body.is_empty() {
        return Err(SkinsError::data_request(format!(
            "Mojang batch request failed with status: {}",
            resp.status
        )));
    }
    let entries: Vec<MojangBatchUuidEntry> = serde_json::from_str(&resp.body)
        .map_err(|e| SkinsError::data_request(format!("Error parsing batch response: {e}")))?;

    let mut by_lower: std::collections::HashMap<String, Uuid> =
        std::collections::HashMap::with_capacity(entries.len());
    for entry in entries {
        if let (Some(id), Some(name)) = (entry.id, entry.name)
            && let Some(uuid) = convert_to_dashed(&id)
        {
            by_lower.insert(name.to_lowercase(), uuid);
        }
    }

    Ok(requested_names
        .iter()
        .map(|name| by_lower.get(&name.to_lowercase()).copied())
        .collect())
}

/// Parse a Mojang session-server profile response (spec03 §4.7).
///
/// Reproduces `MojangAPIImpl.getProfileMojang`:
/// - 204 or 404 → `Ok(None)`
/// - other `!= 200` → `Err("Mojang error: <status>")`
/// - empty / `null` / missing or empty `properties` → `Ok(None)`
/// - takes `properties[0]` without checking `name == "textures"` (spec03 §12 Quirk 7)
/// - missing or empty `value`/`signature` → `Ok(None)` safely (no NPE)
pub fn parse_mojang_profile_response(resp: &HttpResponse) -> Result<Option<SkinProperty>, SkinsError> {
    if resp.status == 204 || resp.status == 404 {
        return Ok(None);
    }
    if resp.status != 200 {
        return Err(SkinsError::data_request(format!(
            "Mojang error: {}",
            resp.status
        )));
    }
    let trimmed = resp.body.trim();
    if trimmed.is_empty() || trimmed == "null" {
        return Ok(None);
    }
    let parsed: MojangProfileApiResponse = serde_json::from_str(trimmed)
        .map_err(|e| SkinsError::data_request(format!("Invalid Mojang profile JSON: {e}")))?;
    let Some(props) = parsed.properties else {
        return Ok(None);
    };
    let Some(first) = props.first() else {
        return Ok(None);
    };
    let (Some(value), Some(signature)) = (&first.value, &first.signature) else {
        return Ok(None);
    };
    if value.is_empty() || signature.is_empty() {
        return Ok(None);
    }
    Ok(Some(SkinProperty::of(value.clone(), signature.clone())))
}

/// Parse an Eclipse profile response (spec03 §4.7).
pub fn parse_eclipse_profile_response(
    resp: &HttpResponse,
) -> Result<Option<SkinProperty>, SkinsError> {
    if resp.status != 200 {
        return Err(SkinsError::data_request(format!(
            "Eclipse error: {}",
            resp.status
        )));
    }
    let trimmed = resp.body.trim();
    if trimmed.is_empty() || trimmed == "null" {
        return Err(SkinsError::data_request("Empty Eclipse profile response"));
    }
    let parsed: EclipseProfileResponse = serde_json::from_str(trimmed)
        .map_err(|e| SkinsError::data_request(format!("Invalid Eclipse profile JSON: {e}")))?;
    let Some(sp) = parsed.skin_property else {
        return Ok(None);
    };
    let (Some(value), Some(signature)) = (sp.value, sp.signature) else {
        return Err(SkinsError::data_request(
            "Eclipse profile response missing value or signature",
        ));
    };
    Ok(Some(SkinProperty::of(value, signature)))
}

/// Parse Ely.by step 1 profile response (UUID → player name, spec03 §4.7).
pub fn parse_elyby_profile_name_response(resp: &HttpResponse) -> Result<Option<String>, SkinsError> {
    if resp.status == 204 {
        return Ok(None);
    }
    if resp.status != 200 {
        return Err(SkinsError::data_request(format!(
            "Ely.by error: {}",
            resp.status
        )));
    }
    let trimmed = resp.body.trim();
    if trimmed.is_empty() || trimmed == "null" {
        return Ok(None);
    }
    let parsed: MojangProfileApiResponse = serde_json::from_str(trimmed)
        .map_err(|e| SkinsError::data_request(format!("Invalid Ely.by profile JSON: {e}")))?;
    match parsed.name {
        Some(name) if !name.is_empty() => Ok(Some(name)),
        _ => Ok(None),
    }
}

/// Parse Ely.by step 2 signed textures response (spec03 §4.7).
///
/// Unlike Mojang, Ely.by explicitly looks for the first property with `name == "textures"`.
pub fn parse_elyby_signed_response(resp: &HttpResponse) -> Result<Option<SkinProperty>, SkinsError> {
    if resp.status == 204 {
        return Ok(None);
    }
    if resp.status != 200 {
        return Err(SkinsError::data_request(format!(
            "Ely.by error: {}",
            resp.status
        )));
    }
    let trimmed = resp.body.trim();
    if trimmed.is_empty() || trimmed == "null" {
        return Ok(None);
    }
    let parsed: MojangProfileApiResponse = serde_json::from_str(trimmed)
        .map_err(|e| SkinsError::data_request(format!("Invalid Ely.by signed JSON: {e}")))?;
    let Some(props) = parsed.properties else {
        return Ok(None);
    };
    for prop in props {
        if prop.name.as_deref() == Some("textures") {
            let (Some(value), Some(signature)) = (prop.value, prop.signature) else {
                return Ok(None);
            };
            if value.is_empty() || signature.is_empty() {
                return Ok(None);
            }
            return Ok(Some(SkinProperty::of(value, signature)));
        }
    }
    Ok(None)
}

// ---------------------------------------------------------------------------
// Request builders (exact URL formatting, spec03 §1, §4)
// ---------------------------------------------------------------------------

pub fn build_read_url_request(
    settings: &MojangSettings,
    url: &str,
    service: Service,
    metrics: &mut MetricsCounter,
) -> Result<HttpRequest, SkinsError> {
    // Spec03 §4.1: metric incremented BEFORE the request (even if no_connections is true).
    metrics.increment(service);
    build_http_request(
        settings.no_connections,
        HttpMethod::Get,
        url,
        &settings.user_agent,
        &[],
        None,
        HTTP_TIMEOUT_MOJANG_MS,
    )
}

pub fn build_mojang_batch_request(
    settings: &MojangSettings,
    endpoint: &str,
    names: &[String],
    backoff: &mut RateLimitBackoff,
    now_ms: i64,
) -> Result<HttpRequest, SkinsError> {
    if backoff.is_rate_limited(endpoint, now_ms) {
        let remaining_secs = backoff.remaining_ms(endpoint, now_ms) / 1000;
        return Err(SkinsError::data_request(format!(
            "Rate limited, retrying in {remaining_secs} seconds. (Rate Limited)"
        )));
    }
    let body = serde_json::to_string(names)
        .map_err(|e| SkinsError::data_request(format!("Failed to serialize batch names: {e}")))?;
    build_http_request(
        settings.no_connections,
        HttpMethod::Post,
        endpoint,
        &settings.user_agent,
        &[],
        Some(body),
        HTTP_TIMEOUT_MOJANG_MS,
    )
}

#[must_use]
pub fn eclipse_uuid_url(player_name: &str) -> String {
    UUID_ECLIPSE.replace("%playerName%", player_name)
}

#[must_use]
pub fn elyby_uuid_url(player_name: &str) -> String {
    UUID_ELYBY.replace("%playerName%", player_name)
}

#[must_use]
pub fn mojang_profile_url(uuid: Uuid) -> String {
    PROFILE_MOJANG.replace("%uuid%", &convert_to_no_dashes(uuid))
}

#[must_use]
pub fn eclipse_profile_url(uuid: Uuid) -> String {
    // Spec03 §12 Quirk 9: Eclipse uses dashed UUID.
    PROFILE_ECLIPSE.replace("%uuid%", &format_dashed(uuid))
}

#[must_use]
pub fn elyby_profile_url(uuid: Uuid) -> String {
    PROFILE_ELYBY.replace("%uuid%", &convert_to_no_dashes(uuid))
}

#[must_use]
pub fn elyby_signed_url(player_name: &str) -> String {
    PROFILE_ELYBY_SIGNED.replace("%playerName%", player_name)
}

// ---------------------------------------------------------------------------
// UuidLookupMachine (spec03 §4.3)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UuidStage {
    Start,
    AwaitingElyBy,
    AwaitingMojangNew,
    AwaitingMojangLegacy,
    AwaitingEclipse,
    Finished,
}

/// Pure state machine for `MojangAPIImpl.getUUID(playerName)` (spec03 §4.3).
///
/// Order: Ely.by (if enabled; empty continues) → Mojang bulk new (empty authoritative)
/// → Mojang bulk legacy (empty authoritative) → Eclipse (empty authoritative).
#[derive(Debug, Clone)]
pub struct UuidLookupMachine {
    player_name: String,
    stage: UuidStage,
    suppressed: Vec<String>,
}

impl UuidLookupMachine {
    #[must_use]
    pub fn new(player_name: impl Into<String>) -> Self {
        Self {
            player_name: player_name.into(),
            stage: UuidStage::Start,
            suppressed: Vec::new(),
        }
    }

    /// Collected diagnostic errors from failed providers in the chain.
    #[must_use]
    pub fn suppressed_errors(&self) -> &[String] {
        &self.suppressed
    }

    /// Start the machine without an incoming HTTP event.
    pub fn start(
        &mut self,
        settings: &MojangSettings,
        backoff: &mut RateLimitBackoff,
        metrics: &mut MetricsCounter,
        now_ms: i64,
    ) -> HttpStep<Result<Option<Uuid>, SkinsError>> {
        if invalid_minecraft_username(&self.player_name) {
            self.stage = UuidStage::Finished;
            return HttpStep::Done(Ok(None));
        }
        self.advance_from_elyby(settings, backoff, metrics, now_ms)
    }

    /// Feed an [`HttpEvent`] for the in-flight request.
    pub fn step(
        &mut self,
        event: HttpEvent,
        settings: &MojangSettings,
        backoff: &mut RateLimitBackoff,
        metrics: &mut MetricsCounter,
        now_ms: i64,
    ) -> HttpStep<Result<Option<Uuid>, SkinsError>> {
        match self.stage {
            UuidStage::Start => self.start(settings, backoff, metrics, now_ms),
            UuidStage::AwaitingElyBy => match event {
                HttpEvent::Response(resp) => match parse_elyby_uuid_response(&resp) {
                    Ok(Some(uuid)) => {
                        self.stage = UuidStage::Finished;
                        HttpStep::Done(Ok(Some(uuid)))
                    }
                    Ok(None) => self.try_mojang_new(settings, backoff, metrics, now_ms),
                    Err(e) => {
                        self.suppressed.push(e.to_string());
                        self.try_mojang_new(settings, backoff, metrics, now_ms)
                    }
                },
                HttpEvent::TransportError(msg) => {
                    self.suppressed.push(msg);
                    self.try_mojang_new(settings, backoff, metrics, now_ms)
                }
                HttpEvent::Wake => self.try_mojang_new(settings, backoff, metrics, now_ms),
            },
            UuidStage::AwaitingMojangNew => match event {
                HttpEvent::Response(resp) => {
                    metrics.increment(Service::MojangUuid);
                    let names = [self.player_name.clone()];
                    match parse_mojang_batch_uuid_response(
                        UUID_MOJANG_NEW,
                        &names,
                        &resp,
                        backoff,
                        now_ms,
                    ) {
                        Ok(list) => {
                            self.stage = UuidStage::Finished;
                            HttpStep::Done(Ok(list.into_iter().next().flatten()))
                        }
                        Err(e) => {
                            self.suppressed.push(e.to_string());
                            self.try_mojang_legacy(settings, backoff, metrics, now_ms)
                        }
                    }
                }
                HttpEvent::TransportError(msg) => {
                    self.suppressed.push(msg);
                    self.try_mojang_legacy(settings, backoff, metrics, now_ms)
                }
                HttpEvent::Wake => self.try_mojang_legacy(settings, backoff, metrics, now_ms),
            },
            UuidStage::AwaitingMojangLegacy => match event {
                HttpEvent::Response(resp) => {
                    metrics.increment(Service::MojangUuid);
                    let names = [self.player_name.clone()];
                    match parse_mojang_batch_uuid_response(
                        UUID_MOJANG_LEGACY,
                        &names,
                        &resp,
                        backoff,
                        now_ms,
                    ) {
                        Ok(list) => {
                            self.stage = UuidStage::Finished;
                            HttpStep::Done(Ok(list.into_iter().next().flatten()))
                        }
                        Err(e) => {
                            self.suppressed.push(e.to_string());
                            self.try_eclipse(settings, metrics)
                        }
                    }
                }
                HttpEvent::TransportError(msg) => {
                    self.suppressed.push(msg);
                    self.try_eclipse(settings, metrics)
                }
                HttpEvent::Wake => self.try_eclipse(settings, metrics),
            },
            UuidStage::AwaitingEclipse => match event {
                HttpEvent::Response(resp) => match parse_eclipse_uuid_response(&resp) {
                    Ok(opt) => {
                        self.stage = UuidStage::Finished;
                        HttpStep::Done(Ok(opt))
                    }
                    Err(e) => {
                        self.suppressed.push(e.to_string());
                        self.fail_all()
                    }
                },
                HttpEvent::TransportError(msg) => {
                    self.suppressed.push(msg);
                    self.fail_all()
                }
                HttpEvent::Wake => self.fail_all(),
            },
            UuidStage::Finished => self.fail_all(),
        }
    }

    fn advance_from_elyby(
        &mut self,
        settings: &MojangSettings,
        backoff: &mut RateLimitBackoff,
        metrics: &mut MetricsCounter,
        now_ms: i64,
    ) -> HttpStep<Result<Option<Uuid>, SkinsError>> {
        if settings.ely_by_enabled {
            let url = elyby_uuid_url(&self.player_name);
            match build_read_url_request(settings, &url, Service::ElyByUuid, metrics) {
                Ok(req) => {
                    self.stage = UuidStage::AwaitingElyBy;
                    return HttpStep::Request(req);
                }
                Err(e) => self.suppressed.push(e.to_string()),
            }
        }
        self.try_mojang_new(settings, backoff, metrics, now_ms)
    }

    fn try_mojang_new(
        &mut self,
        settings: &MojangSettings,
        backoff: &mut RateLimitBackoff,
        metrics: &mut MetricsCounter,
        now_ms: i64,
    ) -> HttpStep<Result<Option<Uuid>, SkinsError>> {
        let names = [self.player_name.clone()];
        match build_mojang_batch_request(settings, UUID_MOJANG_NEW, &names, backoff, now_ms) {
            Ok(req) => {
                self.stage = UuidStage::AwaitingMojangNew;
                HttpStep::Request(req)
            }
            Err(e) => {
                self.suppressed.push(e.to_string());
                self.try_mojang_legacy(settings, backoff, metrics, now_ms)
            }
        }
    }

    fn try_mojang_legacy(
        &mut self,
        settings: &MojangSettings,
        backoff: &mut RateLimitBackoff,
        metrics: &mut MetricsCounter,
        now_ms: i64,
    ) -> HttpStep<Result<Option<Uuid>, SkinsError>> {
        let names = [self.player_name.clone()];
        match build_mojang_batch_request(settings, UUID_MOJANG_LEGACY, &names, backoff, now_ms) {
            Ok(req) => {
                self.stage = UuidStage::AwaitingMojangLegacy;
                HttpStep::Request(req)
            }
            Err(e) => {
                self.suppressed.push(e.to_string());
                self.try_eclipse(settings, metrics)
            }
        }
    }

    fn try_eclipse(
        &mut self,
        settings: &MojangSettings,
        metrics: &mut MetricsCounter,
    ) -> HttpStep<Result<Option<Uuid>, SkinsError>> {
        let url = eclipse_uuid_url(&self.player_name);
        match build_read_url_request(settings, &url, Service::EclipseUuid, metrics) {
            Ok(req) => {
                self.stage = UuidStage::AwaitingEclipse;
                HttpStep::Request(req)
            }
            Err(e) => {
                self.suppressed.push(e.to_string());
                self.fail_all()
            }
        }
    }

    fn fail_all(&mut self) -> HttpStep<Result<Option<Uuid>, SkinsError>> {
        self.stage = UuidStage::Finished;
        HttpStep::Done(Err(SkinsError::data_request(format!(
            "Failed to get UUID for player: {}",
            self.player_name
        ))))
    }
}

// ---------------------------------------------------------------------------
// ProfileLookupMachine & FreshProfileLookupMachine (spec03 §4.5–§4.7)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProfileStage {
    Start,
    AwaitingElyByProfile,
    AwaitingElyBySigned,
    AwaitingMojang,
    AwaitingEclipse,
    Finished,
}

/// Pure state machine for `MojangAPIImpl.getProfile(uuid)` (spec03 §4.5) and
/// `MojangAPIImpl.getProfileFresh(uuid)` (spec03 §4.6).
#[derive(Debug, Clone)]
pub struct ProfileLookupMachine {
    uuid: Uuid,
    fresh: bool,
    stage: ProfileStage,
}

impl ProfileLookupMachine {
    /// Standard fallback chain: Ely.by (if enabled) → Mojang → Eclipse.
    #[must_use]
    pub fn new(uuid: Uuid) -> Self {
        Self {
            uuid,
            fresh: false,
            stage: ProfileStage::Start,
        }
    }

    /// Fresh profile lookup (`/skin update`): Ely.by (if enabled, errors propagate) → Mojang
    /// (errors propagate). No Eclipse fallback (spec03 §4.6 / §12 Quirk 18).
    #[must_use]
    pub fn fresh(uuid: Uuid) -> Self {
        Self {
            uuid,
            fresh: true,
            stage: ProfileStage::Start,
        }
    }

    pub fn start(
        &mut self,
        settings: &MojangSettings,
        metrics: &mut MetricsCounter,
    ) -> HttpStep<Result<Option<SkinProperty>, SkinsError>> {
        if settings.ely_by_enabled {
            let url = elyby_profile_url(self.uuid);
            match build_read_url_request(settings, &url, Service::ElyByProfile, metrics) {
                Ok(req) => {
                    self.stage = ProfileStage::AwaitingElyByProfile;
                    return HttpStep::Request(req);
                }
                Err(e) => {
                    if self.fresh {
                        self.stage = ProfileStage::Finished;
                        return HttpStep::Done(Err(e));
                    }
                }
            }
        }
        self.try_mojang(settings, metrics)
    }

    pub fn step(
        &mut self,
        event: HttpEvent,
        settings: &MojangSettings,
        metrics: &mut MetricsCounter,
    ) -> HttpStep<Result<Option<SkinProperty>, SkinsError>> {
        match self.stage {
            ProfileStage::Start => self.start(settings, metrics),
            ProfileStage::AwaitingElyByProfile => match event {
                HttpEvent::Response(resp) => match parse_elyby_profile_name_response(&resp) {
                    Ok(Some(name)) => {
                        if invalid_minecraft_username(&name) {
                            return self.try_mojang(settings, metrics);
                        }
                        let url = elyby_signed_url(&name);
                        match build_read_url_request(settings, &url, Service::ElyByProfile, metrics)
                        {
                            Ok(req) => {
                                self.stage = ProfileStage::AwaitingElyBySigned;
                                HttpStep::Request(req)
                            }
                            Err(e) => {
                                if self.fresh {
                                    self.stage = ProfileStage::Finished;
                                    HttpStep::Done(Err(e))
                                } else {
                                    self.try_mojang(settings, metrics)
                                }
                            }
                        }
                    }
                    Ok(None) => self.try_mojang(settings, metrics),
                    Err(e) => {
                        if self.fresh {
                            self.stage = ProfileStage::Finished;
                            HttpStep::Done(Err(e))
                        } else {
                            self.try_mojang(settings, metrics)
                        }
                    }
                },
                HttpEvent::TransportError(msg) => {
                    if self.fresh {
                        self.stage = ProfileStage::Finished;
                        HttpStep::Done(Err(SkinsError::data_request(msg)))
                    } else {
                        self.try_mojang(settings, metrics)
                    }
                }
                HttpEvent::Wake => self.try_mojang(settings, metrics),
            },
            ProfileStage::AwaitingElyBySigned => match event {
                HttpEvent::Response(resp) => match parse_elyby_signed_response(&resp) {
                    Ok(Some(prop)) => {
                        self.stage = ProfileStage::Finished;
                        HttpStep::Done(Ok(Some(prop)))
                    }
                    Ok(None) => self.try_mojang(settings, metrics),
                    Err(e) => {
                        if self.fresh {
                            self.stage = ProfileStage::Finished;
                            HttpStep::Done(Err(e))
                        } else {
                            self.try_mojang(settings, metrics)
                        }
                    }
                },
                HttpEvent::TransportError(msg) => {
                    if self.fresh {
                        self.stage = ProfileStage::Finished;
                        HttpStep::Done(Err(SkinsError::data_request(msg)))
                    } else {
                        self.try_mojang(settings, metrics)
                    }
                }
                HttpEvent::Wake => self.try_mojang(settings, metrics),
            },
            ProfileStage::AwaitingMojang => match event {
                HttpEvent::Response(resp) => match parse_mojang_profile_response(&resp) {
                    Ok(opt) => {
                        self.stage = ProfileStage::Finished;
                        HttpStep::Done(Ok(opt))
                    }
                    Err(e) => {
                        if self.fresh {
                            self.stage = ProfileStage::Finished;
                            HttpStep::Done(Err(e))
                        } else {
                            self.try_eclipse(settings, metrics)
                        }
                    }
                },
                HttpEvent::TransportError(msg) => {
                    if self.fresh {
                        self.stage = ProfileStage::Finished;
                        HttpStep::Done(Err(SkinsError::data_request(msg)))
                    } else {
                        self.try_eclipse(settings, metrics)
                    }
                }
                HttpEvent::Wake => {
                    if self.fresh {
                        self.stage = ProfileStage::Finished;
                        HttpStep::Done(Err(SkinsError::data_request("Unexpected wake")))
                    } else {
                        self.try_eclipse(settings, metrics)
                    }
                }
            },
            ProfileStage::AwaitingEclipse => match event {
                HttpEvent::Response(resp) => match parse_eclipse_profile_response(&resp) {
                    Ok(opt) => {
                        self.stage = ProfileStage::Finished;
                        HttpStep::Done(Ok(opt))
                    }
                    Err(_) => self.fail_all(),
                },
                HttpEvent::TransportError(_) | HttpEvent::Wake => self.fail_all(),
            },
            ProfileStage::Finished => self.fail_all(),
        }
    }

    fn try_mojang(
        &mut self,
        settings: &MojangSettings,
        metrics: &mut MetricsCounter,
    ) -> HttpStep<Result<Option<SkinProperty>, SkinsError>> {
        let url = mojang_profile_url(self.uuid);
        match build_read_url_request(settings, &url, Service::MojangProfile, metrics) {
            Ok(req) => {
                self.stage = ProfileStage::AwaitingMojang;
                HttpStep::Request(req)
            }
            Err(e) => {
                if self.fresh {
                    self.stage = ProfileStage::Finished;
                    HttpStep::Done(Err(e))
                } else {
                    self.try_eclipse(settings, metrics)
                }
            }
        }
    }

    fn try_eclipse(
        &mut self,
        settings: &MojangSettings,
        metrics: &mut MetricsCounter,
    ) -> HttpStep<Result<Option<SkinProperty>, SkinsError>> {
        let url = eclipse_profile_url(self.uuid);
        match build_read_url_request(settings, &url, Service::EclipseProfile, metrics) {
            Ok(req) => {
                self.stage = ProfileStage::AwaitingEclipse;
                HttpStep::Request(req)
            }
            Err(_) => self.fail_all(),
        }
    }

    fn fail_all(&mut self) -> HttpStep<Result<Option<SkinProperty>, SkinsError>> {
        self.stage = ProfileStage::Finished;
        HttpStep::Done(Err(SkinsError::data_request(format!(
            "Failed to get profile for player: {}",
            format_dashed(self.uuid)
        ))))
    }
}

// ---------------------------------------------------------------------------
// MojangSkinLookupMachine (`MojangAPIImpl.getSkin`, spec03 §4.2)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
enum SkinLookupState {
    Start {
        input: String,
    },
    ResolvingUuid(UuidLookupMachine),
    ResolvingProfile {
        uuid: Uuid,
        machine: ProfileLookupMachine,
    },
    Finished,
}

/// Pure state machine for `MojangAPIImpl.getSkin(nameOrUniqueId)` (spec03 §4.2).
///
/// Shortcuts directly to profile lookup whenever `try_parse_unique_id(input)` succeeds
/// (including Java's lenient UUID syntax such as `"1-2-3-4-5"`, spec03 §12 Quirk 10).
#[derive(Debug, Clone)]
pub struct MojangSkinLookupMachine {
    state: SkinLookupState,
}

impl MojangSkinLookupMachine {
    #[must_use]
    pub fn new(name_or_uuid: impl Into<String>) -> Self {
        Self {
            state: SkinLookupState::Start {
                input: name_or_uuid.into(),
            },
        }
    }

    pub fn start(
        &mut self,
        settings: &MojangSettings,
        backoff: &mut RateLimitBackoff,
        metrics: &mut MetricsCounter,
        now_ms: i64,
    ) -> HttpStep<Result<Option<MojangSkinDataResult>, SkinsError>> {
        let input = match &self.state {
            SkinLookupState::Start { input } => input.clone(),
            _ => return HttpStep::Done(Ok(None)),
        };

        let uuid_parse = try_parse_unique_id(&input);
        if invalid_minecraft_username(&input) && uuid_parse.is_none() {
            self.state = SkinLookupState::Finished;
            return HttpStep::Done(Ok(None));
        }

        if let Some(uuid) = uuid_parse {
            let mut machine = ProfileLookupMachine::new(uuid);
            let step = machine.start(settings, metrics);
            return self.handle_profile_step(uuid, machine, step);
        }

        let mut machine = UuidLookupMachine::new(input);
        let step = machine.start(settings, backoff, metrics, now_ms);
        self.handle_uuid_step(machine, step, settings, metrics)
    }

    pub fn step(
        &mut self,
        event: HttpEvent,
        settings: &MojangSettings,
        backoff: &mut RateLimitBackoff,
        metrics: &mut MetricsCounter,
        now_ms: i64,
    ) -> HttpStep<Result<Option<MojangSkinDataResult>, SkinsError>> {
        let current = std::mem::replace(&mut self.state, SkinLookupState::Finished);
        match current {
            SkinLookupState::Start { input } => {
                self.state = SkinLookupState::Start { input };
                self.start(settings, backoff, metrics, now_ms)
            }
            SkinLookupState::ResolvingUuid(mut machine) => {
                let step = machine.step(event, settings, backoff, metrics, now_ms);
                self.handle_uuid_step(machine, step, settings, metrics)
            }
            SkinLookupState::ResolvingProfile { uuid, mut machine } => {
                let step = machine.step(event, settings, metrics);
                self.handle_profile_step(uuid, machine, step)
            }
            SkinLookupState::Finished => HttpStep::Done(Ok(None)),
        }
    }

    fn handle_uuid_step(
        &mut self,
        machine: UuidLookupMachine,
        step: HttpStep<Result<Option<Uuid>, SkinsError>>,
        settings: &MojangSettings,
        metrics: &mut MetricsCounter,
    ) -> HttpStep<Result<Option<MojangSkinDataResult>, SkinsError>> {
        match step {
            HttpStep::Request(req) => {
                self.state = SkinLookupState::ResolvingUuid(machine);
                HttpStep::Request(req)
            }
            HttpStep::WaitUntil { wake_at_ms } => {
                self.state = SkinLookupState::ResolvingUuid(machine);
                HttpStep::WaitUntil { wake_at_ms }
            }
            HttpStep::Done(Ok(Some(uuid))) => {
                let mut profile_machine = ProfileLookupMachine::new(uuid);
                let pstep = profile_machine.start(settings, metrics);
                self.handle_profile_step(uuid, profile_machine, pstep)
            }
            HttpStep::Done(Ok(None)) => {
                self.state = SkinLookupState::Finished;
                HttpStep::Done(Ok(None))
            }
            HttpStep::Done(Err(e)) => {
                self.state = SkinLookupState::Finished;
                HttpStep::Done(Err(e))
            }
        }
    }

    fn handle_profile_step(
        &mut self,
        uuid: Uuid,
        machine: ProfileLookupMachine,
        step: HttpStep<Result<Option<SkinProperty>, SkinsError>>,
    ) -> HttpStep<Result<Option<MojangSkinDataResult>, SkinsError>> {
        match step {
            HttpStep::Request(req) => {
                self.state = SkinLookupState::ResolvingProfile { uuid, machine };
                HttpStep::Request(req)
            }
            HttpStep::WaitUntil { wake_at_ms } => {
                self.state = SkinLookupState::ResolvingProfile { uuid, machine };
                HttpStep::WaitUntil { wake_at_ms }
            }
            HttpStep::Done(Ok(Some(prop))) => {
                self.state = SkinLookupState::Finished;
                HttpStep::Done(Ok(Some(MojangSkinDataResult::of(uuid, prop))))
            }
            HttpStep::Done(Ok(None)) => {
                self.state = SkinLookupState::Finished;
                HttpStep::Done(Ok(None))
            }
            HttpStep::Done(Err(e)) => {
                self.state = SkinLookupState::Finished;
                HttpStep::Done(Err(e))
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::connections::http::plugin_user_agent;

    fn default_settings(ely_by: bool) -> MojangSettings {
        MojangSettings {
            ely_by_enabled: ely_by,
            no_connections: false,
            user_agent: plugin_user_agent("0.1.0"),
        }
    }

    fn notch_uuid() -> Uuid {
        Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap()
    }

    // Golden JSON parsing tests from spec03 §4.4, §4.7, §5.3
    #[test]
    fn golden_parse_eclipse_uuid_found_and_not_found() {
        let found = HttpResponse::new(
            200,
            r#"{"cacheData":{"state":"HIT","createdAt":1733400000},"exists":true,"uuid":"069a79f4-44e9-4726-a5be-fca90e38aaf5"}"#,
            vec![],
        );
        assert_eq!(parse_eclipse_uuid_response(&found).unwrap(), Some(notch_uuid()));

        let missing = HttpResponse::new(
            200,
            r#"{"cacheData":{"state":"MISS","createdAt":1733400000},"exists":false,"uuid":null}"#,
            vec![],
        );
        assert_eq!(parse_eclipse_uuid_response(&missing).unwrap(), None);
    }

    #[test]
    fn golden_parse_elyby_uuid_and_204() {
        let found = HttpResponse::new(
            200,
            r#"{"id":"0a1b2c3d4e5f60718293a4b5c6d7e8f9","name":"ErickSkrauch"}"#,
            vec![],
        );
        assert_eq!(
            parse_elyby_uuid_response(&found).unwrap(),
            Some(Uuid::parse_str("0a1b2c3d-4e5f-6071-8293-a4b5c6d7e8f9").unwrap())
        );

        let not_found = HttpResponse::new(204, "", vec![]);
        assert_eq!(parse_elyby_uuid_response(&not_found).unwrap(), None);
    }

    #[test]
    fn golden_parse_mojang_batch_response() {
        let resp = HttpResponse::new(
            200,
            r#"[{"id":"069a79f444e94726a5befca90e38aaf5","name":"Notch"},{"id":"853c80ef3c3749fdaa49938b674adae6","name":"jeb_"}]"#,
            vec![],
        );
        let mut backoff = RateLimitBackoff::new();
        let names = vec!["notch".to_string(), "ghost".to_string(), "JEB_".to_string()];
        let out = parse_mojang_batch_uuid_response(
            UUID_MOJANG_NEW,
            &names,
            &resp,
            &mut backoff,
            1_000,
        )
        .unwrap();
        assert_eq!(out.len(), 3);
        assert_eq!(out[0], Some(notch_uuid()));
        assert_eq!(out[1], None);
        assert_eq!(
            out[2],
            Some(Uuid::parse_str("853c80ef-3c37-49fd-aa49-938b674adae6").unwrap())
        );
    }

    #[test]
    fn golden_parse_mojang_and_eclipse_profiles() {
        let mojang = HttpResponse::new(
            200,
            r#"{"id":"069a79f444e94726a5befca90e38aaf5","name":"Notch","properties":[{"name":"textures","value":"ewogICJ0aW1lc3RhbXAiIDog","signature":"Q2pV=="}]}"#,
            vec![],
        );
        assert_eq!(
            parse_mojang_profile_response(&mojang).unwrap(),
            Some(SkinProperty::of("ewogICJ0aW1lc3RhbXAiIDog", "Q2pV=="))
        );

        // Quirk 7: Mojang takes properties[0] without checking name == "textures"
        let non_textures = HttpResponse::new(
            200,
            r#"{"id":"069a79f444e94726a5befca90e38aaf5","name":"Notch","properties":[{"name":"other","value":"v","signature":"s"}]}"#,
            vec![],
        );
        assert_eq!(
            parse_mojang_profile_response(&non_textures).unwrap(),
            Some(SkinProperty::of("v", "s"))
        );

        // Empty bodies from MojangAPIImplTest.emptyProfileBodiesAreSafe
        for body in ["", "null", "{}", r#"{"properties":[]}"#] {
            let r = HttpResponse::new(200, body, vec![]);
            assert_eq!(parse_mojang_profile_response(&r).unwrap(), None);
        }

        let eclipse = HttpResponse::new(
            200,
            r#"{"cacheData":{"state":"MISS","createdAt":1733400000},"exists":true,"skinProperty":{"value":"ewogICJ0aW1l","signature":"abc=="}}"#,
            vec![],
        );
        assert_eq!(
            parse_eclipse_profile_response(&eclipse).unwrap(),
            Some(SkinProperty::of("ewogICJ0aW1l", "abc=="))
        );
    }

    // Ported from MojangAPIImplTest: missing profiles (204, 404) do NOT fall back (spec03 §12 Quirk 1)
    #[test]
    fn quirk1_missing_profile_204_404_stops_chain() {
        for status in [204u16, 404] {
            let settings = default_settings(false);
            let mut metrics = MetricsCounter::new();
            let mut m = ProfileLookupMachine::new(notch_uuid());
            let step = m.start(&settings, &mut metrics);
            match step {
                HttpStep::Request(req) => {
                    assert_eq!(
                        req.url,
                        "https://sessionserver.mojang.com/session/minecraft/profile/069a79f444e94726a5befca90e38aaf5?unsigned=false"
                    );
                }
                other => panic!("expected request, got {other:?}"),
            }
            let done = m.step(
                HttpEvent::Response(HttpResponse::new(status, "", vec![])),
                &settings,
                &mut metrics,
            );
            assert_eq!(done, HttpStep::Done(Ok(None)));
            assert_eq!(metrics.get(Service::MojangProfile), 1);
            assert_eq!(metrics.get(Service::EclipseProfile), 0);
        }
    }

    // Ported from MojangAPIImplTest: unexpected statuses trigger fallback to Eclipse (dashed UUID, Quirk 9)
    #[test]
    fn unexpected_profile_status_falls_back_to_eclipse_with_dashed_uuid() {
        for status in [201u16, 301, 304, 400, 403, 429, 500, 503] {
            let settings = default_settings(false);
            let mut metrics = MetricsCounter::new();
            let mut m = ProfileLookupMachine::new(notch_uuid());
            assert!(matches!(m.start(&settings, &mut metrics), HttpStep::Request(_)));
            let step2 = m.step(
                HttpEvent::Response(HttpResponse::new(status, "{}", vec![])),
                &settings,
                &mut metrics,
            );
            match step2 {
                HttpStep::Request(req) => {
                    assert_eq!(
                        req.url,
                        "https://eclipse.skinsrestorer.net/mojang/skin/069a79f4-44e9-4726-a5be-fca90e38aaf5"
                    );
                }
                other => panic!("expected eclipse request for status {status}, got {other:?}"),
            }
            let done = m.step(
                HttpEvent::Response(HttpResponse::new(
                    200,
                    r#"{"skinProperty":{"value":"texture","signature":"signature"}}"#,
                    vec![],
                )),
                &settings,
                &mut metrics,
            );
            assert_eq!(
                done,
                HttpStep::Done(Ok(Some(SkinProperty::of("texture", "signature"))))
            );
        }
    }

    // Ported from MojangAPIImplTest & spec03 §12 Quirk 18: fresh profile propagates errors, no Eclipse fallback
    #[test]
    fn quirk18_fresh_profile_propagates_errors_without_eclipse_fallback() {
        for status in [301u16, 429, 500] {
            let settings = default_settings(false);
            let mut metrics = MetricsCounter::new();
            let mut m = ProfileLookupMachine::fresh(notch_uuid());
            assert!(matches!(m.start(&settings, &mut metrics), HttpStep::Request(_)));
            let done = m.step(
                HttpEvent::Response(HttpResponse::new(status, "{}", vec![])),
                &settings,
                &mut metrics,
            );
            assert!(matches!(done, HttpStep::Done(Err(SkinsError::DataRequest(_)))));
            assert_eq!(metrics.get(Service::EclipseProfile), 0);
        }

        // Also Ely.by error propagates in fresh mode
        let settings = default_settings(true);
        let mut metrics = MetricsCounter::new();
        let mut m = ProfileLookupMachine::fresh(notch_uuid());
        assert!(matches!(m.start(&settings, &mut metrics), HttpStep::Request(_)));
        let done = m.step(
            HttpEvent::Response(HttpResponse::new(500, "", vec![])),
            &settings,
            &mut metrics,
        );
        assert!(matches!(done, HttpStep::Done(Err(SkinsError::DataRequest(_)))));
        assert_eq!(metrics.get(Service::MojangProfile), 0);
    }

    #[test]
    fn quirk1_uuid_not_found_on_mojang_stops_chain_while_elyby_empty_continues() {
        let settings = default_settings(true);
        let mut backoff = RateLimitBackoff::new();
        let mut metrics = MetricsCounter::new();
        let mut m = UuidLookupMachine::new("GhostPlayer");

        // 1. Ely.by requested first
        let s1 = m.start(&settings, &mut backoff, &mut metrics, 1_000);
        match s1 {
            HttpStep::Request(req) => {
                assert_eq!(req.url, "https://account.ely.by/api/mojang/profiles/GhostPlayer");
            }
            other => panic!("expected elyby request, got {other:?}"),
        }

        // Ely.by returns 204 (not found) -> MUST continue to Mojang new
        let s2 = m.step(
            HttpEvent::Response(HttpResponse::new(204, "", vec![])),
            &settings,
            &mut backoff,
            &mut metrics,
            1_000,
        );
        match s2 {
            HttpStep::Request(req) => {
                assert_eq!(req.url, UUID_MOJANG_NEW);
                assert_eq!(req.body.as_deref(), Some(r#"["GhostPlayer"]"#));
            }
            other => panic!("expected mojang new request, got {other:?}"),
        }

        // Mojang new returns [] (not found) -> authoritative, stops chain (no legacy/eclipse)!
        let done = m.step(
            HttpEvent::Response(HttpResponse::new(200, "[]", vec![])),
            &settings,
            &mut backoff,
            &mut metrics,
            1_000,
        );
        assert_eq!(done, HttpStep::Done(Ok(None)));
        assert_eq!(metrics.get(Service::EclipseUuid), 0);
    }

    #[test]
    fn uuid_chain_429_rate_limit_falls_through_legacy_to_eclipse() {
        let settings = default_settings(false);
        let mut backoff = RateLimitBackoff::new();
        let mut metrics = MetricsCounter::new();
        let mut m = UuidLookupMachine::new("Notch");

        // 1. Mojang new
        assert!(matches!(
            m.start(&settings, &mut backoff, &mut metrics, 10_000),
            HttpStep::Request(ref r) if r.url == UUID_MOJANG_NEW
        ));

        // 429 on new -> marks backoff and falls through to legacy
        let s2 = m.step(
            HttpEvent::Response(HttpResponse::new(
                429,
                "",
                vec![("Retry-After".into(), "30".into())],
            )),
            &settings,
            &mut backoff,
            &mut metrics,
            10_000,
        );
        assert!(backoff.is_rate_limited(UUID_MOJANG_NEW, 10_000));
        assert!(matches!(s2, HttpStep::Request(ref r) if r.url == UUID_MOJANG_LEGACY));

        // 500 on legacy -> falls through to Eclipse
        let s3 = m.step(
            HttpEvent::Response(HttpResponse::new(500, "", vec![])),
            &settings,
            &mut backoff,
            &mut metrics,
            10_000,
        );
        assert!(matches!(
            s3,
            HttpStep::Request(ref r) if r.url == "https://eclipse.skinsrestorer.net/mojang/uuid/Notch"
        ));

        // Eclipse succeeds
        let done = m.step(
            HttpEvent::Response(HttpResponse::new(
                200,
                r#"{"exists":true,"uuid":"069a79f4-44e9-4726-a5be-fca90e38aaf5"}"#,
                vec![],
            )),
            &settings,
            &mut backoff,
            &mut metrics,
            10_000,
        );
        assert_eq!(done, HttpStep::Done(Ok(Some(notch_uuid()))));

        // Second lookup during backoff skips Mojang new immediately and hits legacy first!
        let mut m2 = UuidLookupMachine::new("Notch");
        let s_next = m2.start(&settings, &mut backoff, &mut metrics, 15_000);
        assert!(matches!(s_next, HttpStep::Request(ref r) if r.url == UUID_MOJANG_LEGACY));
    }

    #[test]
    fn quirk16_no_connections_fails_all_uuid_providers_with_final_message() {
        let settings = MojangSettings {
            ely_by_enabled: true,
            no_connections: true,
            user_agent: plugin_user_agent("0.1.0"),
        };
        let mut backoff = RateLimitBackoff::new();
        let mut metrics = MetricsCounter::new();
        let mut m = UuidLookupMachine::new("Notch");

        let done = m.start(&settings, &mut backoff, &mut metrics, 1_000);
        assert_eq!(
            done,
            HttpStep::Done(Err(SkinsError::data_request(
                "Failed to get UUID for player: Notch"
            )))
        );
        // readURL incremented ElyByUuid and EclipseUuid before no_connections check (Quirk 22)
        assert_eq!(metrics.get(Service::ElyByUuid), 1);
        assert_eq!(metrics.get(Service::EclipseUuid), 1);
        assert_eq!(metrics.get(Service::MojangUuid), 0);
    }

    #[test]
    fn quirk10_empty_name_is_valid_and_lenient_uuid_shortcuts_get_skin() {
        let settings = default_settings(false);
        let mut backoff = RateLimitBackoff::new();
        let mut metrics = MetricsCounter::new();

        // Empty string is valid username -> sent to Mojang batch API ([""])
        let mut m_empty = UuidLookupMachine::new("");
        match m_empty.start(&settings, &mut backoff, &mut metrics, 1_000) {
            HttpStep::Request(req) => {
                assert_eq!(req.url, UUID_MOJANG_NEW);
                assert_eq!(req.body.as_deref(), Some(r#"[""]"#));
            }
            other => panic!("expected request for empty username, got {other:?}"),
        }

        // Lenient UUID "1-2-3-4-5" shortcuts directly to profile lookup (skips UUID lookup)
        let mut m_skin = MojangSkinLookupMachine::new("1-2-3-4-5");
        match m_skin.start(&settings, &mut backoff, &mut metrics, 1_000) {
            HttpStep::Request(req) => {
                assert_eq!(
                    req.url,
                    "https://sessionserver.mojang.com/session/minecraft/profile/00000001000200030004000000000005?unsigned=false"
                );
            }
            other => panic!("expected direct profile request for 1-2-3-4-5, got {other:?}"),
        }
    }

    #[test]
    fn quirk22_elyby_profile_two_step_increments_metric_twice() {
        let settings = default_settings(true);
        let mut metrics = MetricsCounter::new();
        let mut m = ProfileLookupMachine::new(notch_uuid());

        let s1 = m.start(&settings, &mut metrics);
        assert!(matches!(
            s1,
            HttpStep::Request(ref r) if r.url == "https://account.ely.by/api/minecraft/session/profile/069a79f444e94726a5befca90e38aaf5"
        ));

        let s2 = m.step(
            HttpEvent::Response(HttpResponse::new(200, r#"{"name":"Notch"}"#, vec![])),
            &settings,
            &mut metrics,
        );
        assert!(matches!(
            s2,
            HttpStep::Request(ref r) if r.url == "https://skinsystem.ely.by/textures/signed/Notch"
        ));

        let done = m.step(
            HttpEvent::Response(HttpResponse::new(
                200,
                r#"{"properties":[{"name":"other","value":"x","signature":"y"},{"name":"textures","value":"val","signature":"sig"}]}"#,
                vec![],
            )),
            &settings,
            &mut metrics,
        );
        assert_eq!(done, HttpStep::Done(Ok(Some(SkinProperty::of("val", "sig")))));
        assert_eq!(metrics.get(Service::ElyByProfile), 2);
    }
}
