//! Core property, texture, API result, and storage domain model types (spec01 §2, spec02 §2).

use std::fmt;

use base64::Engine as _;
use base64::alphabet::STANDARD as STANDARD_ALPHABET;
use base64::engine::{DecodePaddingMode, GeneralPurpose, GeneralPurposeConfig};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Padding-tolerant standard RFC 4648 base64 decoder matching Java's `Base64.getDecoder()`.
/// Rejects whitespace, newlines, and URL-safe alphabet characters (`-`, `_`), while accepting
/// missing `=` padding (e.g. the bundled `steve` skin).
const JAVA_BASE64_DECODER: GeneralPurpose = GeneralPurpose::new(
    &STANDARD_ALPHABET,
    GeneralPurposeConfig::new().with_decode_padding_mode(DecodePaddingMode::Indifferent),
);

/// Standard padded base64 encoder matching Java's `Base64.getEncoder()`.
const JAVA_BASE64_ENCODER: GeneralPurpose = base64::engine::general_purpose::STANDARD;

const TEXTURE_URL_PREFIX_HTTP: &str = "http://textures.minecraft.net/texture/";
const TEXTURE_URL_PREFIX_HTTPS: &str = "https://textures.minecraft.net/texture/";
const DATA_URI_PNG_PREFIX: &str = "data:image/png;base64,";

/// Errors produced when decoding a [`SkinProperty`] or inspecting a [`SkinIdentifier`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PropertyError {
    /// Input was not valid standard base64.
    InvalidBase64(String),
    /// Decoded base64 bytes were not valid UTF-8.
    InvalidUtf8(String),
    /// Decoded string was not valid Mojang profile JSON (including empty string).
    InvalidJson(String),
    /// Profile JSON did not contain `textures.SKIN`.
    MissingSkinTexture,
    /// `player_unique_id()` called on a non-`PLAYER` [`SkinIdentifier`].
    NotAPlayerIdentifier,
    /// `PLAYER` [`SkinIdentifier`] held an unparseable UUID string.
    InvalidPlayerUuid(String),
}

impl fmt::Display for PropertyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidBase64(msg) => write!(f, "invalid base64: {msg}"),
            Self::InvalidUtf8(msg) => write!(f, "invalid utf-8 in decoded base64: {msg}"),
            Self::InvalidJson(msg) => write!(f, "invalid profile textures JSON: {msg}"),
            Self::MissingSkinTexture => write!(f, "profile textures JSON has no SKIN entry"),
            Self::NotAPlayerIdentifier => {
                write!(f, "This skin identifier is not for a player skin.")
            }
            Self::InvalidPlayerUuid(s) => write!(f, "invalid player UUID in identifier: {s}"),
        }
    }
}

impl std::error::Error for PropertyError {}

/// Signed Minecraft `textures` profile property (`api/property/SkinProperty.java`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SkinProperty {
    pub value: String,
    pub signature: String,
}

impl SkinProperty {
    /// Profile property name used on the wire and in game profiles.
    pub const TEXTURES_NAME: &'static str = "textures";

    /// Construct a `SkinProperty` (empty strings are permitted; see [`Self::empty`]).
    #[must_use]
    pub fn of(value: impl Into<String>, signature: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            signature: signature.into(),
        }
    }

    /// The empty skin sentinel (`PropertyUtils.EMPTY_SKIN`), used to clear a player's skin.
    #[must_use]
    pub fn empty() -> Self {
        Self {
            value: String::new(),
            signature: String::new(),
        }
    }

    /// Returns `true` if both value and signature are empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.value.is_empty() && self.signature.is_empty()
    }

    /// Parse a raw game-profile property (`SkinProperty.tryParse`).
    ///
    /// Returns `None` if `name != "textures"` (case-sensitive), if either `value` or `signature`
    /// is `None`, or if either is empty. Unsigned properties are therefore treated as no skin.
    #[must_use]
    pub fn try_parse(name: &str, value: Option<&str>, signature: Option<&str>) -> Option<Self> {
        if name != Self::TEXTURES_NAME {
            return None;
        }
        let value = value?;
        let signature = signature?;
        if value.is_empty() || signature.is_empty() {
            return None;
        }
        Some(Self::of(value, signature))
    }

    /// Decode the base64 `value` into a [`MojangProfileResponse`].
    pub fn profile_data(&self) -> Result<MojangProfileResponse, PropertyError> {
        get_skin_profile_data(&self.value)
    }

    /// Extract the full `textures.SKIN.url` from this property.
    pub fn texture_url(&self) -> Result<String, PropertyError> {
        get_skin_texture_url(&self.value)
    }

    /// Extract the texture hash (stripping `http(s)://textures.minecraft.net/texture/`).
    pub fn texture_hash(&self) -> Result<String, PropertyError> {
        get_skin_texture_hash(&self.value)
    }

    /// Extract the [`SkinVariant`] (`Slim` iff `metadata.model` equals `"slim"` ignoring case).
    pub fn variant(&self) -> Result<SkinVariant, PropertyError> {
        get_skin_variant(&self.value)
    }
}

