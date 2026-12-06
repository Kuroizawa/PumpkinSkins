//! Recommended skins feed, cache file format, shuffle, and lookup (spec03 §8, Plan C5).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::config::GuiSectionConfig;
use crate::connections::Rng;
use crate::connections::http::{
    HTTP_TIMEOUT_SERVICES_MS, HttpMethod, HttpRequest, HttpResponse, build_http_request,
};
use crate::error::SkinsError;
use crate::model::SkinProperty;
use crate::storage::fs::{Fs, FsError};

pub const RECOMMENDATIONS_URL: &str = "https://cool-skins.skinsrestorer.net/list.json";
pub const RECOMMENDATIONS_FILE: &str = "recommendations.json";
pub const RECOMMENDATIONS_REFRESH_SECS: u64 = 6 * 3_600;
pub const RECOMMENDATIONS_JITTER_SECS: usize = 300;
pub const RECOMMENDATION_PREFIX: &str = "sr-recommendation-";

/// Format the custom-skin name used to store/address a recommended skin:
/// `"sr-recommendation-<id>"`.
#[must_use]
pub fn recommendation_custom_name(skin_id: &str) -> String {
    format!("{RECOMMENDATION_PREFIX}{skin_id}")
}

/// One recommended skin entry (`RecommenationResponse.SkinInfo`, spec03 §8.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SkinInfo {
    #[serde(rename = "skinName")]
    pub skin_name: String,
    #[serde(rename = "skinId")]
    pub skin_id: String,
    pub value: String,
    pub signature: String,
}

impl SkinInfo {
    #[must_use]
    pub fn skin_property(&self) -> SkinProperty {
        SkinProperty::of(self.value.clone(), self.signature.clone())
    }
}

/// Wire and cache-file payload for `recommendations.json` (`RecommenationResponse`, spec03 §8.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecommendationsResponse {
    #[serde(default)]
    pub version: i32,
    pub skins: Option<Vec<SkinInfo>>,
}

/// Result of attempting to load `recommendations.json` on startup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecommendationsLoadOutcome {
    /// `api.fetchRecommendedSkins` is `false`; cache file is not read (spec03 §8.2 step 1).
    Disabled,
    /// `recommendations.json` did not exist yet (initial fetch delay = 0 s).
    NoCacheFile,
    /// Loaded successfully; `duplicate_ids_skipped` > 0 indicates duplicate IDs were safely
    /// ignored instead of crashing (fixing spec03 §12 Quirk 20).
    Loaded {
        count: usize,
        duplicate_ids_skipped: usize,
    },
    /// Cache file existed but failed to read or parse.
    LoadFailed(String),
}

/// In-memory state of recommended skins (`RecommendationsState`, spec03 §8.2).
#[derive(Debug, Clone, Default)]
pub struct RecommendationsState {
    by_id: HashMap<String, SkinInfo>,
    shuffled: Vec<SkinInfo>,
}

impl RecommendationsState {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Build the outbound HTTP request to fetch `list.json` (20 s timeout, plugin UA).
    pub fn build_fetch_request(
        no_connections: bool,
        user_agent: &str,
    ) -> Result<HttpRequest, SkinsError> {
        build_http_request(
            no_connections,
            HttpMethod::Get,
            RECOMMENDATIONS_URL,
            user_agent,
            &[],
            None,
            HTTP_TIMEOUT_SERVICES_MS,
        )
    }

    /// Parse the response from `list.json` (`RecommendationsService.getRecommendations`).
    ///
    /// Non-200 status returns `Ok(None)` (caller logs warning).
    pub fn parse_fetch_response(
        resp: &HttpResponse,
    ) -> Result<Option<RecommendationsResponse>, SkinsError> {
        if resp.status != 200 {
            return Ok(None);
        }
        let parsed: RecommendationsResponse = serde_json::from_str(&resp.body).map_err(|e| {
            SkinsError::data_request(format!("Invalid recommendations JSON: {e}"))
        })?;
        Ok(Some(parsed))
    }

    /// Compute `(initial_delay_secs, period_secs)` matching Java §8.2 steps 4–5:
    /// `offset = file_existed ? random [0, 300) : 0`, `period = 6h + offset`.
    #[must_use]
    pub fn schedule_timing(file_existed: bool, rng: &mut impl Rng) -> (u64, u64) {
        let offset = if file_existed {
            u64::try_from(rng.gen_range_usize(RECOMMENDATIONS_JITTER_SECS)).unwrap_or(0)
        } else {
            0
        };
        (offset, RECOMMENDATIONS_REFRESH_SECS.saturating_add(offset))
    }

