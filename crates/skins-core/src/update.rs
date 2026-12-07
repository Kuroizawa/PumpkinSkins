//! The update checker (`sh/update/UpdateCheckerGitHub.java`, spec09 §1.8): request, release
//! parsing, version comparison and the banners. Pure; the plugin schedules and prints.
//!
//! The downloader of Java is not ported (a WASM plugin cannot replace its own module), so the
//! in-game `OUTDATED` admin message is always the notice (spec09 §2.6).

use serde::Deserialize;

use crate::connections::http::{HttpMethod, HttpRequest, HttpResponse, build_http_request};
use crate::error::SkinsError;

/// `UpdateCheckerGitHub.java:47`.
pub const LATEST_RELEASE_URL: &str = "https://api.github.com/repos/SkinsRestorer/SkinsRestorer/releases/latest";
/// `UpdateCheckerGitHub.java:48`.
pub const JAR_ASSET_NAME: &str = "SkinsRestorer.jar";
/// `UpdateCheckerGitHub.java:66-116`: the request timeout.
pub const UPDATE_TIMEOUT_MS: u32 = 90_000;
/// `SRHelpers.DOWNLOAD_URL`.
pub const DOWNLOAD_URL: &str = "https://modrinth.com/plugin/skinsrestorer";
/// Warning when the request fails (`UpdateCheckerGitHub.java`, spec09 §1.8.3 step 6).
pub const WARN_RELEASE_FAILED: &str = "Failed to get release info from api.github.com. \n If this message is repeated a lot, please see https://skinsrestorer.net/firewall";
/// Info when the data folder holds `noautoupdate.txt` (or the legacy `noupdate.txt`).
pub const INFO_AUTO_UPDATER_DISABLED: &str = "Auto updater was manually disabled. This is not recommended, as it will prevent the plugin from updating automatically. See why at: https://skinsrestorer.net/docs/configuration/auto-update";

/// Why a check runs (`UpdateCause`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpdateCause {
    Startup,
    Scheduled,
    NetworkDisabled,
}

/// `GET` of the latest release.
///
/// # Errors
/// `Connections are disabled.` when `advanced.noConnections` is set.
pub fn build_update_request(no_connections: bool, user_agent: &str) -> Result<HttpRequest, SkinsError> {
    build_http_request(no_connections, HttpMethod::Get, LATEST_RELEASE_URL, user_agent, &[], None, UPDATE_TIMEOUT_MS)
}

#[derive(Debug, Deserialize)]
struct Asset {
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Release {
    tag_name: Option<String>,
    assets: Option<Vec<Asset>>,
}

/// The tag of the latest release (`checkUpdate`, spec09 §1.8.3 steps 2-3).
///
/// # Errors
/// The Java exception messages: `GitHub error: <status>`, `No release info found`,
/// `No jar asset found in release`.
pub fn parse_release(resp: &HttpResponse) -> Result<String, String> {
    if resp.status != 200 {
        return Err(format!("GitHub error: {}", resp.status));
    }
    let release: Release = serde_json::from_str(&resp.body).map_err(|e| format!("Invalid release JSON: {e}"))?;
    let assets = release.assets.unwrap_or_default();
    let tag = release.tag_name.unwrap_or_default();
    if assets.is_empty() || tag.is_empty() {
        return Err("No release info found".to_string());
    }
    if !assets.iter().any(|a| a.name.as_deref() == Some(JAR_ASSET_NAME)) {
        return Err("No jar asset found in release".to_string());
    }
    Ok(tag)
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
        "    |   SkinsRestorer   |".to_string(),
        "    |-------------------|".to_string(),
        format!("    |{mode}  |"),
        "    +===================+".to_string(),
        "----------------------------------------------".to_string(),
    ]
}

fn footer() -> Vec<String> {
    vec![
        "----------------------------------------------".to_string(),
        "Do you have issues? Read our troubleshooting guide: https://skinsrestorer.net/docs/troubleshooting".to_string(),
        "Want to support SkinsRestorer or receive priority support? Become a supporter: https://skinsrestorer.net/pricing".to_string(),
    ]
}

/// `printUpToDate` (spec09 §1.8.3), colour codes removed.
#[must_use]
pub fn up_to_date_banner(cause: UpdateCause, version: &str, commit: &str, proxy_mode: bool, updater_disabled: bool) -> Vec<String> {
    let mut lines = header(proxy_mode);
    lines.push(format!("    Version: {version}"));
    lines.push(format!("    Commit: {commit}"));
    lines.push(if cause == UpdateCause::NetworkDisabled {
        "    Network connections are disabled in the SkinsRestorer config (advanced.noConnections), we will not check for updates.".to_string()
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
        return vec![format!("A new version of SkinsRestorer ({new_version}) is available: {DOWNLOAD_URL}/version/{new_version}")];
    }
    let mut lines = header(proxy_mode);
    lines.push(format!("    Version: {version}"));
    lines.push(format!("    Commit: {commit}"));
    lines.push(format!("    A new version ({new_version}) is available!"));
    lines.push(format!("    {DOWNLOAD_URL}/version/{new_version}"));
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

    #[test]
    fn release_parsing_has_the_java_errors() {
        assert_eq!(parse_release(&resp(404, "{}")), Err("GitHub error: 404".to_string()));
        assert_eq!(parse_release(&resp(200, r#"{"tag_name":"15.0.0","assets":[]}"#)), Err("No release info found".to_string()));
        assert_eq!(
            parse_release(&resp(200, r#"{"tag_name":"15.0.0","assets":[{"name":"x.jar"}]}"#)),
            Err("No jar asset found in release".to_string())
        );
        assert_eq!(
            parse_release(&resp(200, r#"{"tag_name":"15.0.0","name":"n","assets":[{"name":"SkinsRestorer.jar","id":1}]}"#)),
            Ok("15.0.0".to_string())
        );
        assert!(parse_release(&resp(200, "nope")).is_err());
    }

    #[test]
    fn request_follows_the_config() {
        assert!(build_update_request(true, "ua").is_err());
        let r = build_update_request(false, "ua").unwrap();
        assert_eq!(r.url, LATEST_RELEASE_URL);
        assert_eq!(r.timeout_ms, UPDATE_TIMEOUT_MS);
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
    }
}