/// Skin arm model (`api/property/SkinVariant.java`). Declaration order matches Java ordinals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum SkinVariant {
    Classic,
    Slim,
}

impl SkinVariant {
    /// Upper-case Java enum name (`"CLASSIC"` or `"SLIM"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Classic => "CLASSIC",
            Self::Slim => "SLIM",
        }
    }

    /// Lower-case wire name (`"classic"` or `"slim"`).
    #[must_use]
    pub const fn as_lower(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Slim => "slim",
        }
    }

    /// Parse case-insensitively (`"classic"` / `"slim"`).
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        if s.eq_ignore_ascii_case("classic") {
            Some(Self::Classic)
        } else if s.eq_ignore_ascii_case("slim") {
            Some(Self::Slim)
        } else {
            None
        }
    }
}

impl fmt::Display for SkinVariant {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Kind of skin stored or referenced (`api/property/SkinType.java`).
/// Declaration order matches Java ordinals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum SkinType {
    Player,
    Url,
    Custom,
    Legacy,
}

impl SkinType {
    /// Upper-case Java enum name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Player => "PLAYER",
            Self::Url => "URL",
            Self::Custom => "CUSTOM",
            Self::Legacy => "LEGACY",
        }
    }

    /// Lower-case wire name.
    #[must_use]
    pub const fn as_lower(self) -> &'static str {
        match self {
            Self::Player => "player",
            Self::Url => "url",
            Self::Custom => "custom",
            Self::Legacy => "legacy",
        }
    }

    /// Parse case-insensitively.
    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        if s.eq_ignore_ascii_case("player") {
            Some(Self::Player)
        } else if s.eq_ignore_ascii_case("url") {
            Some(Self::Url)
        } else if s.eq_ignore_ascii_case("custom") {
            Some(Self::Custom)
        } else if s.eq_ignore_ascii_case("legacy") {
            Some(Self::Legacy)
        } else {
            None
        }
    }
}

impl fmt::Display for SkinType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Unique key identifying a skin across storage, history and favourites (`api/property/SkinIdentifier.java`).
///
/// JSON field names match SkinsRestorer's `IdentifierFile` (`identifier`, optional `skinVariant`, `type`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SkinIdentifier {
    pub identifier: String,
    #[serde(rename = "skinVariant", skip_serializing_if = "Option::is_none", default)]
    pub skin_variant: Option<SkinVariant>,
    #[serde(rename = "type")]
    pub skin_type: SkinType,
}

impl SkinIdentifier {
    /// `SkinIdentifier.ofPlayer(uuid)`: lower-case dashed UUID, `skin_variant = None`, `PLAYER`.
    #[must_use]
    pub fn of_player(uuid: Uuid) -> Self {
        Self {
            identifier: uuid.hyphenated().to_string(),
            skin_variant: None,
            skin_type: SkinType::Player,
        }
    }

    /// `SkinIdentifier.ofURL(url, variant)`: URL unchanged, optional variant, `URL`.
    #[must_use]
    pub fn of_url(url: impl Into<String>, variant: Option<SkinVariant>) -> Self {
        Self {
            identifier: url.into(),
            skin_variant: variant,
            skin_type: SkinType::Url,
        }
    }