    /// Load cached `recommendations.json` from `fs` at startup if `fetch_enabled` is `true`.
    pub fn load_from_fs<F: Fs>(
        &mut self,
        fs: &F,
        fetch_enabled: bool,
        rng: &mut impl Rng,
    ) -> RecommendationsLoadOutcome {
        if !fetch_enabled {
            return RecommendationsLoadOutcome::Disabled;
        }
        let bytes = match fs.read(RECOMMENDATIONS_FILE) {
            Ok(Some(b)) => b,
            Ok(None) => return RecommendationsLoadOutcome::NoCacheFile,
            Err(e) => return RecommendationsLoadOutcome::LoadFailed(e.to_string()),
        };
        let Ok(text) = String::from_utf8(bytes) else {
            return RecommendationsLoadOutcome::LoadFailed("Invalid UTF-8".to_string());
        };
        let parsed: RecommendationsResponse = match serde_json::from_str(&text) {
            Ok(p) => p,
            Err(e) => return RecommendationsLoadOutcome::LoadFailed(e.to_string()),
        };
        match self.apply_response(parsed, rng) {
            Ok((count, duplicate_ids_skipped)) => RecommendationsLoadOutcome::Loaded {
                count,
                duplicate_ids_skipped,
            },
            Err(e) => RecommendationsLoadOutcome::LoadFailed(e),
        }
    }

    /// Persist a fetched [`RecommendationsResponse`] to `recommendations.json` using
    /// `write_if_needed` (spec03 §8.2 step 5).
    pub fn save_to_fs<F: Fs>(
        fs: &mut F,
        response: &RecommendationsResponse,
    ) -> Result<bool, FsError> {
        let json = serde_json::to_string(response)
            .map_err(|e| FsError::Io(format!("Failed to serialize recommendations: {e}")))?;
        fs.write_if_needed(RECOMMENDATIONS_FILE, json.as_bytes())
    }

    /// Replace the in-memory map and shuffled list from `response`.
    ///
    /// Fixes spec03 §12 Quirk 20: duplicate `skinId` entries are safely skipped (first wins)
    /// and counted instead of throwing an uncaught `IllegalStateException`, and `skins: null`
    /// returns `Err("Invalid data")` instead of panicking.
    pub fn apply_response(
        &mut self,
        response: RecommendationsResponse,
        rng: &mut impl Rng,
    ) -> Result<(usize, usize), String> {
        let Some(skins) = response.skins else {
            return Err("Invalid data".to_string());
        };
        let mut by_id = HashMap::with_capacity(skins.len());
        let mut list = Vec::with_capacity(skins.len());
        let mut duplicates = 0usize;
        for info in skins {
            if by_id.contains_key(&info.skin_id) {
                duplicates += 1;
                continue;
            }
            by_id.insert(info.skin_id.clone(), info.clone());
            list.push(info);
        }

        // Fisher-Yates shuffle matching Collections.shuffle semantics
        let len = list.len();
        if len > 1 {
            for i in (1..len).rev() {
                let j = rng.gen_range_usize(i + 1);
                list.swap(i, j);
            }
        }

        let count = list.len();
        self.by_id = by_id;
        self.shuffled = list;
        Ok((count, duplicates))
    }

    /// Direct insertion helper for unit tests and pre-populated fixtures.
    pub fn set_entries(&mut self, entries: Vec<SkinInfo>) {
        self.by_id.clear();
        self.shuffled.clear();
        for info in entries {
            self.by_id.insert(info.skin_id.clone(), info.clone());
            self.shuffled.push(info);
        }
    }

    /// Look up a recommendation by `skin_id` (without the `"sr-recommendation-"` prefix).
    #[must_use]
    pub fn get_recommendation(&self, skin_id: &str) -> Option<&SkinInfo> {
        self.by_id.get(skin_id)
    }

    /// Pick a uniform random recommendation from the **unfiltered** list (ignoring
    /// `gui.recommendations.onlyShowList`, matching spec03 §12 Quirk 20).
    #[must_use]
    pub fn get_random_recommendation(&self, rng: &mut impl Rng) -> Option<&SkinInfo> {
        if self.shuffled.is_empty() {
            return None;
        }
        let idx = rng.gen_range_usize(self.shuffled.len());
        self.shuffled.get(idx)
    }

    /// Return a filtered page slice for the GUI (`RecommendationsState.getRecommendationsOffset`).
    ///
    /// Matches Java case-sensitive `list.contains(skinId)` when `gui_cfg.only_show_list` is true.
    #[must_use]
    pub fn get_recommendations_offset(
        &self,
        offset: usize,
        limit: usize,
        gui_cfg: &GuiSectionConfig,
    ) -> Vec<&SkinInfo> {
        self.shuffled
            .iter()
            .filter(|info| {
                !gui_cfg.only_show_list || gui_cfg.list.iter().any(|id| id == &info.skin_id)
            })
            .skip(offset)
            .take(limit)
            .collect()
    }

