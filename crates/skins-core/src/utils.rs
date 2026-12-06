//! Pure helper utilities ported from `SRHelpers`, `LocaleParser`, `Tristate`, `ExpiringSet`,
//! `RateLimitBackoff`, `SoundParser`, and `SemanticVersion` (spec01 §4.3/§7.4, spec05 §5).

use std::collections::HashMap;
use std::fmt;
use std::hash::Hash;

use sha2::{Digest as _, Sha256};

use crate::model::base64_encode;

/// Plugin messaging channel used for proxy ↔ backend communication (`SRHelpers.MESSAGE_CHANNEL`).
pub const MESSAGE_CHANNEL: &str = "sr:messagechannel";

/// Modrinth download URL referenced in logs (`SRHelpers.DOWNLOAD_URL`).
pub const DOWNLOAD_URL: &str = "https://modrinth.com/plugin/skinsrestorer";

// ---------------------------------------------------------------------------
// SHA-256 & texture helpers (spec05 §5.1)
// ---------------------------------------------------------------------------

/// Compute the 32-byte SHA-256 digest of `bytes` (`SRHelpers.hashSHA256ToBytes`).
#[must_use]
pub fn hash_sha256_to_bytes(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

/// Compute the 64-char lower-case hex SHA-256 digest of `bytes` (`SRHelpers.hashSha256ToHex`).
#[must_use]
pub fn hash_sha256_to_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let digest = hash_sha256_to_bytes(bytes);
    let mut out = String::with_capacity(64);
    for b in digest {
        if let Some(&hi) = HEX.get(usize::from(b >> 4)) {
            out.push(char::from(hi));
        }
        if let Some(&lo) = HEX.get(usize::from(b & 0x0F)) {
            out.push(char::from(lo));
        }
    }
    out
}

/// Compute the 64-char lower-case hex SHA-256 digest of a UTF-8 string.
#[must_use]
pub fn hash_sha256_str_to_hex(input: &str) -> String {
    hash_sha256_to_hex(input.as_bytes())
}

/// First 8 bytes of SHA-256 interpreted as a big-endian signed `i64` (`SRHelpers.hashSha256ToLong`).
#[must_use]
pub fn hash_sha256_to_long(bytes: &[u8]) -> i64 {
    let digest = hash_sha256_to_bytes(bytes);
    let first8: [u8; 8] = digest
        .get(..8)
        .and_then(|s| s.try_into().ok())
        .unwrap_or_default();
    i64::from_be_bytes(first8)
}

/// First 8 bytes of SHA-256 of a UTF-8 string as a big-endian signed `i64`.
#[must_use]
pub fn hash_sha256_str_to_long(input: &str) -> i64 {
    hash_sha256_to_long(input.as_bytes())
}

/// Encode a Minecraft texture hash into a base64 `textures` JSON value
/// (`SRHelpers.encodeHashToTexturesValue`).
#[must_use]
pub fn encode_hash_to_textures_value(hash: &str) -> String {
    let json = format!(
        r#"{{"textures":{{"SKIN":{{"url":"https://textures.minecraft.net/texture/{hash}"}}}}}}"#
    );
    base64_encode(&json)
}

// ---------------------------------------------------------------------------
// Time, duration & date formatting (spec05 §5.1, spec07 §4.5)
// ---------------------------------------------------------------------------

/// Convert epoch milliseconds to whole epoch seconds (`TimeUnit.MILLISECONDS.toSeconds`).
#[must_use]
pub const fn epoch_seconds_from_millis(millis: i64) -> i64 {
    millis / 1000
}

/// Decompose a duration in seconds into `(days, hours, minutes, seconds)` following
/// `SRHelpers.durationFormat` (non-positive / zero durations clamp to `1` second).
#[must_use]
pub fn duration_parts(duration_secs: i64) -> (u64, u64, u64, u64) {
    let secs = if duration_secs <= 0 {
        1u64
    } else {
        u64::try_from(duration_secs).unwrap_or(1)
    };
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let hours = rem / 3_600;
    let rem = rem % 3_600;
    let minutes = rem / 60;
    let seconds = rem % 60;
    (days, hours, minutes, seconds)
}

/// Localised unit strings passed to [`format_duration`] (from `Message::Duration*`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DurationUnits<'a> {
    pub day: &'a str,
    pub days: &'a str,
    pub hour: &'a str,
    pub hours: &'a str,
    pub minute: &'a str,
    pub minutes: &'a str,
    pub second: &'a str,
    pub seconds: &'a str,
}