    /// `SkinIdentifier.ofCustom(name)`: lower-cases `name` (Unicode/ROOT), `skin_variant = None`, `CUSTOM`.
    #[must_use]
    pub fn of_custom(name: &str) -> Self {
        Self {
            identifier: name.to_lowercase(),
            skin_variant: None,
            skin_type: SkinType::Custom,
        }
    }

    /// `SkinIdentifier.of(id, variant, type)`: raw constructor used by storage (does NOT lower-case).
    #[must_use]
    pub fn of(
        identifier: impl Into<String>,
        skin_variant: Option<SkinVariant>,
        skin_type: SkinType,
    ) -> Self {
        Self {
            identifier: identifier.into(),
            skin_variant,
            skin_type,
        }
    }

    /// `getPlayerUniqueId()`: returns the player's UUID if `skin_type == SkinType::Player`.
    pub fn player_unique_id(&self) -> Result<Uuid, PropertyError> {
        if self.skin_type != SkinType::Player {
            return Err(PropertyError::NotAPlayerIdentifier);
        }
        crate::uuid_utils::parse_unique_id_nullable(&self.identifier)
            .ok_or_else(|| PropertyError::InvalidPlayerUuid(self.identifier.clone()))
    }
}

/// Result of resolving a skin input (`api/property/InputDataResult.java`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputDataResult {
    pub identifier: SkinIdentifier,
    pub property: SkinProperty,
}

impl InputDataResult {
    #[must_use]
    pub fn of(identifier: SkinIdentifier, property: SkinProperty) -> Self {
        Self {
            identifier,
            property,
        }
    }
}

/// Result of a Mojang player skin lookup (`api/property/MojangSkinDataResult.java`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MojangSkinDataResult {
    #[serde(rename = "uniqueId")]
    pub unique_id: Uuid,
    #[serde(rename = "skinProperty")]
    pub skin_property: SkinProperty,
}

impl MojangSkinDataResult {
    #[must_use]
    pub fn of(unique_id: Uuid, skin_property: SkinProperty) -> Self {
        Self {
            unique_id,
            skin_property,
        }
    }
}

/// Result of generating a URL skin via MineSkin (`api/connections/model/MineSkinResponse.java`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MineSkinResponse {
    pub property: SkinProperty,
    #[serde(rename = "mineSkinId")]
    pub mine_skin_id: String,
    #[serde(rename = "requestedVariant", skip_serializing_if = "Option::is_none", default)]
    pub requested_variant: Option<SkinVariant>,
    #[serde(rename = "generatedVariant")]
    pub generated_variant: SkinVariant,
}

impl MineSkinResponse {
    #[must_use]
    pub fn of(
        property: SkinProperty,
        mine_skin_id: impl Into<String>,
        requested_variant: Option<SkinVariant>,
        generated_variant: SkinVariant,
    ) -> Self {
        Self {
            property,
            mine_skin_id: mine_skin_id.into(),
            requested_variant,
            generated_variant,
        }
    }
}

// ---------------------------------------------------------------------------
// Storage domain model types (spec02 §2)
// ---------------------------------------------------------------------------

/// Wrapper around a serialized Minecraft JSON text component string (`ComponentString`).
/// Serialized transparently as a JSON string, matching `FileAdapter`'s `ComponentStringSerializer`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ComponentString(pub String);

