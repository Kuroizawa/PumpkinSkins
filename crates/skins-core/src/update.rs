//! The update checker (spec09 §1.8; since 1.1.2 it asks the Pumpkin Marketplace instead of GitHub):
//! request, answer parsing, the decision and the banners. Pure; the plugin schedules and prints.
//!
//! The downloader of Java is not ported (a WASM plugin cannot replace its own module), so the
//! in-game `OUTDATED` admin message is always the notice (spec09 §2.6).

use serde::Deserialize;

use crate::connections::http::{HttpMethod, HttpRequest, HttpResponse, build_http_request};
use crate::error::SkinsError;

/// The Pumpkin Marketplace's update endpoint (`GET`, no authentication).
pub const CHECK_UPDATE_URL: &str = "https://market.pumpkinmc.org/api/v1/rest/check-update";
/// The name the plugin is listed under on the marketplace (`plugin_name`).
pub const PLUGIN_NAME: &str = "PumpkinSkins";
/// The plugin API version this build targets (`api_version`): the marketplace then only reports
/// versions a server with this API can load. Raise it with the `pumpkin-plugin-api` dependency.
pub const PLUGIN_API_VERSION: &str = "0.2.0";
/// The public page of the plugin on the marketplace (the "get it here" link in the messages).
pub const MARKET_PAGE_URL: &str = "https://market.pumpkinmc.org/plugin/KGHzFTWD";
/// The request timeout (`UpdateCheckerGitHub.java:66-116` used 90 s; kept).
pub const UPDATE_TIMEOUT_MS: u32 = 90_000;
/// Warning when the check fails (`UpdateCheckerGitHub.java`, spec09 §1.8.3 step 6).
pub const WARN_RELEASE_FAILED: &str = "Failed to get update info from market.pumpkinmc.org. \n If this message is repeated a lot, check that the server can reach market.pumpkinmc.org";
/// Info when the data folder holds `noautoupdate.txt` (or the legacy `noupdate.txt`).
pub const INFO_AUTO_UPDATER_DISABLED: &str = "The update check is switched off by noautoupdate.txt in the data folder. New PumpkinSkins releases will not be announced.";

/// Why a check runs (`UpdateCause`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateCause {
    Startup,
    Scheduled,
    NetworkDisabled,
}

/// The check URL for the running version: `plugin_name`, `current_version` and `api_version`
/// as query parameters (form-encoded).
#[must_use]
pub fn check_update_url(current_version: &str) -> String {
    let query = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("plugin_name", PLUGIN_NAME)
        .append_pair("current_version", current_version)
        .append_pair("api_version", PLUGIN_API_VERSION)
        .finish();
    format!("{CHECK_UPDATE_URL}?{query}")
}

/// `GET` of the update answer for `current_version`.
///
/// # Errors
/// `Connections are disabled.` when `advanced.noConnections` is set.
pub fn build_update_request(no_connections: bool, user_agent: &str, current_version: &str) -> Result<HttpRequest, SkinsError> {
    build_http_request(no_connections, HttpMethod::Get, &check_update_url(current_version), user_agent, &[], None, UPDATE_TIMEOUT_MS)
}

/// The answer of the marketplace's `check-update`. Unknown fields (`api_version`) are ignored.
#[derive(Debug, Deserialize)]
struct MarketAnswer {
    update_available: Option<bool>,
    latest_version: Option<String>,
}

/// What a check found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateOutcome {
    /// A newer version is published (the version the marketplace names).
    Available(String),
    /// Nothing newer for this server.
    UpToDate,
}

/// A body is quoted in an error message only up to this many characters.
const QUOTE_LIMIT: usize = 120;

fn quote(body: &str) -> String {
    let trimmed = body.trim();
    let cut: String = trimmed.chars().take(QUOTE_LIMIT).collect();
    if trimmed.chars().count() > QUOTE_LIMIT { format!("{cut}...") } else { cut }
}