impl DurationUnits<'static> {
    /// English defaults from `locale.json` (note the leading space in each unit).
    pub const ENGLISH: Self = Self {
        day: " day",
        days: " days",
        hour: " hour",
        hours: " hours",
        minute: " minute",
        minutes: " minutes",
        second: " second",
        seconds: " seconds",
    };
}

/// Format a duration verbatim like `SRHelpers.durationFormat`.
#[must_use]
pub fn format_duration(duration_secs: i64, units: DurationUnits<'_>) -> String {
    let (days, hours, minutes, seconds) = duration_parts(duration_secs);
    let mut out = String::new();

    if days > 0 {
        out.push_str(&days.to_string());
        out.push_str(if days == 1 { units.day } else { units.days });
        out.push(' ');
    }
    if hours > 0 {
        out.push_str(&hours.to_string());
        out.push_str(if hours == 1 { units.hour } else { units.hours });
        out.push(' ');
    }
    if minutes > 0 {
        out.push_str(&minutes.to_string());
        out.push_str(if minutes == 1 {
            units.minute
        } else {
            units.minutes
        });
        out.push(' ');
    }
    if seconds > 0 || out.is_empty() {
        out.push_str(&seconds.to_string());
        out.push_str(if seconds == 1 {
            units.second
        } else {
            units.seconds
        });
    }

    out.trim().to_string()
}

/// Civil UTC date/time breakdown from Unix epoch seconds (Howard Hinnant's algorithm).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UtcDateTime {
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl UtcDateTime {
    /// Convert Unix epoch seconds to UTC calendar fields.
    #[must_use]
    pub fn from_epoch_seconds(epoch_secs: i64) -> Self {
        let days = epoch_secs.div_euclid(86_400);
        let secs_of_day = epoch_secs.rem_euclid(86_400);
        let hour = u32::try_from(secs_of_day / 3_600).unwrap_or(0);
        let minute = u32::try_from((secs_of_day % 3_600) / 60).unwrap_or(0);
        let second = u32::try_from(secs_of_day % 60).unwrap_or(0);

        let z = days.saturating_add(719_468);
        let era = z.div_euclid(146_097);
        let doe = z.rem_euclid(146_097);
        let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
        let y = yoe + era * 400;
        let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
        let mp = (5 * doy + 2) / 153;
        let d = doy - (153 * mp + 2) / 5 + 1;
        let m = if mp < 10 { mp + 3 } else { mp - 9 };
        let year = if m <= 2 { y + 1 } else { y };

        Self {
            year,
            month: u32::try_from(m).unwrap_or(1),
            day: u32::try_from(d).unwrap_or(1),
            hour,
            minute,
            second,
        }
    }
}

const ENGLISH_MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