impl ComponentString {
    #[must_use]
    pub fn new(json_string: impl Into<String>) -> Self {
        Self(json_string.into())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Stored per-player skin selection and flags (`storage/model/player/PlayerData.java`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerData {
    #[serde(rename = "uniqueId")]
    pub unique_id: Uuid,
    #[serde(rename = "skinIdentifier", skip_serializing_if = "Option::is_none", default)]
    pub skin_identifier: Option<SkinIdentifier>,
    #[serde(rename = "offlineModeWarningDismissed", default)]
    pub offline_mode_warning_dismissed: bool,
}

impl PlayerData {
    #[must_use]
    pub fn of(
        unique_id: Uuid,
        skin_identifier: Option<SkinIdentifier>,
        offline_mode_warning_dismissed: bool,
    ) -> Self {
        Self {
            unique_id,
            skin_identifier,
            offline_mode_warning_dismissed,
        }
    }
}

/// Entry in a player's skin history (`storage/model/player/HistoryData.java`).
/// `timestamp` is epoch **seconds**.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HistoryData {
    pub timestamp: i64,
    #[serde(rename = "skinIdentifier")]
    pub skin_identifier: SkinIdentifier,
}

impl HistoryData {
    #[must_use]
    pub fn of(timestamp: i64, skin_identifier: SkinIdentifier) -> Self {
        Self {
            timestamp,
            skin_identifier,
        }
    }
}

/// Entry in a player's favourite skins (`storage/model/player/FavouriteData.java`).
/// `timestamp` is epoch **seconds**.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FavouriteData {
    pub timestamp: i64,
    #[serde(rename = "skinIdentifier")]
    pub skin_identifier: SkinIdentifier,
}

impl FavouriteData {
    #[must_use]
    pub fn of(timestamp: i64, skin_identifier: SkinIdentifier) -> Self {
        Self {
            timestamp,
            skin_identifier,
        }
    }
}

/// Pre-v15 player → skin-name link (`storage/model/player/LegacyPlayerData.java`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegacyPlayerData {
    #[serde(rename = "playerName")]
    pub player_name: String,
    #[serde(rename = "skinName")]
    pub skin_name: String,
}

/// Stored Mojang player skin (`storage/model/skin/PlayerSkinData.java`).
/// `timestamp` is epoch **seconds** (when fetched/stored), NOT milliseconds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerSkinData {
    #[serde(rename = "uniqueId")]
    pub unique_id: Uuid,
    #[serde(rename = "lastKnownName")]
    pub last_known_name: String,
    pub property: SkinProperty,
    pub timestamp: i64,
}

/// Stored MineSkin URL skin (`storage/model/skin/URLSkinData.java`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct URLSkinData {
    pub url: String,
    #[serde(rename = "mineSkinId")]
    pub mine_skin_id: String,
    pub property: SkinProperty,
    #[serde(rename = "skinVariant")]
    pub skin_variant: SkinVariant,
}

/// Default variant index for a URL skin (`storage/model/skin/URLIndexData.java`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct URLIndexData {
    pub url: String,
    #[serde(rename = "skinVariant")]
    pub skin_variant: SkinVariant,
}

/// Stored custom skin (`storage/model/skin/CustomSkinData.java`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomSkinData {
    #[serde(rename = "skinName")]
    pub skin_name: String,
    #[serde(rename = "displayName", skip_serializing_if = "Option::is_none", default)]
    pub display_name: Option<ComponentString>,
    pub property: SkinProperty,
}

impl CustomSkinData {
    /// Construct a `CustomSkinData`, lower-casing `skin_name` via [`crate::validation::sanitize_custom_skin_name`].
    #[must_use]
    pub fn of(
        skin_name: &str,
        display_name: Option<ComponentString>,
        property: SkinProperty,
    ) -> Self {
        Self {
            skin_name: crate::validation::sanitize_custom_skin_name(skin_name),
            display_name,
            property,
        }
    }
}

/// Pre-v15 expiring skin (`storage/model/skin/LegacySkinData.java`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegacySkinData {
    #[serde(rename = "skinName")]
    pub skin_name: String,
    pub property: SkinProperty,
}

/// Cached Mojang name → UUID lookup (`storage/model/cache/MojangCacheData.java`).
/// `unique_id == None` caches a negative lookup (not premium / does not exist).
/// `timestamp` is epoch **seconds**.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MojangCacheData {
    #[serde(rename = "uniqueId", skip_serializing_if = "Option::is_none", default)]
    pub unique_id: Option<Uuid>,
    pub timestamp: i64,
}

/// Stored per-player command cooldown (`StorageAdapter.StorageCooldown`).
/// `creation_time` is epoch **seconds**, `duration` is **seconds**.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StorageCooldown {
    pub owner: Uuid,
    #[serde(rename = "groupName")]
    pub group_name: String,
    #[serde(rename = "creationTime")]
    pub creation_time: i64,
    pub duration: i64,
}

/// Parsed skin input with optional explicit type prefix (`storage/SkinInput.java`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SkinInput {
    pub name: String,
    pub type_hint: Option<SkinType>,
}

