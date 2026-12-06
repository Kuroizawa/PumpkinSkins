//! Username, URL, allowed-domain, NameMC sanitisation, and custom skin name rules
//! (spec03 §3, spec05 §5.1–§5.2).

use url::Url;

/// Internal URI prefix accepted as a valid skin URL (`ValidationUtil.AXOLOTL_PREFIX`).
pub const AXOLOTL_PREFIX: &str = "skinsrestorer-axolotl://";

/// NameMC image template (`SRHelpers.NAMEMC_IMG_URL`).
pub const NAMEMC_IMG_URL_PREFIX: &str = "https://s.namemc.com/i/";

/// Returns `true` if `username` is **not** a valid Minecraft username
/// (`ValidationUtil.invalidMinecraftUsername`).
///
/// Exact Java semantics: invalid iff UTF-16 length > 16 or any character is outside
/// `[a-zA-Z0-9_-]`. Note the documented quirk: the empty string `""` and 1–2 char names
/// are considered **valid** (`false`), and `-` is permitted.
#[must_use]
pub fn invalid_minecraft_username(username: &str) -> bool {
    if username.encode_utf16().count() > 16 {
        return true;
    }
    !username
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// Convenience inverse of [`invalid_minecraft_username`].
#[must_use]
pub fn valid_minecraft_username(username: &str) -> bool {
    !invalid_minecraft_username(username)
}

/// Parse an absolute URL matching `SRHelpers.parseURL` (`URI.create(str).toURL()`).
///
/// Rejects unencoded ASCII whitespace/control characters (matching Java's `URI.create`),
/// and requires an absolute URL with a host/scheme recognised by `url::Url::parse`.
#[must_use]
pub fn parse_url(input: &str) -> Option<Url> {
    if input.is_empty()
        || input
            .bytes()
            .any(|b| b.is_ascii_whitespace() || b.is_ascii_control())
    {
        return None;
    }
    Url::parse(input).ok()
}

/// Returns `true` if `input` is a valid skin URL (`ValidationUtil.validSkinUrl`).
///
/// Accepts `skinsrestorer-axolotl://...` or any parseable `http`/`https` URL.
#[must_use]
pub fn valid_skin_url(input: &str) -> bool {
    if input.starts_with(AXOLOTL_PREFIX) {
        return true;
    }
    parse_url(input).is_some_and(|u| u.scheme() == "http" || u.scheme() == "https")
}

/// Checks whether a skin URL passes `commands.restrictSkinUrls` (`SkinPermissionManager`).
///
/// Exact Java semantics: raw case-sensitive `starts_with` prefix match against `allowed_list`
/// when `restrict_enabled` is `true`.
#[must_use]
pub fn is_skin_url_allowed(url: &str, restrict_enabled: bool, allowed_list: &[String]) -> bool {
    !restrict_enabled || allowed_list.iter().any(|prefix| url.starts_with(prefix.as_str()))
}

fn is_namemc_host(host: &str) -> bool {
    host.eq_ignore_ascii_case("namemc.com") || host.to_ascii_lowercase().ends_with(".namemc.com")
}

/// Convert NameMC `/skin/<id>` URLs into their direct PNG image URL (`SRHelpers.sanitizeImageURL`).
///
/// Leaves all other URLs and non-URLs unchanged.
#[must_use]
pub fn sanitize_image_url(image_url: &str) -> String {
    let Some(url) = parse_url(image_url) else {
        return image_url.to_string();
    };
    let Some(host) = url.host_str() else {
        return image_url.to_string();
    };
    if is_namemc_host(host)
        && let Some(rest) = url.path().strip_prefix("/skin/")
    {
        return format!("{NAMEMC_IMG_URL_PREFIX}{rest}.png");
    }
    image_url.to_string()
}

/// Sanitise user skin input (`SRHelpers.sanitizeSkinInput`).
///
/// Reproduces the documented Java quirk (spec05 §5.1): for a NameMC `/profile/<name>.<n>` URL,
/// extracts `<name>` before the first `.`, then checks `valid_skin_url(candidate)` — which is
/// always `false` for a bare username, so the original input is returned unchanged.
#[must_use]
pub fn sanitize_skin_input(input: &str) -> String {
    let Some(url) = parse_url(input) else {
        return input.to_string();
    };
    let Some(host) = url.host_str() else {
        return input.to_string();
    };
    if is_namemc_host(host)
        && let Some(rest) = url.path().strip_prefix("/profile/")
    {
        let candidate = rest.split('.').next().unwrap_or(rest);
        if valid_skin_url(candidate) {
            return candidate.to_string();
        }
    }
    input.to_string()
}

/// Normalise a custom skin name (`CustomSkinData.sanitizeCustomSkinName`: `Locale.ROOT` lowercase).
#[must_use]
pub fn sanitize_custom_skin_name(name: &str) -> String {
    name.to_lowercase()
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    // --- Ported ValidationUtilTest ---

    #[test]
    fn valid_minecraft_usernames() {
        assert!(!invalid_minecraft_username("Pistonmaster"));
        assert!(!invalid_minecraft_username("a"));
        assert!(!invalid_minecraft_username("")); // documented empty-string quirk
        assert!(!invalid_minecraft_username("Test_User"));
        assert!(!invalid_minecraft_username("Test-User"));
        assert!(!invalid_minecraft_username("abc123"));
        assert!(!invalid_minecraft_username("ABCDEFGHIJKLMNOP")); // 16 chars
        assert!(!invalid_minecraft_username("09azAZ_-"));
    }

    #[test]
    fn invalid_minecraft_usernames() {
        assert!(invalid_minecraft_username("ABCDEFGHIJKLMNOPQ")); // 17 chars
        assert!(invalid_minecraft_username("has space"));
        assert!(invalid_minecraft_username("special!char"));
        assert!(invalid_minecraft_username("dot.name"));
        assert!(invalid_minecraft_username("at@sign"));
        assert!(invalid_minecraft_username("hash#tag"));
    }

    #[test]
    fn valid_skin_urls() {
        assert!(valid_skin_url("https://example.com/skin.png"));
        assert!(valid_skin_url("http://example.com/skin.png"));
        assert!(valid_skin_url("HTTPS://EXAMPLE.COM/skin.png"));
        assert!(valid_skin_url(&format!("{AXOLOTL_PREFIX}test")));
    }

    #[test]
    fn invalid_skin_urls() {
        assert!(!valid_skin_url("ftp://example.com/skin.png"));
        assert!(!valid_skin_url("data:image/png;base64,AAAA"));
        assert!(!valid_skin_url("not-a-url"));
        assert!(!valid_skin_url("https://example.com/has space.png"));
        assert!(!valid_skin_url(""));
    }

    #[test]
    fn allowed_domain_starts_with_quirk() {
        let list = vec!["https://i.imgur.com".to_string()];
        assert!(is_skin_url_allowed("https://i.imgur.com/abc.png", true, &list));
        // Documented raw startsWith quirk:
        assert!(is_skin_url_allowed(
            "https://i.imgur.com.evil.tld/x.png",
            true,
            &list
        ));
        // Case-sensitive:
        assert!(!is_skin_url_allowed("HTTPS://i.imgur.com/abc.png", true, &list));
        assert!(!is_skin_url_allowed("https://example.com/a.png", true, &list));
        // Disabled allows everything:
        assert!(is_skin_url_allowed("https://example.com/a.png", false, &list));
    }

    // --- Ported SRHelpersTest URL/sanitise cases ---

    #[test]
    fn parse_url_valid_and_invalid() {
        let u = parse_url("https://example.com/path").unwrap();
        assert_eq!(u.host_str(), Some("example.com"));
        assert_eq!(u.scheme(), "https");

        assert!(parse_url("not a url").is_none());
        assert!(parse_url("").is_none());
    }

    #[test]
    fn sanitize_image_url_cases() {
        assert_eq!(
            sanitize_image_url("https://namemc.com/skin/abc123"),
            "https://s.namemc.com/i/abc123.png"
        );
        assert_eq!(
            sanitize_image_url("https://www.namemc.com/skin/abc123"),
            "https://s.namemc.com/i/abc123.png"
        );
        assert_eq!(
            sanitize_image_url("https://example.com/skin.png"),
            "https://example.com/skin.png"
        );
        assert_eq!(sanitize_image_url("not-a-url"), "not-a-url");
    }

    #[test]
    fn sanitize_skin_input_preserves_dead_namemc_branch() {
        let url = "https://namemc.com/profile/Pistonmaster.1";
        assert_eq!(sanitize_skin_input(url), url);
        assert_eq!(
            sanitize_skin_input("https://example.com/skin.png"),
            "https://example.com/skin.png"
        );
        assert_eq!(sanitize_skin_input("Pistonmaster"), "Pistonmaster");
    }

    #[test]
    fn custom_skin_name_lowercased() {
        assert_eq!(sanitize_custom_skin_name("MyCustomSkin"), "mycustomskin");
    }
}
