//! Embedded Mojang-signed hardcoded skins (`storage/HardcodedSkins.java`,
//! spec02 §10, spec03 §7, Plan B4).

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::Deserialize;

use crate::model::{InputDataResult, SkinIdentifier, SkinProperty};

/// Verbatim copy of SkinsRestorer's `hardcoded_skins.json`.
pub const HARDCODED_SKINS_JSON: &str = include_str!("../../resources/hardcoded_skins.json");

#[derive(Debug, Deserialize)]
struct RawHardcodedEntry {
    value: String,
    signature: String,
}

fn loaded_map() -> &'static HashMap<String, SkinProperty> {
    static MAP: OnceLock<HashMap<String, SkinProperty>> = OnceLock::new();
    MAP.get_or_init(|| {
        let parsed: HashMap<String, RawHardcodedEntry> =
            serde_json::from_str(HARDCODED_SKINS_JSON).unwrap_or_default();
        parsed
            .into_iter()
            .map(|(k, v)| (k.to_lowercase(), SkinProperty::of(v.value, v.signature)))
            .collect()
    })
}

/// Lookup facade over the 11 Mojang-signed hardcoded skins shipped with SkinsRestorer.
#[derive(Debug, Clone, Copy, Default)]
pub struct HardcodedSkins;

impl HardcodedSkins {
    /// Look up a hardcoded skin case-insensitively (`Locale.ROOT` lower-casing).
    ///
    /// Returns `InputDataResult(SkinIdentifier::of_custom(lower), property)`.
    #[must_use]
    pub fn get_hardcoded_skin(input: &str) -> Option<InputDataResult> {
        let lower = input.to_lowercase();
        loaded_map()
            .get(&lower)
            .cloned()
            .map(|prop| InputDataResult::of(SkinIdentifier::of_custom(&lower), prop))
    }

    /// The bundled `"steve"` skin (equivalent to Java's `HardcodedSkins.STEVE`).
    #[must_use]
    pub fn steve() -> Option<InputDataResult> {
        Self::get_hardcoded_skin("steve")
    }

    /// The bundled `"alex"` skin (equivalent to Java's `HardcodedSkins.ALEX`).
    #[must_use]
    pub fn alex() -> Option<InputDataResult> {
        Self::get_hardcoded_skin("alex")
    }

    /// Number of loaded hardcoded skins.
    #[must_use]
    pub fn len() -> usize {
        loaded_map().len()
    }

    /// Whether the embedded map is empty (should always be `false`).
    #[must_use]
    pub fn is_empty() -> bool {
        loaded_map().is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::get_skin_texture_hash;

    #[test]
    fn all_eleven_hardcoded_skins_load_with_valid_signed_textures() {
        let expected = [
            "steve",
            "alex",
            "ari",
            "efe",
            "kai",
            "makena",
            "noor",
            "sunny",
            "zuri",
            "skinsrestorer",
            "technoblade",
        ];
        assert_eq!(HardcodedSkins::len(), expected.len());
        assert!(!HardcodedSkins::is_empty());

        for name in expected {
            let res = HardcodedSkins::get_hardcoded_skin(name)
                .unwrap_or_else(|| panic!("missing hardcoded skin: {name}"));
            assert_eq!(res.identifier, SkinIdentifier::of_custom(name));
            assert!(!res.property.value.is_empty());
            assert!(!res.property.signature.is_empty());
            let hash = get_skin_texture_hash(&res.property.value).unwrap();
            assert!(!hash.is_empty());
        }

        // Case-insensitive lookup
        let steve_upper = HardcodedSkins::get_hardcoded_skin("STEVE").unwrap();
        assert_eq!(steve_upper, HardcodedSkins::steve().unwrap());
        assert!(HardcodedSkins::alex().is_some());
        assert!(HardcodedSkins::get_hardcoded_skin("notahardcodedskin").is_none());
    }
}