impl SkinInput {
    /// Case-sensitive prefix parser: `"player:"` → `PLAYER`, `"custom:"` → `CUSTOM`, else `None`.
    /// No trimming is performed.
    #[must_use]
    pub fn parse(input: &str) -> Self {
        if let Some(rest) = input.strip_prefix("player:") {
            Self {
                name: rest.to_string(),
                type_hint: Some(SkinType::Player),
            }
        } else if let Some(rest) = input.strip_prefix("custom:") {
            Self {
                name: rest.to_string(),
                type_hint: Some(SkinType::Custom),
            }
        } else {
            Self {
                name: input.to_string(),
                type_hint: None,
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Textures JSON DTOs (spec01 §2.2 - §2.4)
// ---------------------------------------------------------------------------

/// Decoded JSON inside a `SkinProperty.value` (`api/model/MojangProfileResponse.java`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MojangProfileResponse {
    /// Milliseconds since Unix epoch (defaults to `0` if missing).
    #[serde(default)]
    pub timestamp: i64,
    /// Undashed UUID string of the profile.
    #[serde(rename = "profileId", default)]
    pub profile_id: Option<String>,
    /// Profile username.
    #[serde(rename = "profileName", default)]
    pub profile_name: Option<String>,
    /// Defaults to `false` if missing.
    #[serde(rename = "signatureRequired", default)]
    pub signature_required: bool,
    #[serde(default)]
    pub textures: Option<MojangProfileTextures>,
}

/// `textures` object inside [`MojangProfileResponse`] (`api/model/MojangProfileTextures.java`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MojangProfileTextures {
    #[serde(rename = "SKIN", default)]
    pub skin: Option<MojangProfileTexture>,
    #[serde(rename = "CAPE", default)]
    pub cape: Option<MojangProfileTexture>,
}

/// Individual texture entry (`api/model/MojangProfileTexture.java`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MojangProfileTexture {
    pub url: String,
    #[serde(default)]
    pub metadata: Option<MojangProfileTextureMeta>,
}

impl MojangProfileTexture {
    /// Strips `^https?://textures\.minecraft\.net/texture/` from `url`; returns `url` unchanged
    /// for any other host/prefix (e.g. Ely.by).
    #[must_use]
    pub fn texture_hash(&self) -> &str {
        self.url
            .strip_prefix(TEXTURE_URL_PREFIX_HTTPS)
            .or_else(|| self.url.strip_prefix(TEXTURE_URL_PREFIX_HTTP))
            .unwrap_or(&self.url)
    }
}

/// Optional `metadata` on a [`MojangProfileTexture`] (`api/model/MojangProfileTextureMeta.java`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MojangProfileTextureMeta {
    #[serde(default)]
    pub model: Option<String>,
}

// ---------------------------------------------------------------------------
// Base64Utils & PropertyUtils (spec01 §2.3, §2.5)
// ---------------------------------------------------------------------------

/// Standard padded base64 encoding of UTF-8 bytes (`Base64Utils.encode`).
#[must_use]
pub fn base64_encode(input: &str) -> String {
    JAVA_BASE64_ENCODER.encode(input.as_bytes())
}

/// Padding-tolerant standard base64 decoding into a UTF-8 string (`Base64Utils.decode`).
pub fn base64_decode(input: &str) -> Result<String, PropertyError> {
    let bytes = JAVA_BASE64_DECODER
        .decode(input.as_bytes())
        .map_err(|e| PropertyError::InvalidBase64(e.to_string()))?;
    String::from_utf8(bytes).map_err(|e| PropertyError::InvalidUtf8(e.to_string()))
}

/// Encode raw bytes as a `data:image/png;base64,...` URI (`Base64Utils.encodePNGAsUrl`).
#[must_use]
pub fn encode_png_as_url(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(DATA_URI_PNG_PREFIX.len() + (bytes.len() / 3 + 1) * 4);
    out.push_str(DATA_URI_PNG_PREFIX);
    JAVA_BASE64_ENCODER.encode_string(bytes, &mut out);
    out
}

/// Decode a base64-encoded Mojang textures JSON string (`PropertyUtils.getSkinProfileData`).
pub fn get_skin_profile_data(base64_value: &str) -> Result<MojangProfileResponse, PropertyError> {
    let json = base64_decode(base64_value)?;
    serde_json::from_str::<MojangProfileResponse>(&json)
        .map_err(|e| PropertyError::InvalidJson(e.to_string()))
}