const ENGLISH_MONTHS_SHORT: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Format Unix epoch seconds using a Java `SimpleDateFormat`-compatible subset in UTC.
///
/// Supports `yyyy`, `yy`, `MMMM`, `MMM`, `MM`, `M`, `dd`, `d`, `HH`, `H`, `mm`, `m`, `ss`, `s`,
/// and `'...'` quoted literals (with `''` for a literal `'`).
/// Returns `Err` on an unclosed quote or unsupported ASCII pattern letter.
pub fn format_epoch_seconds(pattern: &str, epoch_secs: i64) -> Result<String, String> {
    let dt = UtcDateTime::from_epoch_seconds(epoch_secs);
    let chars: Vec<char> = pattern.chars().collect();
    let mut out = String::new();
    let mut i = 0;

    while let Some(&ch) = chars.get(i) {
        if ch == '\'' {
            if chars.get(i + 1) == Some(&'\'') {
                out.push('\'');
                i += 2;
                continue;
            }
            i += 1;
            let mut closed = false;
            while let Some(&c) = chars.get(i) {
                if c == '\'' {
                    if chars.get(i + 1) == Some(&'\'') {
                        out.push('\'');
                        i += 2;
                    } else {
                        i += 1;
                        closed = true;
                        break;
                    }
                } else {
                    out.push(c);
                    i += 1;
                }
            }
            if !closed {
                return Err("unterminated quote in date format pattern".into());
            }
            continue;
        }

        if ch.is_ascii_alphabetic() {
            let mut count = 1usize;
            while chars.get(i + count) == Some(&ch) {
                count += 1;
            }
            i += count;
            match ch {
                'y' => {
                    if count == 2 {
                        let yy = dt.year.rem_euclid(100);
                        out.push_str(&format!("{yy:02}"));
                    } else {
                        out.push_str(&format!("{:0width$}", dt.year, width = count));
                    }
                }
                'M' => {
                    let idx = usize::try_from(dt.month.saturating_sub(1)).unwrap_or(0);
                    match count {
                        1 => out.push_str(&dt.month.to_string()),
                        2 => out.push_str(&format!("{:02}", dt.month)),
                        3 => out.push_str(ENGLISH_MONTHS_SHORT.get(idx).copied().unwrap_or("")),
                        _ => out.push_str(ENGLISH_MONTHS.get(idx).copied().unwrap_or("")),
                    }
                }
                'd' => {
                    if count == 1 {
                        out.push_str(&dt.day.to_string());
                    } else {
                        out.push_str(&format!("{:0width$}", dt.day, width = count));
                    }
                }
                'H' => {
                    if count == 1 {
                        out.push_str(&dt.hour.to_string());
                    } else {
                        out.push_str(&format!("{:0width$}", dt.hour, width = count));
                    }
                }
                'm' => {
                    if count == 1 {
                        out.push_str(&dt.minute.to_string());
                    } else {
                        out.push_str(&format!("{:0width$}", dt.minute, width = count));
                    }
                }
                's' => {
                    if count == 1 {
                        out.push_str(&dt.second.to_string());
                    } else {
                        out.push_str(&format!("{:0width$}", dt.second, width = count));
                    }
                }
                other => {
                    return Err(format!("unsupported date format pattern letter '{other}'"));
                }
            }
        } else {
            out.push(ch);
            i += 1;
        }
    }

    Ok(out)
}

// ---------------------------------------------------------------------------
// LocaleTag & LocaleParser (spec04 §1.4, spec05 §5.4, spec07 §1.3)
// ---------------------------------------------------------------------------

/// Normalised locale tag matching Java `Locale.of(lang)` / `Locale.of(lang, country)`.
///
/// Language is always lower-cased; optional region/country is always upper-cased.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct LocaleTag {
    pub language: String,
    pub region: Option<String>,
}

impl LocaleTag {
    /// Construct a normalised locale tag.
    #[must_use]
    pub fn new(language: &str, region: Option<&str>) -> Self {
        Self {
            language: language.to_ascii_lowercase(),
            region: region.map(str::to_ascii_uppercase),
        }
    }

    /// The base English locale (`en`).
    #[must_use]
    pub fn english() -> Self {
        Self {
            language: "en".to_string(),
            region: None,
        }
    }

    /// Return the language-only form (`Locale.of(language)`), dropping any region.
    #[must_use]
    pub fn language_only(&self) -> Self {
        Self {
            language: self.language.clone(),
            region: None,
        }
    }
}

impl fmt::Display for LocaleTag {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.region {
            Some(r) if !r.is_empty() => write!(f, "{}_{}", self.language, r),
            _ => f.write_str(&self.language),
        }
    }
}

/// Parse a locale string on `'_'` (`LocaleParser.parseLocale`).
///
/// Matches Java's `String.split("_")` semantics (trailing empty segments trimmed by Java `split("_")`):
/// - 1 part → `LocaleTag(part.to_lowercase(), None)` (note: `"en-US"` has no `_`, so becomes `"en-us"`)
/// - 2 parts → `LocaleTag(part0.to_lowercase(), Some(part1.to_uppercase()))`
/// - 3+ parts → `None`
#[must_use]
pub fn parse_locale(input: &str) -> Option<LocaleTag> {
    // Replicate Java's `String.split("_")` (which strips trailing empty strings).
    let mut parts: Vec<&str> = input.split('_').collect();
    while parts.len() > 1 && parts.last().is_some_and(|s| s.is_empty()) {
        parts.pop();
    }
    match parts.as_slice() {
        [lang] => Some(LocaleTag::new(lang, None)),
        [lang, country] => Some(LocaleTag::new(lang, Some(country))),
        _ => None,
    }
}

/// Strict locale parser (`LocaleParser.parseLocaleStrict`), returning an error string on failure.
pub fn parse_locale_strict(input: &str) -> Result<LocaleTag, String> {
    parse_locale(input).ok_or_else(|| format!("Invalid locale: {input}"))
}

// ---------------------------------------------------------------------------
// Tristate (spec05 §5.5)
// ---------------------------------------------------------------------------

