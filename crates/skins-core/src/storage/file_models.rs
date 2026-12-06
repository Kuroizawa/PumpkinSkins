//! Byte-compatible JSON wire structs for `FileAdapter` (spec02 §3.3–§3.4, Plan A2).
//!
//! Field declaration order, camelCase keys, `Option` omission (`skip_serializing_if`),
//! enum names, and `dataVersion` constants match SkinsRestorer's Gson output verbatim.

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::model::{
    ComponentString, CustomSkinData, FavouriteData, HistoryData, LegacyPlayerData, LegacySkinData,
    MojangCacheData, PlayerData, PlayerSkinData, SkinIdentifier, SkinProperty, SkinType,
    SkinVariant, StorageCooldown, URLIndexData, URLSkinData,
};

pub const PLAYER_DATA_VERSION: i32 = 2;
pub const STANDARD_DATA_VERSION: i32 = 1;

// ---------------------------------------------------------------------------
// PlayerFile (.player)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdentifierFile {
    pub identifier: String,
    #[serde(rename = "skinVariant", skip_serializing_if = "Option::is_none", default)]
    pub skin_variant: Option<SkinVariant>,
    #[serde(rename = "type")]
    pub skin_type: SkinType,
}

impl IdentifierFile {
    #[must_use]
    pub fn from_identifier(id: &SkinIdentifier) -> Self {
        Self {
            identifier: id.identifier.clone(),
            skin_variant: id.skin_variant,
            skin_type: id.skin_type,
        }
    }

    #[must_use]
    pub fn to_identifier(&self) -> SkinIdentifier {
        SkinIdentifier::of(self.identifier.clone(), self.skin_variant, self.skin_type)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HistoryFile {
    #[serde(default)]
    pub timestamp: i64,
    #[serde(rename = "skinIdentifier")]
    pub skin_identifier: IdentifierFile,
}

impl HistoryFile {
    #[must_use]
    pub fn from_history(data: &HistoryData) -> Self {
        Self {
            timestamp: data.timestamp,
            skin_identifier: IdentifierFile::from_identifier(&data.skin_identifier),
        }
    }

    #[must_use]
    pub fn to_history(&self) -> HistoryData {
        HistoryData::of(self.timestamp, self.skin_identifier.to_identifier())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FavouritesFile {
    #[serde(default)]
    pub timestamp: i64,
    #[serde(rename = "skinIdentifier")]
    pub skin_identifier: IdentifierFile,
}

impl FavouritesFile {
    #[must_use]
    pub fn from_favourite(data: &FavouriteData) -> Self {
        Self {
            timestamp: data.timestamp,
            skin_identifier: IdentifierFile::from_identifier(&data.skin_identifier),
        }
    }

    #[must_use]
    pub fn to_favourite(&self) -> FavouriteData {
        FavouriteData::of(self.timestamp, self.skin_identifier.to_identifier())
    }
}

/// Wire representation of `players/<uuid>.player` (`PlayerFile.java`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerFile {
    #[serde(rename = "uniqueId")]
    pub unique_id: Uuid,
    #[serde(
        rename = "skinIdentifier",
        skip_serializing_if = "Option::is_none",
        default
    )]
    pub skin_identifier: Option<IdentifierFile>,
    #[serde(rename = "offlineModeWarningDismissed", default)]
    pub offline_mode_warning_dismissed: bool,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub history: Option<Vec<HistoryFile>>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub favourites: Option<Vec<FavouritesFile>>,
    #[serde(rename = "dataVersion", default)]
    pub data_version: i32,
}

impl PlayerFile {
    #[must_use]
    pub fn create(unique_id: Uuid) -> Self {
        Self {
            unique_id,
            skin_identifier: None,
            offline_mode_warning_dismissed: false,
            history: None,
            favourites: None,
            data_version: PLAYER_DATA_VERSION,
        }
    }

    /// Update player skin selection & dismissed flag while preserving history/favourites
    /// and upgrading `dataVersion` to 2 (matches `PlayerFile.java:59-66`).
    pub fn apply_player_data(&mut self, data: &PlayerData) {
        self.unique_id = data.unique_id;
        self.skin_identifier = data
            .skin_identifier
            .as_ref()
            .map(IdentifierFile::from_identifier);
        self.offline_mode_warning_dismissed = data.offline_mode_warning_dismissed;
        self.data_version = PLAYER_DATA_VERSION;
    }

    #[must_use]
    pub fn to_player_data(&self) -> PlayerData {
        PlayerData::of(
            self.unique_id,
            self.skin_identifier
                .as_ref()
                .map(IdentifierFile::to_identifier),
            self.offline_mode_warning_dismissed,
        )
    }