/// Extract `textures.SKIN.url` from a base64 textures value (`PropertyUtils.getSkinTextureUrl`).
pub fn get_skin_texture_url(base64_value: &str) -> Result<String, PropertyError> {
    let profile = get_skin_profile_data(base64_value)?;
    profile
        .textures
        .and_then(|t| t.skin)
        .map(|s| s.url)
        .ok_or(PropertyError::MissingSkinTexture)
}

/// Extract the texture hash from a base64 textures value (`PropertyUtils.getSkinTextureHash`).
pub fn get_skin_texture_hash(base64_value: &str) -> Result<String, PropertyError> {
    let profile = get_skin_profile_data(base64_value)?;
    profile
        .textures
        .and_then(|t| t.skin)
        .map(|s| s.texture_hash().to_string())
        .ok_or(PropertyError::MissingSkinTexture)
}

/// Extract the [`SkinVariant`] from a base64 textures value (`PropertyUtils.getSkinVariant`).
///
/// Errors if `textures` or `SKIN` is absent (reproducing Java's failure mode safely without panicking).
/// Treats anything other than `"slim"` (case-insensitive) — including absent metadata — as `Classic`.
pub fn get_skin_variant(base64_value: &str) -> Result<SkinVariant, PropertyError> {
    let profile = get_skin_profile_data(base64_value)?;
    let skin = profile
        .textures
        .and_then(|t| t.skin)
        .ok_or(PropertyError::MissingSkinTexture)?;
    let is_slim = skin
        .metadata
        .and_then(|m| m.model)
        .is_some_and(|m| m.eq_ignore_ascii_case("slim"));
    Ok(if is_slim {
        SkinVariant::Slim
    } else {
        SkinVariant::Classic
    })
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    // Real unpadded base64 value of hardcoded `steve` from hardcoded_skins.json
    const HARDCODED_STEVE_VALUE: &str = "ewogICJ0aW1lc3RhbXAiIDogMTU4Nzc0NTY0NTA2NCwKICAicHJvZmlsZUlkIiA6ICJlNzkzYjJjYTdhMmY0MTI2YTA5ODA5MmQ3Yzk5NDE3YiIsCiAgInByb2ZpbGVOYW1lIiA6ICJUaGVfSG9zdGVyX01hbiIsCiAgInRleHR1cmVzIiA6IHsKICAgICJTS0lOIiA6IHsKICAgICAgInVybCIgOiAiaHR0cDovL3RleHR1cmVzLm1pbmVjcmFmdC5uZXQvdGV4dHVyZS82ZDNiMDZjMzg1MDRmZmMwMjI5Yjk0OTIxNDdjNjlmY2Y1OWZkMmVkNzg4NWY3ODUwMjE1MmY3N2I0ZDUwZGUxIgogICAgfQogIH0KfQ";

    // Real slim `alex` JSON from spec01 §2.2
    const ALEX_JSON: &str = r#"{
  "timestamp" : 1671971087927,
  "profileId" : "de140af3cf234fc492be173f660735bb",
  "profileName" : "SRTeam",
  "signatureRequired" : true,
  "textures" : {
    "SKIN" : {
      "url" : "http://textures.minecraft.net/texture/fb9ab3483f8106ecc9e76bd47c71312b0f16a58784d606864f3b3e9cb1fd7b6c",
      "metadata" : { "model" : "slim" }
    }
  }
}"#;

    // --- Ported Base64UtilsTest ---

    #[test]
    fn base64_encode_decode_round_trip() {
        let original = "Hello, World!";
        let encoded = base64_encode(original);
        assert_eq!(original, base64_decode(&encoded).unwrap());
    }

    #[test]
    fn base64_encode_produces_standard_base64() {
        assert_eq!("dGVzdA==", base64_encode("test"));
    }

    #[test]
    fn base64_decode_known_value_with_and_without_padding() {
        assert_eq!("test", base64_decode("dGVzdA==").unwrap());
        assert_eq!("test", base64_decode("dGVzdA").unwrap());
    }

    #[test]
    fn base64_decode_rejects_whitespace_and_urlsafe() {
        assert!(base64_decode("dGVz\ndA==").is_err());
        assert!(base64_decode("dGVz dA==").is_err());
        assert!(base64_decode("ab-cd_ef").is_err());
    }

    #[test]
    fn encode_png_as_url_bytes_and_round_trip() {
        let fake_png = [0x89u8, 0x50, 0x4E, 0x47];
        let uri = encode_png_as_url(&fake_png);
        assert!(uri.starts_with("data:image/png;base64,"));

        let data = b"fake png data";
        let data_uri = encode_png_as_url(data);
        let b64_part = data_uri.strip_prefix("data:image/png;base64,").unwrap();
        let decoded = JAVA_BASE64_DECODER.decode(b64_part).unwrap();
        assert_eq!(data.as_slice(), decoded.as_slice());
    }

    // --- PropertyUtils & Textures JSON tests ---

    #[test]
    fn decode_unpadded_hardcoded_steve() {
        assert_eq!(HARDCODED_STEVE_VALUE.len() % 4, 2);
        let prop = SkinProperty::of(HARDCODED_STEVE_VALUE, "sig");
        let profile = prop.profile_data().unwrap();
        assert_eq!(profile.timestamp, 1_587_745_645_064);
        assert_eq!(
            profile.profile_id.as_deref(),
            Some("e793b2ca7a2f4126a098092d7c99417b")
        );
        assert_eq!(profile.profile_name.as_deref(), Some("The_Hoster_Man"));
        assert!(!profile.signature_required);
        assert_eq!(prop.variant().unwrap(), SkinVariant::Classic);
        assert_eq!(
            prop.texture_url().unwrap(),
            "http://textures.minecraft.net/texture/6d3b06c38504ffc0229b9492147c69fcf59fd2ed7885f78502152f77b4d50de1"
        );
        assert_eq!(
            prop.texture_hash().unwrap(),
            "6d3b06c38504ffc0229b9492147c69fcf59fd2ed7885f78502152f77b4d50de1"
        );
    }

    #[test]
    fn decode_slim_alex() {
        let encoded = base64_encode(ALEX_JSON);
        let prop = SkinProperty::of(encoded, "sig");
        let profile = prop.profile_data().unwrap();
        assert_eq!(profile.timestamp, 1_671_971_087_927);
        assert_eq!(
            profile.profile_id.as_deref(),
            Some("de140af3cf234fc492be173f660735bb")
        );
        assert_eq!(profile.profile_name.as_deref(), Some("SRTeam"));
        assert!(profile.signature_required);
        assert_eq!(prop.variant().unwrap(), SkinVariant::Slim);
        assert_eq!(
            prop.texture_hash().unwrap(),
            "fb9ab3483f8106ecc9e76bd47c71312b0f16a58784d606864f3b3e9cb1fd7b6c"
        );
    }

    #[test]
    fn texture_hash_only_strips_minecraft_net_prefix() {
        let https_tex = MojangProfileTexture {
            url: "https://textures.minecraft.net/texture/abcdef123".into(),
            metadata: None,
        };
        assert_eq!(https_tex.texture_hash(), "abcdef123");

        let elyby_tex = MojangProfileTexture {
            url: "https://ely.by/storage/skins/abcdef123.png".into(),
            metadata: None,
        };
        assert_eq!(
            elyby_tex.texture_hash(),
            "https://ely.by/storage/skins/abcdef123.png"
        );
    }

    #[test]
    fn variant_case_insensitive_slim_and_defaults_classic() {
        let upper_slim = base64_encode(
            r#"{"textures":{"SKIN":{"url":"http://textures.minecraft.net/texture/x","metadata":{"model":"SLIM"}}}}"#,
        );
        assert_eq!(get_skin_variant(&upper_slim).unwrap(), SkinVariant::Slim);

        let unknown_model = base64_encode(
            r#"{"textures":{"SKIN":{"url":"http://textures.minecraft.net/texture/x","metadata":{"model":"other"}}}}"#,
        );
        assert_eq!(
            get_skin_variant(&unknown_model).unwrap(),
            SkinVariant::Classic
        );

        let missing_fields = base64_encode(
            r#"{"textures":{"SKIN":{"url":"http://textures.minecraft.net/texture/x"}}}"#,
        );
        let p = get_skin_profile_data(&missing_fields).unwrap();
        assert_eq!(p.timestamp, 0);
        assert!(!p.signature_required);
    }

    #[test]
    fn missing_skin_or_empty_skin_returns_error() {
        let empty = SkinProperty::empty();
        assert!(empty.is_empty());
        assert!(matches!(empty.profile_data(), Err(PropertyError::InvalidJson(_))));
        assert!(empty.variant().is_err());

        let cape_only = base64_encode(
            r#"{"timestamp":1,"textures":{"CAPE":{"url":"http://textures.minecraft.net/texture/cape"}}}"#,
        );
        assert!(get_skin_profile_data(&cape_only).is_ok());
        assert_eq!(
            get_skin_texture_url(&cape_only),
            Err(PropertyError::MissingSkinTexture)
        );
        assert_eq!(
            get_skin_variant(&cape_only),
            Err(PropertyError::MissingSkinTexture)
        );
    }

    #[test]
    fn skin_property_try_parse_rules() {
        assert!(SkinProperty::try_parse("textures", Some("v"), Some("s")).is_some());
        assert!(SkinProperty::try_parse("TEXTURES", Some("v"), Some("s")).is_none());
        assert!(SkinProperty::try_parse("other", Some("v"), Some("s")).is_none());
        assert!(SkinProperty::try_parse("textures", None, Some("s")).is_none());
        assert!(SkinProperty::try_parse("textures", Some("v"), None).is_none());
        assert!(SkinProperty::try_parse("textures", Some(""), Some("s")).is_none());
        assert!(SkinProperty::try_parse("textures", Some("v"), Some("")).is_none());
    }

    #[test]
    fn skin_identifier_factories_equality_and_json() {
        let uuid = Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap();
        let p = SkinIdentifier::of_player(uuid);
        assert_eq!(p.identifier, "069a79f4-44e9-4726-a5be-fca90e38aaf5");
        assert_eq!(p.skin_variant, None);
        assert_eq!(p.skin_type, SkinType::Player);
        assert_eq!(p.player_unique_id().unwrap(), uuid);

        let c = SkinIdentifier::of_custom("MySkin");
        assert_eq!(c.identifier, "myskin");
        assert_eq!(c.skin_type, SkinType::Custom);
        assert_eq!(c.player_unique_id(), Err(PropertyError::NotAPlayerIdentifier));

        // Raw `of` does NOT lower-case
        let raw = SkinIdentifier::of("MySkin", None, SkinType::Custom);
        assert_eq!(raw.identifier, "MySkin");
        assert_ne!(raw, c);

        // URL variants are distinct in equality
        let u_slim = SkinIdentifier::of_url("https://example.com/skin.png", Some(SkinVariant::Slim));
        let u_classic =
            SkinIdentifier::of_url("https://example.com/skin.png", Some(SkinVariant::Classic));
        assert_ne!(u_slim, u_classic);

        let json = serde_json::to_string(&u_slim).unwrap();
        assert_eq!(
            json,
            r#"{"identifier":"https://example.com/skin.png","skinVariant":"SLIM","type":"URL"}"#
        );
        let parsed: SkinIdentifier = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, u_slim);

        let custom_json = serde_json::to_string(&c).unwrap();
        assert_eq!(custom_json, r#"{"identifier":"myskin","type":"CUSTOM"}"#);
    }

    #[test]
    fn skin_input_prefix_parsing() {
        assert_eq!(
            SkinInput::parse("player:Notch"),
            SkinInput {
                name: "Notch".into(),
                type_hint: Some(SkinType::Player)
            }
        );
        assert_eq!(
            SkinInput::parse("custom:MySkin"),
            SkinInput {
                name: "MySkin".into(),
                type_hint: Some(SkinType::Custom)
            }
        );
        assert_eq!(
            SkinInput::parse("PLAYER:Notch"),
            SkinInput {
                name: "PLAYER:Notch".into(),
                type_hint: None
            }
        );
        assert_eq!(
            SkinInput::parse("Notch"),
            SkinInput {
                name: "Notch".into(),
                type_hint: None
            }
        );
    }
}