/// Three-valued permission state (`utils/Tristate.java`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tristate {
    False,
    True,
    Undefined,
}

impl Tristate {
    #[must_use]
    pub const fn from_bool(value: bool) -> Self {
        if value { Self::True } else { Self::False }
    }

    #[must_use]
    pub const fn as_bool(self) -> bool {
        matches!(self, Self::True)
    }
}

// ---------------------------------------------------------------------------
// ExpiringSet (spec05 §5.5)
// ---------------------------------------------------------------------------

/// Set whose entries expire after a fixed TTL in seconds (`utils/ExpiringSet.java`).
///
/// Takes explicit `now_secs` so all logic is deterministic and unit-testable without a clock.
#[derive(Debug, Clone)]
pub struct ExpiringSet<T> {
    lifetime_secs: i64,
    entries: HashMap<T, i64>,
}

impl<T: Eq + Hash> ExpiringSet<T> {
    #[must_use]
    pub fn new(lifetime_secs: i64) -> Self {
        Self {
            lifetime_secs,
            entries: HashMap::new(),
        }
    }

    fn purge(&mut self, now_secs: i64) {
        self.entries.retain(|_, expiry| *expiry >= now_secs);
    }

    pub fn add(&mut self, item: T, now_secs: i64) {
        self.purge(now_secs);
        self.entries
            .insert(item, now_secs.saturating_add(self.lifetime_secs));
    }

    pub fn contains(&mut self, item: &T, now_secs: i64) -> bool {
        self.purge(now_secs);
        self.entries.contains_key(item)
    }
}

// ---------------------------------------------------------------------------
// RateLimitBackoff (spec03 §5.5, spec05 §5.5)
// ---------------------------------------------------------------------------

/// Per-endpoint HTTP 429 rate-limit tracker (`utils/RateLimitBackoff.java`).
#[derive(Debug, Clone, Default)]
pub struct RateLimitBackoff {
    until_ms: HashMap<String, i64>,
}

impl RateLimitBackoff {
    /// Default backoff duration in milliseconds (60 seconds).
    pub const DEFAULT_BACKOFF_MS: i64 = 60_000;

    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `true` if `key` is currently backed off at `now_ms`. Clears expired entries.
    pub fn is_rate_limited(&mut self, key: &str, now_ms: i64) -> bool {
        let Some(&until) = self.until_ms.get(key) else {
            return false;
        };
        if now_ms >= until {
            self.until_ms.remove(key);
            false
        } else {
            true
        }
    }

    /// Remaining backoff milliseconds (0 if not rate-limited).
    pub fn remaining_ms(&mut self, key: &str, now_ms: i64) -> i64 {
        if !self.is_rate_limited(key, now_ms) {
            return 0;
        }
        self.until_ms
            .get(key)
            .map_or(0, |&until| until.saturating_sub(now_ms).max(0))
    }

    /// Mark `key` as rate-limited using an optional `Retry-After` header value (integer seconds).
    /// Non-positive or non-integer values (e.g. HTTP dates) fall back to [`Self::DEFAULT_BACKOFF_MS`].
    pub fn mark_rate_limited(&mut self, key: impl Into<String>, retry_after: Option<&str>, now_ms: i64) {
        let backoff_ms = retry_after
            .and_then(|s| s.trim().parse::<i64>().ok())
            .filter(|&secs| secs > 0)
            .map_or(Self::DEFAULT_BACKOFF_MS, |secs| secs.saturating_mul(1000));
        self.until_ms
            .insert(key.into(), now_ms.saturating_add(backoff_ms));
    }
}

// ---------------------------------------------------------------------------
// SoundParser (spec01 §7.4, spec04 §8.2)
// ---------------------------------------------------------------------------

/// Default volume when omitted (`SoundParser.DEFAULT_VOLUME`).
pub const SOUND_DEFAULT_VOLUME: f32 = 1.0;

/// Default pitch when omitted (`SoundParser.DEFAULT_PITCH`).
pub const SOUND_DEFAULT_PITCH: f32 = 1.0;

/// Parsed sound configuration (`SoundParser.Record`).
#[derive(Debug, Clone, PartialEq)]
pub struct SoundRecord {
    /// Stored lower-case (matching Java `Record.withSound`).
    pub sound: String,
    /// Stored upper-case (default `"MASTER"`).
    pub category: String,
    pub volume: f32,
    pub pitch: f32,
    pub seed: Option<i64>,
    pub public_sound: bool,
}