/// The decision of one check, from the finished request (`result` is what the HTTP driver
/// returned: a response, or a transport failure such as `response too large`).
///
/// The marketplace's `update_available` is the answer. One rule of our own sits on top of it: an
/// update is only reported when `latest_version` is newer than `current` by [`is_version_newer`].
/// A marketplace that lags behind (a locally built or pre-release newer version, a listing not yet
/// updated) then never announces an older or equal version. A `false` is never overridden: the
/// server also knows which versions this server's plugin API can load.
///
/// # Errors
/// A failed request, a status other than 200 (`404` unknown plugin, `400` bad parameters, any
/// other), an empty or malformed body, missing fields, or a `latest_version` that cannot be
/// compared.
pub fn decide(current: &str, result: &Result<HttpResponse, String>) -> Result<UpdateOutcome, String> {
    let resp = result.as_ref().map_err(|e| format!("Request failed: {e}"))?;
    match resp.status {
        200 => {}
        404 => return Err(format!("Plugin not found on the Pumpkin Marketplace (HTTP 404): {}", quote(&resp.body))),
        400 => return Err(format!("The Pumpkin Marketplace rejected the request (HTTP 400): {}", quote(&resp.body))),
        status => return Err(format!("Pumpkin Marketplace error: HTTP {status}")),
    }
    if resp.body.trim().is_empty() {
        return Err("Empty answer from the Pumpkin Marketplace".to_string());
    }
    let answer: MarketAnswer = serde_json::from_str(&resp.body).map_err(|e| format!("Invalid update JSON: {e}"))?;
    let Some(available) = answer.update_available else {
        return Err("No update info found: update_available is missing".to_string());
    };
    if !available {
        return Ok(UpdateOutcome::UpToDate);
    }
    let latest = answer.latest_version.unwrap_or_default();
    if latest.trim().is_empty() {
        return Err("No update info found: latest_version is missing".to_string());
    }
    if is_version_newer(current, &latest)? {
        Ok(UpdateOutcome::Available(latest))
    } else {
        Ok(UpdateOutcome::UpToDate)
    }
}

/// `SemanticVersion.fromString`: the leading digits and dots, parts parsed, padded to 3.
fn parse_semver(text: &str) -> Result<Vec<u32>, String> {
    let kept: String = text.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let mut parts = Vec::new();
    for part in kept.split('.') {
        parts.push(part.parse::<u32>().map_err(|_| format!("Invalid version: {text}"))?);
    }
    while parts.len() < 3 {
        parts.push(0);
    }
    Ok(parts)
}

/// `isVersionNewer(current, tag)` (`SemanticVersion.isNewerThan`).
///
/// # Errors
/// A tag that starts with a non-digit (Java: an uncaught `NumberFormatException`; the port reports it).
pub fn is_version_newer(current: &str, tag: &str) -> Result<bool, String> {
    let a = parse_semver(tag)?;
    let b = parse_semver(current)?;
    for (x, y) in a.iter().zip(b.iter()) {
        if x > y {
            return Ok(true);
        }
        if x < y {
            return Ok(false);
        }
    }
    Ok(a.len() > b.len())
}

fn header(proxy_mode: bool) -> Vec<String> {
    let mode = if proxy_mode { "     Proxy Mode" } else { "  Standalone Mode" };
    vec![
        "----------------------------------------------".to_string(),
        "    +===================+".to_string(),
        "    |   PumpkinSkins    |".to_string(),
        "    |-------------------|".to_string(),
        format!("    |{mode}  |"),
        "    +===================+".to_string(),
        "----------------------------------------------".to_string(),
    ]
}

fn footer() -> Vec<String> {
    vec![
        "----------------------------------------------".to_string(),
        "PumpkinSkins is a port of SkinsRestorer to Pumpkin. Report problems with it here: https://github.com/Kuroizawa/PumpkinSkins/issues".to_string(),
    ]
}

/// `printUpToDate` (spec09 §1.8.3), colour codes removed.
#[must_use]
pub fn up_to_date_banner(cause: UpdateCause, version: &str, commit: &str, proxy_mode: bool, updater_disabled: bool) -> Vec<String> {
    let mut lines = header(proxy_mode);
    lines.push(format!("    Version: {version}"));
    lines.push(format!("    Commit: {commit}"));
    lines.push(if cause == UpdateCause::NetworkDisabled {
        "    Network connections are disabled in the PumpkinSkins config (advanced.noConnections), we will not check for updates.".to_string()
    } else if updater_disabled {
        "    The updater is disabled using noautoupdate.txt".to_string()
    } else {
        "    This is the latest version!".to_string()
    });
    lines.extend(footer());
    lines
}