    #[must_use]
    pub fn history_data(&self) -> Vec<HistoryData> {
        self.history
            .as_ref()
            .map(|list| list.iter().map(HistoryFile::to_history).collect())
            .unwrap_or_default()
    }

    #[must_use]
    pub fn favourites_data(&self) -> Vec<FavouriteData> {
        self.favourites
            .as_ref()
            .map(|list| list.iter().map(FavouritesFile::to_favourite).collect())
            .unwrap_or_default()
    }

    pub fn set_history_data(&mut self, list: &[HistoryData]) {
        self.history = Some(list.iter().map(HistoryFile::from_history).collect());
    }

    pub fn set_favourites_data(&mut self, list: &[FavouriteData]) {
        self.favourites = Some(list.iter().map(FavouritesFile::from_favourite).collect());
    }
}

// ---------------------------------------------------------------------------
// PlayerSkinFile (.playerskin)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlayerSkinFile {
    #[serde(rename = "uniqueId")]
    pub unique_id: Uuid,
    #[serde(rename = "lastKnownName", default)]
    pub last_known_name: String,
    pub value: String,
    pub signature: String,
    #[serde(default)]
    pub timestamp: i64,
    #[serde(rename = "dataVersion", default)]
    pub data_version: i32,
}

impl PlayerSkinFile {
    #[must_use]
    pub fn from_data(data: &PlayerSkinData) -> Self {
        Self {
            unique_id: data.unique_id,
            last_known_name: data.last_known_name.clone(),
            value: data.property.value.clone(),
            signature: data.property.signature.clone(),
            timestamp: data.timestamp,
            data_version: STANDARD_DATA_VERSION,
        }
    }

    #[must_use]
    pub fn to_data(&self) -> PlayerSkinData {
        PlayerSkinData {
            unique_id: self.unique_id,
            last_known_name: self.last_known_name.clone(),
            property: SkinProperty::of(self.value.clone(), self.signature.clone()),
            timestamp: self.timestamp,
        }
    }
}

// ---------------------------------------------------------------------------
// URLSkinFile (.urlskin)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct URLSkinFile {
    pub url: String,
    #[serde(rename = "mineSkinId", default)]
    pub mine_skin_id: String,
    pub value: String,
    pub signature: String,
    #[serde(rename = "skinVariant")]
    pub skin_variant: SkinVariant,
    #[serde(rename = "dataVersion", default)]
    pub data_version: i32,
}

impl URLSkinFile {
    #[must_use]
    pub fn from_data(data: &URLSkinData) -> Self {
        Self {
            url: data.url.clone(),
            mine_skin_id: data.mine_skin_id.clone(),
            value: data.property.value.clone(),
            signature: data.property.signature.clone(),
            skin_variant: data.skin_variant,
            data_version: STANDARD_DATA_VERSION,
        }
    }

    #[must_use]
    pub fn to_data(&self) -> URLSkinData {
        URLSkinData {
            url: self.url.clone(),
            mine_skin_id: self.mine_skin_id.clone(),
            property: SkinProperty::of(self.value.clone(), self.signature.clone()),
            skin_variant: self.skin_variant,
        }
    }
}

// ---------------------------------------------------------------------------
// URLIndexFile (.urlindex)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct URLIndexFile {
    pub url: String,
    #[serde(rename = "skinVariant")]
    pub skin_variant: SkinVariant,
    #[serde(rename = "dataVersion", default)]
    pub data_version: i32,
}

impl URLIndexFile {
    #[must_use]
    pub fn from_data(data: &URLIndexData) -> Self {
        Self {
            url: data.url.clone(),
            skin_variant: data.skin_variant,
            data_version: STANDARD_DATA_VERSION,
        }
    }

    #[must_use]
    pub fn to_data(&self) -> URLIndexData {
        URLIndexData {
            url: self.url.clone(),
            skin_variant: self.skin_variant,
        }
    }
}

// ---------------------------------------------------------------------------
// CustomSkinFile (.customskin)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomSkinFile {
    #[serde(rename = "skinName")]
    pub skin_name: String,
    #[serde(
        rename = "displayName",
        skip_serializing_if = "Option::is_none",
        default
    )]
    pub display_name: Option<ComponentString>,
    pub value: String,
    pub signature: String,
    #[serde(rename = "dataVersion", default)]
    pub data_version: i32,
}