/// Errors returned by [`parse_sound`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SoundParseError {
    NoSoundName(String),
    InvalidNumber {
        field: &'static str,
        value: String,
        input: String,
    },
}

impl fmt::Display for SoundParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSoundName(s) => write!(f, "No sound name specified: {s}"),
            Self::InvalidNumber {
                field,
                value,
                input,
            } => write!(f, "Invalid number '{value}' for sound {field} '{input}'"),
        }
    }
}

impl std::error::Error for SoundParseError {}

/// Java `SoundParser.split(str, ',')`: collapses consecutive separators while preserving a
/// trailing empty token if the string ends with a separator.
fn sound_split_commas(s: &str) -> Vec<&str> {
    let mut result = Vec::new();
    let bytes = s.as_bytes();
    let mut start = 0usize;
    let mut i = 0usize;
    let mut matched = false;
    while let Some(&b) = bytes.get(i) {
        if b == b',' {
            if matched {
                if let Some(tok) = s.get(start..i) {
                    result.push(tok);
                }
                matched = false;
            }
            i += 1;
            start = i;
        } else {
            matched = true;
            i += 1;
        }
    }
    if matched {
        if let Some(tok) = s.get(start..i) {
            result.push(tok);
        }
    } else if bytes.last() == Some(&b',') {
        result.push("");
    }
    result
}

/// Parse `server.sound.value` verbatim like `SoundParser.parse`.
///
/// Returns `Ok(None)` for empty input or `"none"` (case-insensitive).
pub fn parse_sound(input: &str) -> Result<Option<SoundRecord>, SoundParseError> {
    if input.is_empty() || input.eq_ignore_ascii_case("none") {
        return Ok(None);
    }

    let cleaned: String = input.chars().filter(|&c| c != ' ').collect();
    let parts = sound_split_commas(&cleaned);
    let Some(&first) = parts.first() else {
        return Err(SoundParseError::NoSoundName(input.to_string()));
    };

    let (public_sound, name_part) = match first.strip_prefix('~') {
        Some(rest) => (true, rest),
        None => (false, first),
    };
    if name_part.is_empty() {
        return Err(SoundParseError::NoSoundName(input.to_string()));
    }

    let (category, sound_name) = match name_part.split_once('@') {
        Some((cat, snd)) => (cat.to_ascii_uppercase(), snd),
        None => ("MASTER".to_string(), name_part),
    };
    if sound_name.is_empty() {
        return Err(SoundParseError::NoSoundName(name_part.to_string()));
    }

    let sound = sound_name.to_ascii_lowercase();

    let volume = match parts.get(1) {
        Some(&v) if !v.is_empty() => {
            v.parse::<f32>().map_err(|_| SoundParseError::InvalidNumber {
                field: "volume",
                value: v.to_string(),
                input: input.to_string(),
            })?
        }
        _ => SOUND_DEFAULT_VOLUME,
    };

    let pitch = match parts.get(2) {
        Some(&p) if !p.is_empty() => {
            p.parse::<f32>().map_err(|_| SoundParseError::InvalidNumber {
                field: "pitch",
                value: p.to_string(),
                input: input.to_string(),
            })?
        }
        _ => SOUND_DEFAULT_PITCH,
    };

    let seed = match parts.get(3) {
        Some(&s) if !s.is_empty() => Some(s.parse::<i64>().map_err(|_| {
            SoundParseError::InvalidNumber {
                field: "seed",
                value: s.to_string(),
                input: input.to_string(),
            }
        })?),
        _ => None,
    };

    Ok(Some(SoundRecord {
        sound,
        category,
        volume,
        pitch,
        seed,
        public_sound,
    }))
}

/// Minecraft sound-path segments that contain an underscore themselves; an XSeries-style
/// enum name such as `BLOCK_NOTE_BLOCK_PLING` must keep them together (`block.note_block.pling`).
const SOUND_COMPOUND_SEGMENTS: &[&str] = &[
    "note_block",
    "experience_orb",
    "armor_stand",
    "item_frame",
    "glow_item_frame",
    "iron_golem",
    "snow_golem",
    "polar_bear",
    "cave_spider",
    "magma_cube",
    "wither_skeleton",
    "elder_guardian",
    "ender_dragon",
    "ender_eye",
    "ender_pearl",
    "end_portal",
    "wandering_trader",
    "zombie_villager",
    "zombified_piglin",
    "piglin_brute",
    "skeleton_horse",
    "zombie_horse",
    "puffer_fish",
    "tropical_fish",
    "amethyst_block",
    "amethyst_cluster",
    "fishing_bobber",
    "firework_rocket",
    "lightning_bolt",
    "wooden_door",
    "iron_door",
    "wooden_button",
    "stone_button",
    "wooden_trapdoor",
    "iron_trapdoor",
    "fence_gate",
    "pressure_plate",
    "chorus_flower",
    "chorus_fruit",
    "ender_chest",
    "brewing_stand",
    "enchantment_table",
    "level_up",
];