/// `printUpdateAvailable` without a downloader. `first` is the first time the banner is printed.
#[must_use]
pub fn update_available_banner(first: bool, new_version: &str, version: &str, commit: &str, proxy_mode: bool) -> Vec<String> {
    if !first {
        return vec![format!("A new version of PumpkinSkins ({new_version}) is available: {MARKET_PAGE_URL}")];
    }
    let mut lines = header(proxy_mode);
    lines.push(format!("    Version: {version}"));
    lines.push(format!("    Commit: {commit}"));
    lines.push(format!("    A new version ({new_version}) is available!"));
    lines.push(format!("    {MARKET_PAGE_URL}"));
    lines.extend(footer());
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn resp(status: u16, body: &str) -> HttpResponse {
        HttpResponse::new(status, body, Vec::new())
    }

    #[test]
    fn versions_compare_like_semantic_version() {
        assert_eq!(is_version_newer("15.10.0", "15.10.1"), Ok(true));
        assert_eq!(is_version_newer("15.10.0-SNAPSHOT", "15.10.0"), Ok(false));
        assert_eq!(is_version_newer("1.0.0", "15.12.7"), Ok(true));
        assert_eq!(is_version_newer("15.12.7", "15.12.7"), Ok(false));
        assert_eq!(is_version_newer("15.12.7", "15.9.9"), Ok(false));
        assert_eq!(is_version_newer("15.0", "15.0.1"), Ok(true));
        assert_eq!(is_version_newer("1.0.0", "15.1.0.1"), Ok(true));
        assert_eq!(is_version_newer("15.1.0", "15.1.0.1"), Ok(true));
        assert!(is_version_newer("1.0.0", "v15.0.0").is_err());
    }

    fn ok(body: &str) -> Result<HttpResponse, String> {
        Ok(resp(200, body))
    }

    const NEWER: &str = r#"{"update_available":true,"latest_version":"1.1.2","api_version":"0.2.0"}"#;
    const SAME: &str = r#"{"update_available":false,"latest_version":"1.1.1","api_version":"0.2.0"}"#;

    #[test]
    fn an_update_is_reported() {
        assert_eq!(decide("1.1.1", &ok(NEWER)), Ok(UpdateOutcome::Available("1.1.2".to_string())));
    }

    #[test]
    fn no_update() {
        assert_eq!(decide("1.1.1", &ok(SAME)), Ok(UpdateOutcome::UpToDate));
    }

    #[test]
    fn a_false_is_never_overridden() {
        // The server may know this server cannot load the newer version (api_version).
        assert_eq!(decide("1.1.1", &ok(r#"{"update_available":false,"latest_version":"9.0.0"}"#)), Ok(UpdateOutcome::UpToDate));
        assert_eq!(decide("1.1.1", &ok(r#"{"update_available":false}"#)), Ok(UpdateOutcome::UpToDate));
    }

    #[test]
    fn an_older_or_equal_latest_version_is_not_an_update() {
        // A marketplace that lags behind a locally built newer version does not nag.
        assert_eq!(decide("1.2.0", &ok(r#"{"update_available":true,"latest_version":"1.1.1"}"#)), Ok(UpdateOutcome::UpToDate));
        assert_eq!(decide("1.1.1", &ok(r#"{"update_available":true,"latest_version":"1.1.1"}"#)), Ok(UpdateOutcome::UpToDate));
        assert_eq!(decide("1.1.2-SNAPSHOT", &ok(r#"{"update_available":true,"latest_version":"1.1.2"}"#)), Ok(UpdateOutcome::UpToDate));
        assert_eq!(decide("1.1.1", &ok(r#"{"update_available":true,"latest_version":"1.10.0"}"#)), Ok(UpdateOutcome::Available("1.10.0".to_string())));
    }

    #[test]
    fn unknown_plugin_is_an_error() {
        let e = decide("1.1.1", &Ok(resp(404, "Plugin not found on Pumpkin Market"))).unwrap_err();
        assert!(e.contains("404") && e.contains("Plugin not found on Pumpkin Market"), "{e}");
    }

    #[test]
    fn a_rejected_request_is_an_error() {
        let e = decide("1.1.1", &Ok(resp(400, "Missing query parameter plugin_name"))).unwrap_err();
        assert!(e.contains("400") && e.contains("Missing query parameter"), "{e}");
    }

    #[test]
    fn other_statuses_are_errors() {
        for status in [201, 204, 301, 403, 429, 500, 503] {
            let e = decide("1.1.1", &Ok(resp(status, NEWER))).unwrap_err();
            assert!(e.contains(&status.to_string()), "{e}");
        }
    }

    #[test]
    fn broken_bodies_are_errors() {
        for body in ["", "   \n", "nope", "{", "[]", "null", "\"x\"", "{\"update_available\":\"yes\"}", "{\"update_available\":null}"] {
            assert!(decide("1.1.1", &ok(body)).is_err(), "{body:?}");
        }
    }

    #[test]
    fn missing_fields_are_errors() {
        assert!(decide("1.1.1", &ok("{}")).unwrap_err().contains("update_available"));
        assert!(decide("1.1.1", &ok(r#"{"latest_version":"1.1.2"}"#)).unwrap_err().contains("update_available"));
        assert!(decide("1.1.1", &ok(r#"{"update_available":true}"#)).unwrap_err().contains("latest_version"));
        assert!(decide("1.1.1", &ok(r#"{"update_available":true,"latest_version":""}"#)).unwrap_err().contains("latest_version"));
        assert!(decide("1.1.1", &ok(r#"{"update_available":true,"latest_version":"  "}"#)).unwrap_err().contains("latest_version"));
        assert!(decide("1.1.1", &ok(r#"{"update_available":true,"latest_version":null}"#)).unwrap_err().contains("latest_version"));
    }

    #[test]
    fn an_incomparable_latest_version_is_an_error() {
        assert!(decide("1.1.1", &ok(r#"{"update_available":true,"latest_version":"v2"}"#)).is_err());
        assert!(decide("1.1.1", &ok(r#"{"update_available":true,"latest_version":"latest"}"#)).is_err());
    }

    #[test]
    fn transport_failures_are_errors() {
        let e = decide("1.1.1", &Err("transport error: connection refused".to_string())).unwrap_err();
        assert!(e.contains("connection refused"), "{e}");
        // The HTTP driver's own cap on a response body (src/http.rs MAX_RESPONSE_BYTES).
        let e = decide("1.1.1", &Err("response too large".to_string())).unwrap_err();
        assert!(e.contains("response too large"), "{e}");
    }

    #[test]
    fn a_long_error_body_is_cut() {
        let e = decide("1.1.1", &Ok(resp(404, &"x".repeat(5000)))).unwrap_err();
        assert!(e.len() < 300, "{}", e.len());
    }

    #[test]
    fn an_extra_field_is_ignored() {
        let body = r#"{"update_available":true,"latest_version":"1.1.2","api_version":"0.2.0","extra":{"a":1}}"#;
        assert_eq!(decide("1.1.1", &ok(body)), Ok(UpdateOutcome::Available("1.1.2".to_string())));
    }

    #[test]
    fn request_follows_the_config() {
        assert!(build_update_request(true, "ua", "1.1.1").is_err());
        let r = build_update_request(false, "ua", "1.1.1").unwrap();
        assert_eq!(r.method, HttpMethod::Get);
        assert_eq!(
            r.url,
            "https://market.pumpkinmc.org/api/v1/rest/check-update?plugin_name=PumpkinSkins&current_version=1.1.1&api_version=0.2.0"
        );
        assert_eq!(r.timeout_ms, UPDATE_TIMEOUT_MS);
        assert!(r.body.is_none());
        assert!(!r.url.contains("github"));
    }

    #[test]
    fn the_version_is_encoded() {
        let url = check_update_url("1.2.3+build 4&x=y");
        assert!(url.contains("current_version=1.2.3%2Bbuild+4%26x%3Dy"), "{url}");
        assert_eq!(url.matches('&').count(), 2);
    }

    #[test]
    fn banners() {
        let b = up_to_date_banner(UpdateCause::Startup, "1.0.0", "abc", false, false);
        assert!(b.contains(&"    This is the latest version!".to_string()));
        assert!(b.iter().any(|l| l.contains("Standalone Mode")));
        let b = up_to_date_banner(UpdateCause::NetworkDisabled, "1.0.0", "abc", true, false);
        assert!(b.iter().any(|l| l.contains("advanced.noConnections")));
        assert!(b.iter().any(|l| l.contains("Proxy Mode")));
        let b = update_available_banner(false, "15.1.0", "1.0.0", "abc", false);
        assert_eq!(b.len(), 1);
        assert!(b[0].contains("15.1.0") && b[0].contains(MARKET_PAGE_URL));
        let b = update_available_banner(true, "15.1.0", "1.0.0", "abc", false);
        assert!(b.iter().any(|l| l.contains("A new version (15.1.0) is available!")));
        assert!(b.iter().any(|l| l.trim() == MARKET_PAGE_URL));
        assert!(b.iter().any(|l| l.contains("github.com/Kuroizawa/PumpkinSkins/issues")));
        assert!(!b.iter().any(|l| l.contains("releases")));
    }
}