    /// Total number of recommendations visible to the GUI (`getRecommendationsCount`).
    #[must_use]
    pub fn get_recommendations_count(&self, gui_cfg: &GuiSectionConfig) -> usize {
        self.shuffled
            .iter()
            .filter(|info| {
                !gui_cfg.only_show_list || gui_cfg.list.iter().any(|id| id == &info.skin_id)
            })
            .count()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::connections::SplitMix64;
    use crate::storage::fs::MemFs;

    fn sample_json() -> &'static str {
        r#"{"version":1,"skins":[{"skinName":"Vampire","skinId":"vampire","value":"val1","signature":"sig1"},{"skinName":"Space Suit","skinId":"space-suit","value":"val2","signature":"sig2"},{"skinName":"Knight","skinId":"knight","value":"val3","signature":"sig3"}]}"#
    }

    #[test]
    fn golden_recommendations_round_trip_and_fs_load_save() {
        let mut fs = MemFs::new();
        let mut rng = SplitMix64::new(42);
        let resp: RecommendationsResponse = serde_json::from_str(sample_json()).unwrap();
        assert_eq!(resp.version, 1);
        assert_eq!(resp.skins.as_ref().unwrap().len(), 3);

        // Save to MemFs and verify compact JSON matches
        assert!(RecommendationsState::save_to_fs(&mut fs, &resp).unwrap());
        // Second identical write is a no-op (write_if_needed)
        assert!(!RecommendationsState::save_to_fs(&mut fs, &resp).unwrap());
        assert_eq!(
            String::from_utf8(fs.read(RECOMMENDATIONS_FILE).unwrap().unwrap()).unwrap(),
            sample_json()
        );

        // Disabled skips loading cache file
        let mut disabled_state = RecommendationsState::new();
        assert_eq!(
            disabled_state.load_from_fs(&fs, false, &mut rng),
            RecommendationsLoadOutcome::Disabled
        );
        assert!(disabled_state.get_recommendation("vampire").is_none());

        // Enabled loads cache file and shuffles
        let mut state = RecommendationsState::new();
        assert_eq!(
            state.load_from_fs(&fs, true, &mut rng),
            RecommendationsLoadOutcome::Loaded {
                count: 3,
                duplicate_ids_skipped: 0
            }
        );
        assert_eq!(state.get_recommendation("vampire").unwrap().skin_name, "Vampire");
        assert_eq!(recommendation_custom_name("vampire"), "sr-recommendation-vampire");
    }

    #[test]
    fn quirk20_duplicate_ids_and_null_skins_safe_and_random_ignores_only_show_list() {
        let mut rng = SplitMix64::new(7);
        let mut state = RecommendationsState::new();

        // skins: null -> Err("Invalid data") safely
        let null_resp: RecommendationsResponse =
            serde_json::from_str(r#"{"version":1,"skins":null}"#).unwrap();
        assert_eq!(
            state.apply_response(null_resp, &mut rng),
            Err("Invalid data".to_string())
        );

        // Duplicate skinId -> safely deduplicated instead of panicking
        let dup_resp: RecommendationsResponse = serde_json::from_str(
            r#"{"version":1,"skins":[{"skinName":"V1","skinId":"vampire","value":"a","signature":"b"},{"skinName":"V2","skinId":"vampire","value":"c","signature":"d"},{"skinName":"Other","skinId":"other","value":"e","signature":"f"}]}"#,
        )
        .unwrap();
        assert_eq!(state.apply_response(dup_resp, &mut rng), Ok((2, 1)));

        // onlyShowList restricts GUI count, but get_random_recommendation ignores it
        let gui_cfg = GuiSectionConfig {
            enabled: true,
            index: 2,
            only_show_list: true,
            list: vec!["vampire".to_string()],
        };
        assert_eq!(state.get_recommendations_count(&gui_cfg), 1);
        assert_eq!(state.get_recommendations_offset(0, 10, &gui_cfg).len(), 1);

        let mut saw_other = false;
        for _ in 0..32 {
            if state
                .get_random_recommendation(&mut rng)
                .is_some_and(|s| s.skin_id == "other")
            {
                saw_other = true;
                break;
            }
        }
        assert!(saw_other, "get_random_recommendation must use unfiltered list");

        // Schedule timing: no cache -> (0, 21600); with cache -> (offset, 21600 + offset)
        assert_eq!(RecommendationsState::schedule_timing(false, &mut rng), (0, 21_600));
        let (delay, period) = RecommendationsState::schedule_timing(true, &mut rng);
        assert!(delay < 300);
        assert_eq!(period, 21_600 + delay);
    }
}