impl CustomSkinFile {
    #[must_use]
    pub fn from_data(data: &CustomSkinData) -> Self {
        Self {
            skin_name: data.skin_name.clone(),
            display_name: data.display_name.clone(),
            value: data.property.value.clone(),
            signature: data.property.signature.clone(),
            data_version: STANDARD_DATA_VERSION,
        }
    }

    #[must_use]
    pub fn to_data(&self) -> CustomSkinData {
        CustomSkinData::of(
            &self.skin_name,
            self.display_name.clone(),
            SkinProperty::of(self.value.clone(), self.signature.clone()),
        )
    }
}

// ---------------------------------------------------------------------------
// LegacySkinFile (.legacyskin)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegacySkinFile {
    #[serde(rename = "skinName")]
    pub skin_name: String,
    pub value: String,
    pub signature: String,
    #[serde(rename = "dataVersion", default)]
    pub data_version: i32,
}

impl LegacySkinFile {
    #[must_use]
    pub fn from_data(data: &LegacySkinData) -> Self {
        Self {
            skin_name: data.skin_name.clone(),
            value: data.property.value.clone(),
            signature: data.property.signature.clone(),
            data_version: STANDARD_DATA_VERSION,
        }
    }

    #[must_use]
    pub fn to_data(&self) -> LegacySkinData {
        LegacySkinData {
            skin_name: self.skin_name.clone(),
            property: SkinProperty::of(self.value.clone(), self.signature.clone()),
        }
    }
}

// ---------------------------------------------------------------------------
// LegacyPlayerFile (.legacyplayer)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegacyPlayerFile {
    #[serde(rename = "playerName")]
    pub player_name: String,
    #[serde(rename = "skinName")]
    pub skin_name: String,
    #[serde(rename = "dataVersion", default)]
    pub data_version: i32,
}

impl LegacyPlayerFile {
    #[must_use]
    pub fn from_data(data: &LegacyPlayerData) -> Self {
        Self {
            player_name: data.player_name.clone(),
            skin_name: data.skin_name.clone(),
            data_version: STANDARD_DATA_VERSION,
        }
    }

    #[must_use]
    pub fn to_data(&self) -> LegacyPlayerData {
        LegacyPlayerData {
            player_name: self.player_name.clone(),
            skin_name: self.skin_name.clone(),
        }
    }
}

// ---------------------------------------------------------------------------
// CooldownFile (.cooldown)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CooldownFile {
    #[serde(rename = "uniqueId")]
    pub unique_id: Uuid,
    #[serde(rename = "groupName")]
    pub group_name: String,
    #[serde(rename = "creationTime", default)]
    pub creation_time: i64,
    #[serde(default)]
    pub duration: i64,
    #[serde(rename = "dataVersion", default)]
    pub data_version: i32,
}

impl CooldownFile {
    #[must_use]
    pub fn from_data(data: &StorageCooldown) -> Self {
        Self {
            unique_id: data.owner,
            group_name: data.group_name.clone(),
            creation_time: data.creation_time,
            duration: data.duration,
            data_version: STANDARD_DATA_VERSION,
        }
    }

    #[must_use]
    pub fn to_data(&self) -> StorageCooldown {
        StorageCooldown {
            owner: self.unique_id,
            group_name: self.group_name.clone(),
            creation_time: self.creation_time,
            duration: self.duration,
        }
    }
}

// ---------------------------------------------------------------------------
// MojangCacheFile (.mojangcache)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MojangCacheFile {
    #[serde(
        rename = "uniqueId",
        skip_serializing_if = "Option::is_none",
        default
    )]
    pub unique_id: Option<Uuid>,
    #[serde(default)]
    pub timestamp: i64,
    #[serde(rename = "dataVersion", default)]
    pub data_version: i32,
}

impl MojangCacheFile {
    #[must_use]
    pub fn from_data(data: &MojangCacheData) -> Self {
        Self {
            unique_id: data.unique_id,
            timestamp: data.timestamp,
            data_version: STANDARD_DATA_VERSION,
        }
    }