/// Convert the lower-cased sound name of a [`SoundRecord`] into a namespaced Minecraft sound
/// key for `player.play_custom_sound` (spec09 §7.2 port note).
///
/// - Already namespaced (`minecraft:...`, `ns:...`): returned unchanged.
/// - Dotted path (`block.note_block.pling`): `minecraft:` is prepended.
/// - XSeries/Bukkit enum style (`entity_player_teleport`): the underscores become dots, except
///   inside the well-known compound segments of `SOUND_COMPOUND_SEGMENTS`.
#[must_use]
pub fn sound_to_minecraft_key(sound_name: &str) -> String {
    let lower = sound_name.to_ascii_lowercase();
    if lower.contains(':') {
        return lower;
    }
    if lower.contains('.') {
        return format!("minecraft:{lower}");
    }
    let tokens: Vec<&str> = lower.split('_').collect();
    let mut segments: Vec<String> = Vec::with_capacity(tokens.len());
    let mut i = 0usize;
    while i < tokens.len() {
        let mut matched = 0usize;
        for take in (2..=3usize).rev() {
            let Some(slice) = tokens.get(i..i.saturating_add(take)) else {
                continue;
            };
            let joined = slice.join("_");
            if SOUND_COMPOUND_SEGMENTS.contains(&joined.as_str()) {
                segments.push(joined);
                matched = take;
                break;
            }
        }
        if matched == 0 {
            if let Some(tok) = tokens.get(i) {
                segments.push((*tok).to_string());
            }
            matched = 1;
        }
        i = i.saturating_add(matched);
    }
    format!("minecraft:{}", segments.join("."))
}

// ---------------------------------------------------------------------------
// SemanticVersion (spec01 §4.3)
// ---------------------------------------------------------------------------

/// Version comparator matching `api/semver/SemanticVersion.java` (including its length quirk).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticVersion {
    pub parts: Vec<i32>,
}

impl SemanticVersion {
    /// Parse a version string like `"15.12.7-SNAPSHOT"` (strips `-...` suffix before splitting).
    pub fn parse(version: &str) -> Result<Self, String> {
        let core = version.split('-').next().unwrap_or(version);
        let mut parts = Vec::new();
        for seg in core.split('.') {
            let n = seg
                .parse::<i32>()
                .map_err(|_| format!("invalid version segment '{seg}' in '{version}'"))?;
            parts.push(n);
        }
        if parts.is_empty() {
            return Err(format!("empty version '{version}'"));
        }
        Ok(Self { parts })
    }