    #[must_use]
    pub fn to_data(&self) -> MojangCacheData {
        MojangCacheData {
            unique_id: self.unique_id,
            timestamp: self.timestamp,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOTCH_UUID: &str = "069a79f4-44e9-4726-a5be-fca90e38aaf5";
    const STEVE_UUID: &str = "8667ba71-b85a-4004-af54-457a9734eed7";

    #[test]
    fn golden_player_file_json() {
        let notch = Uuid::parse_str(NOTCH_UUID).unwrap();
        let steve = Uuid::parse_str(STEVE_UUID).unwrap();
        let mut pf = PlayerFile::create(notch);
        pf.apply_player_data(&PlayerData::of(
            notch,
            Some(SkinIdentifier::of_url(
                "https://example.com/skin.png",
                Some(SkinVariant::Slim),
            )),
            false,
        ));
        pf.set_history_data(&[HistoryData::of(
            1_733_400_000,
            SkinIdentifier::of_custom("xknat"),
        )]);
        pf.set_favourites_data(&[FavouriteData::of(
            1_733_400_100,
            SkinIdentifier::of_player(steve),
        )]);

        let actual = serde_json::to_string(&pf).unwrap();
        let expected = r#"{"uniqueId":"069a79f4-44e9-4726-a5be-fca90e38aaf5","skinIdentifier":{"identifier":"https://example.com/skin.png","skinVariant":"SLIM","type":"URL"},"offlineModeWarningDismissed":false,"history":[{"timestamp":1733400000,"skinIdentifier":{"identifier":"xknat","type":"CUSTOM"}}],"favourites":[{"timestamp":1733400100,"skinIdentifier":{"identifier":"8667ba71-b85a-4004-af54-457a9734eed7","type":"PLAYER"}}],"dataVersion":2}"#;
        assert_eq!(actual, expected);

        // Round-trip
        let parsed: PlayerFile = serde_json::from_str(expected).unwrap();
        assert_eq!(parsed, pf);
    }

    #[test]
    fn golden_player_file_omits_null_fields_and_ignores_unknown() {
        let notch = Uuid::parse_str(NOTCH_UUID).unwrap();
        let pf = PlayerFile::create(notch);
        let actual = serde_json::to_string(&pf).unwrap();
        let expected = r#"{"uniqueId":"069a79f4-44e9-4726-a5be-fca90e38aaf5","offlineModeWarningDismissed":false,"dataVersion":2}"#;
        assert_eq!(actual, expected);

        let with_unknown = r#"{"uniqueId":"069a79f4-44e9-4726-a5be-fca90e38aaf5","extraFutureField":123,"dataVersion":1}"#;
        let parsed: PlayerFile = serde_json::from_str(with_unknown).unwrap();
        assert_eq!(parsed.to_player_data(), PlayerData::of(notch, None, false));
        assert!(parsed.history_data().is_empty());
        assert!(parsed.favourites_data().is_empty());
    }

    #[test]
    fn golden_player_skin_file_json() {
        let notch = Uuid::parse_str(NOTCH_UUID).unwrap();
        let f = PlayerSkinFile::from_data(&PlayerSkinData {
            unique_id: notch,
            last_known_name: "Notch".to_string(),
            property: SkinProperty::of("ewogICJ0aW1lc3RhbXAiIDog...", "Ab12...=="),
            timestamp: 1_733_400_000,
        });
        let actual = serde_json::to_string(&f).unwrap();
        let expected = r#"{"uniqueId":"069a79f4-44e9-4726-a5be-fca90e38aaf5","lastKnownName":"Notch","value":"ewogICJ0aW1lc3RhbXAiIDog...","signature":"Ab12...==","timestamp":1733400000,"dataVersion":1}"#;
        assert_eq!(actual, expected);
        assert_eq!(serde_json::from_str::<PlayerSkinFile>(expected).unwrap(), f);
    }

    #[test]
    fn golden_url_skin_file_json() {
        let f = URLSkinFile::from_data(&URLSkinData {
            url: "https://example.com/skin.png".to_string(),
            mine_skin_id: "3f4c2b1e0a9d4c7e8b6a5f4e3d2c1b0a".to_string(),
            property: SkinProperty::of("ewog...", "Qm9..."),
            skin_variant: SkinVariant::Classic,
        });
        let actual = serde_json::to_string(&f).unwrap();
        let expected = r#"{"url":"https://example.com/skin.png","mineSkinId":"3f4c2b1e0a9d4c7e8b6a5f4e3d2c1b0a","value":"ewog...","signature":"Qm9...","skinVariant":"CLASSIC","dataVersion":1}"#;
        assert_eq!(actual, expected);
        assert_eq!(serde_json::from_str::<URLSkinFile>(expected).unwrap(), f);
    }

    #[test]
    fn golden_url_index_file_json() {
        let f = URLIndexFile::from_data(&URLIndexData {
            url: "https://example.com/skin.png".to_string(),
            skin_variant: SkinVariant::Classic,
        });
        let actual = serde_json::to_string(&f).unwrap();
        let expected = r#"{"url":"https://example.com/skin.png","skinVariant":"CLASSIC","dataVersion":1}"#;
        assert_eq!(actual, expected);
        assert_eq!(serde_json::from_str::<URLIndexFile>(expected).unwrap(), f);
    }

    #[test]
    fn golden_custom_skin_file_json_and_no_html_escaping() {
        let f = CustomSkinFile::from_data(&CustomSkinData::of(
            "MySkin",
            Some(ComponentString::new(r#"{"text":"My Skin","color":"gold"}"#)),
            SkinProperty::of("ewog...", "Qm9..."),
        ));
        let actual = serde_json::to_string(&f).unwrap();
        let expected = r#"{"skinName":"myskin","displayName":"{\"text\":\"My Skin\",\"color\":\"gold\"}","value":"ewog...","signature":"Qm9...","dataVersion":1}"#;
        assert_eq!(actual, expected);
        assert_eq!(serde_json::from_str::<CustomSkinFile>(expected).unwrap(), f);

        // No HTML escaping (<, >, =, ' stay literal)
        let html_f = CustomSkinFile::from_data(&CustomSkinData::of(
            "html",
            Some(ComponentString::new("<gold>a=b'c</gold>")),
            SkinProperty::of("v", "s"),
        ));
        let html_json = serde_json::to_string(&html_f).unwrap();
        assert!(html_json.contains("<gold>a=b'c</gold>"));

        // Omitted displayName when None
        let no_disp = CustomSkinFile::from_data(&CustomSkinData::of(
            "plain",
            None,
            SkinProperty::of("v", "s"),
        ));
        assert_eq!(
            serde_json::to_string(&no_disp).unwrap(),
            r#"{"skinName":"plain","value":"v","signature":"s","dataVersion":1}"#
        );
    }

    #[test]
    fn golden_legacy_skin_file_json() {
        let f = LegacySkinFile::from_data(&LegacySkinData {
            skin_name: "OldSkin".to_string(),
            property: SkinProperty::of("val", "sig"),
        });
        let actual = serde_json::to_string(&f).unwrap();
        let expected = r#"{"skinName":"OldSkin","value":"val","signature":"sig","dataVersion":1}"#;
        assert_eq!(actual, expected);
        assert_eq!(serde_json::from_str::<LegacySkinFile>(expected).unwrap(), f);
    }

    #[test]
    fn golden_legacy_player_file_json() {
        let f = LegacyPlayerFile::from_data(&LegacyPlayerData {
            player_name: "Steve123".to_string(),
            skin_name: "notch\n".to_string(),
        });
        let actual = serde_json::to_string(&f).unwrap();
        let expected = r#"{"playerName":"Steve123","skinName":"notch\n","dataVersion":1}"#;
        assert_eq!(actual, expected);
        assert_eq!(
            serde_json::from_str::<LegacyPlayerFile>(expected).unwrap(),
            f
        );
    }

    #[test]
    fn golden_cooldown_file_json() {
        let notch = Uuid::parse_str(NOTCH_UUID).unwrap();
        let f = CooldownFile::from_data(&StorageCooldown {
            owner: notch,
            group_name: "skin".to_string(),
            creation_time: 1_733_400_000,
            duration: 30,
        });
        let actual = serde_json::to_string(&f).unwrap();
        let expected = r#"{"uniqueId":"069a79f4-44e9-4726-a5be-fca90e38aaf5","groupName":"skin","creationTime":1733400000,"duration":30,"dataVersion":1}"#;
        assert_eq!(actual, expected);
        assert_eq!(serde_json::from_str::<CooldownFile>(expected).unwrap(), f);
    }

    #[test]
    fn golden_mojang_cache_file_json_positive_and_negative() {
        let notch = Uuid::parse_str(NOTCH_UUID).unwrap();
        let pos = MojangCacheFile::from_data(&MojangCacheData {
            unique_id: Some(notch),
            timestamp: 1_733_400_000,
        });
        let expected_pos =
            r#"{"uniqueId":"069a79f4-44e9-4726-a5be-fca90e38aaf5","timestamp":1733400000,"dataVersion":1}"#;
        assert_eq!(serde_json::to_string(&pos).unwrap(), expected_pos);
        assert_eq!(
            serde_json::from_str::<MojangCacheFile>(expected_pos).unwrap(),
            pos
        );

        let neg = MojangCacheFile::from_data(&MojangCacheData {
            unique_id: None,
            timestamp: 1_733_400_000,
        });
        let expected_neg = r#"{"timestamp":1733400000,"dataVersion":1}"#;
        assert_eq!(serde_json::to_string(&neg).unwrap(), expected_neg);
        assert_eq!(
            serde_json::from_str::<MojangCacheFile>(expected_neg).unwrap(),
            neg
        );
    }
}