    /// Reproduces `SemanticVersion.isNewerThan` (including quirk: `[15, 1, 2, 0]` is newer than `[15, 1, 2]`).
    #[must_use]
    pub fn is_newer_than(&self, other: &Self) -> bool {
        for (i, &mine) in self.parts.iter().enumerate() {
            let Some(&theirs) = other.parts.get(i) else {
                return true;
            };
            if mine > theirs {
                return true;
            }
            if mine < theirs {
                return false;
            }
        }
        false
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::model::base64_decode;

    // --- Ported SRHelpersTest ---

    #[test]
    fn hash_sha256_to_bytes_deterministic_and_32_bytes() {
        assert_eq!(hash_sha256_to_bytes(b"hello"), hash_sha256_to_bytes(b"hello"));
        assert_eq!(hash_sha256_to_bytes(b"test").len(), 32);
    }

    #[test]
    fn hash_sha256_to_hex_known_values() {
        assert_eq!(
            hash_sha256_str_to_hex("hello"),
            "2cf24dba5fb0a30e26e83b2ac5b9e29e1b161e5c1fa7425e73043362938b9824"
        );
        assert_eq!(
            hash_sha256_str_to_hex("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            hash_sha256_str_to_hex("https://example.com/skin.png"),
            "546c300ea109be60e6b15a0c198b808af90a46bc79c359c3fbec48a236537c02"
        );
        assert_ne!(
            hash_sha256_str_to_hex("hello"),
            hash_sha256_str_to_hex("world")
        );
    }

    #[test]
    fn hash_sha256_to_long_known_and_deterministic() {
        assert_eq!(hash_sha256_str_to_long("abc"), -5_010_229_573_455_851_542);
        assert_eq!(hash_sha256_str_to_long("test"), hash_sha256_str_to_long("test"));
        assert_ne!(
            hash_sha256_str_to_long("hello"),
            hash_sha256_str_to_long("world")
        );
    }

    #[test]
    fn encode_hash_to_textures_value_round_trip() {
        let encoded = encode_hash_to_textures_value("abc123");
        assert!(!encoded.is_empty());
        let decoded = base64_decode(&encoded).unwrap();
        assert_eq!(
            decoded,
            r#"{"textures":{"SKIN":{"url":"https://textures.minecraft.net/texture/abc123"}}}"#
        );
    }

    // --- Duration & date tests ---

    #[test]
    fn duration_format_cases() {
        assert_eq!(format_duration(0, DurationUnits::ENGLISH), "1 second");
        assert_eq!(format_duration(-5, DurationUnits::ENGLISH), "1 second");
        assert_eq!(format_duration(1, DurationUnits::ENGLISH), "1 second");
        assert_eq!(format_duration(65, DurationUnits::ENGLISH), "1 minute 5 seconds");
        assert_eq!(
            format_duration(90_061, DurationUnits::ENGLISH),
            "1 day 1 hour 1 minute 1 second"
        );
        assert_eq!(
            format_duration(2 * 86_400 + 3, DurationUnits::ENGLISH),
            "2 days 3 seconds"
        );
    }

    #[test]
    fn format_epoch_seconds_default_pattern() {
        // 2026-12-06 00:00:00 UTC
        assert_eq!(
            format_epoch_seconds("dd MMMM yyyy", 1_796_515_200).unwrap(),
            "06 December 2026"
        );
        assert_eq!(
            format_epoch_seconds("yyyy-MM-dd HH:mm:ss", 0).unwrap(),
            "1970-01-01 00:00:00"
        );
    }

    // --- Ported LocaleParserTest ---

    #[test]
    fn locale_parser_cases() {
        let en = parse_locale("en").unwrap();
        assert_eq!(en.language, "en");
        assert_eq!(en.region, None);
        assert_eq!(en.to_string(), "en");

        let en_us = parse_locale("en_US").unwrap();
        assert_eq!(en_us.language, "en");
        assert_eq!(en_us.region.as_deref(), Some("US"));
        assert_eq!(en_us.to_string(), "en_US");

        // Case normalisation
        let norm = parse_locale("EN_us").unwrap();
        assert_eq!(norm.to_string(), "en_US");

        // Hyphen quirk: parsed as single-part language
        let hyphen = parse_locale("en-US").unwrap();
        assert_eq!(hyphen.language, "en-us");
        assert_eq!(hyphen.region, None);

        assert!(parse_locale("a_b_c").is_none());

        let de = parse_locale_strict("de_DE").unwrap();
        assert_eq!(de.language, "de");
        assert_eq!(de.region.as_deref(), Some("DE"));

        let fr = parse_locale_strict("fr").unwrap();
        assert_eq!(fr.language, "fr");

        assert!(parse_locale_strict("a_b_c").is_err());
    }

    // --- Ported TristateTest ---

    #[test]
    fn tristate_cases() {
        assert_eq!(Tristate::from_bool(true), Tristate::True);
        assert_eq!(Tristate::from_bool(false), Tristate::False);
        assert!(Tristate::True.as_bool());
        assert!(!Tristate::False.as_bool());
        assert!(!Tristate::Undefined.as_bool());
    }

    // --- Ported ExpiringSetTest ---

    #[test]
    fn expiring_set_cases() {
        let mut set = ExpiringSet::new(60);
        set.add("item", 100);
        assert!(set.contains(&"item", 100));
        assert!(set.contains(&"item", 160));
        assert!(!set.contains(&"missing", 100));
        assert!(!set.contains(&"item", 161));

        set.add("a", 200);
        set.add("b", 200);
        assert!(set.contains(&"a", 210));
        assert!(set.contains(&"b", 210));
        assert!(!set.contains(&"c", 210));
    }

    // --- RateLimitBackoff tests ---

    #[test]
    fn rate_limit_backoff_cases() {
        let mut b = RateLimitBackoff::new();
        assert!(!b.is_rate_limited("mojang", 1_000));
        b.mark_rate_limited("mojang", Some("10"), 1_000);
        assert!(b.is_rate_limited("mojang", 5_000));
        assert_eq!(b.remaining_ms("mojang", 5_000), 6_000);
        assert!(!b.is_rate_limited("mojang", 11_000));

        // Non-numeric Retry-After falls back to 60s
        b.mark_rate_limited("mojang", Some("Wed, 21 Oct 2026 07:28:00 GMT"), 20_000);
        assert_eq!(b.remaining_ms("mojang", 20_000), 60_000);
    }

    // --- Ported SoundParserTest ---

    #[test]
    fn sound_parser_cases() {
        assert_eq!(parse_sound("").unwrap(), None);
        assert_eq!(parse_sound("none").unwrap(), None);
        assert_eq!(parse_sound("NONE").unwrap(), None);

        let rec = parse_sound("block.note_block.pling").unwrap().unwrap();
        assert_eq!(rec.sound, "block.note_block.pling");
        assert_eq!(rec.category, "MASTER");
        assert_eq!(rec.volume, SOUND_DEFAULT_VOLUME);
        assert_eq!(rec.pitch, SOUND_DEFAULT_PITCH);
        assert_eq!(rec.seed, None);
        assert!(!rec.public_sound);

        let rec = parse_sound("~records@block.note_block.pling").unwrap().unwrap();
        assert_eq!(rec.sound, "block.note_block.pling");
        assert_eq!(rec.category, "RECORDS");
        assert!(rec.public_sound);

        let rec = parse_sound("~block.note_block.pling").unwrap().unwrap();
        assert_eq!(rec.sound, "block.note_block.pling");
        assert!(rec.public_sound);

        let rec = parse_sound("ENTITY_PLAYER_TELEPORT, 0.7").unwrap().unwrap();
        assert_eq!(rec.sound, "entity_player_teleport");
        assert_eq!(rec.category, "MASTER");
        assert_eq!(rec.volume, 0.7);
        assert_eq!(rec.pitch, 1.0);

        let rec = parse_sound("block.note_block.pling,0.5,2.0").unwrap().unwrap();
        assert_eq!(rec.volume, 0.5);
        assert_eq!(rec.pitch, 2.0);

        let rec = parse_sound("~records@block.note_block.pling,0.8,1.5,99")
            .unwrap()
            .unwrap();
        assert_eq!(rec.category, "RECORDS");
        assert_eq!(rec.sound, "block.note_block.pling");
        assert_eq!(rec.volume, 0.8);
        assert_eq!(rec.pitch, 1.5);
        assert_eq!(rec.seed, Some(99));

        assert!(matches!(
            parse_sound("sound,abc"),
            Err(SoundParseError::InvalidNumber { field: "volume", .. })
        ));
        assert!(matches!(
            parse_sound("sound,1.0,abc"),
            Err(SoundParseError::InvalidNumber { field: "pitch", .. })
        ));
        assert!(matches!(
            parse_sound("sound,1.0,1.0,abc"),
            Err(SoundParseError::InvalidNumber { field: "seed", .. })
        ));
        assert!(matches!(
            parse_sound("category@"),
            Err(SoundParseError::NoSoundName(_))
        ));
    }

    #[test]
    fn semantic_version_quirk() {
        let a = SemanticVersion::parse("15.1.2.0").unwrap();
        let b = SemanticVersion::parse("15.1.2").unwrap();
        assert!(a.is_newer_than(&b));
        assert!(!b.is_newer_than(&a));
        let c = SemanticVersion::parse("15.12.7-SNAPSHOT").unwrap();
        assert!(c.is_newer_than(&a));
    }

    #[test]
    fn sound_key_mapping() {
        assert_eq!(sound_to_minecraft_key("entity_player_teleport"), "minecraft:entity.player.teleport");
        assert_eq!(sound_to_minecraft_key("block_note_block_pling"), "minecraft:block.note_block.pling");
        assert_eq!(sound_to_minecraft_key("block.note_block.pling"), "minecraft:block.note_block.pling");
        assert_eq!(sound_to_minecraft_key("minecraft:entity.experience_orb.pickup"), "minecraft:entity.experience_orb.pickup");
        assert_eq!(sound_to_minecraft_key("entity_experience_orb_pickup"), "minecraft:entity.experience_orb.pickup");
        assert_eq!(sound_to_minecraft_key("custom:foo.bar"), "custom:foo.bar");
    }
}
