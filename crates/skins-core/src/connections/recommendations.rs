//! Recommended skins feed, cache file format, shuffle, and lookup (spec03 §8, Plan C5).

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::config::GuiSectionConfig;
use crate::connections::Rng;
use crate::connections::http::{
    HTTP_TIMEOUT_SERVICES_MS, HttpEvent, HttpMethod, HttpRequest, HttpResponse, HttpStep,
    build_http_request,
};
use crate::error::SkinsError;
use crate::model::SkinProperty;
use crate::storage::fs::{Fs, FsError};
use crate::storage::{LogLevel, StorageLog};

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

/// `RecommendationsState.scheduleRecommendations` plus the repeating task it registers
/// (spec08 §3.3, spec03 §8.2) as a sans-IO machine over [`HttpStep`]/[`HttpEvent`].
///
/// The first step (any event, the plugin starts it with [`HttpEvent::Wake`]) runs the
/// start-up sequence; afterwards the machine alternates between waiting for the next run
/// ([`HttpStep::WaitUntil`]) and a fetch ([`HttpStep::Request`]). It only finishes
/// ([`HttpStep::Done`]) when fetching is disabled. Java calls `scheduleRecommendations` once
/// at plugin start and `/sr reload` does not restart it, so neither does the plugin.
#[derive(Debug, Default)]
pub struct RecommendationsMachine {
    phase: RecPhase,
    /// Time of the next (or the running) fetch, epoch ms.
    next_at_ms: i64,
    period_ms: i64,
    logs: Vec<StorageLog>,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum RecPhase {
    #[default]
    Init,
    Waiting,
    Fetching,
}

impl RecommendationsMachine {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Log lines produced since the last call.
    pub fn take_logs(&mut self) -> Vec<StorageLog> {
        std::mem::take(&mut self.logs)
    }

    fn log(&mut self, level: LogLevel, message: impl Into<String>) {
        self.logs.push(StorageLog::new(level, message));
    }

    fn period_ms(&self) -> i64 {
        self.period_ms.max(1)
    }

    /// Advance the machine. `fs` is the plugin data folder.
    #[allow(clippy::too_many_arguments)]
    pub fn step<F: Fs>(
        &mut self,
        event: HttpEvent,
        state: &mut RecommendationsState,
        fs: &mut F,
        fetch_enabled: bool,
        no_connections: bool,
        user_agent: &str,
        rng: &mut impl Rng,
        now_ms: i64,
    ) -> HttpStep<()> {
        match self.phase {
            RecPhase::Init => {
                if !fetch_enabled {
                    self.log(LogLevel::Info, "Fetching recommended skins is disabled.");
                    return HttpStep::Done(());
                }
                let existed = fs.exists(RECOMMENDATIONS_FILE);
                if let RecommendationsLoadOutcome::LoadFailed(e) = state.load_from_fs(fs, true, rng) {
                    self.log(LogLevel::Warning, format!("Failed to load recommendations from file: {e}"));
                    // Rule R6: a file that does not load is not overwritten by the next fetch;
                    // it is moved aside (Java would replace it).
                    let aside = format!("{RECOMMENDATIONS_FILE}.corrupt-{}", now_ms.div_euclid(1000));
                    if fs.rename(RECOMMENDATIONS_FILE, &aside).is_ok() {
                        self.log(
                            LogLevel::Warning,
                            format!("Moved the unreadable {RECOMMENDATIONS_FILE} to {aside}"),
                        );
                    }
                }
                let (delay, period) = RecommendationsState::schedule_timing(existed, rng);
                let to_ms = |secs: u64| i64::try_from(secs).unwrap_or(i64::MAX).saturating_mul(1000);
                self.period_ms = to_ms(period);
                self.next_at_ms = now_ms.saturating_add(to_ms(delay));
                self.phase = RecPhase::Waiting;
                HttpStep::WaitUntil { wake_at_ms: self.next_at_ms }
            }
            RecPhase::Waiting => {
                if now_ms < self.next_at_ms {
                    return HttpStep::WaitUntil { wake_at_ms: self.next_at_ms };
                }
                match RecommendationsState::build_fetch_request(no_connections, user_agent) {
                    Ok(request) => {
                        self.phase = RecPhase::Fetching;
                        HttpStep::Request(request)
                    }
                    Err(e) => {
                        self.log(LogLevel::Warning, format!("Failed to get recommended skins: {e}"));
                        self.schedule_next(now_ms)
                    }
                }
            }
            RecPhase::Fetching => {
                match event {
                    HttpEvent::Response(resp) => self.on_response(&resp, state, fs, rng),
                    HttpEvent::TransportError(e) => {
                        self.log(LogLevel::Warning, format!("Failed to get recommended skins: {e}"));
                    }
                    // A wake-up while a request is in flight cannot happen with the job driver.
                    HttpEvent::Wake => {}
                }
                self.schedule_next(now_ms)
            }
        }
    }

    fn on_response<F: Fs>(
        &mut self,
        resp: &HttpResponse,
        state: &mut RecommendationsState,
        fs: &mut F,
        rng: &mut impl Rng,
    ) {
        if resp.status != 200 {
            self.log(
                LogLevel::Warning,
                format!("Failed to get recommended skins. Response code: {}", resp.status),
            );
            return;
        }
        let parsed = match RecommendationsState::parse_fetch_response(resp) {
            Ok(Some(p)) => p,
            Ok(None) => return,
            Err(e) => {
                self.log(LogLevel::Warning, format!("Failed to get recommended skins: {e}"));
                return;
            }
        };
        if let Err(e) = state.apply_response(parsed.clone(), rng) {
            self.log(LogLevel::Warning, format!("Failed to get recommended skins: {e}"));
            return;
        }
        if let Err(e) = RecommendationsState::save_to_fs(fs, &parsed) {
            self.log(LogLevel::Warning, format!("Failed to save recommendations to file: {e}"));
        }
    }

    /// Fixed rate: the next run is one period after the previous start; a run that is already
    /// late is simply scheduled one period from now (no catch-up burst).
    fn schedule_next(&mut self, now_ms: i64) -> HttpStep<()> {
        let mut next = self.next_at_ms.saturating_add(self.period_ms());
        if next <= now_ms {
            next = now_ms.saturating_add(self.period_ms());
        }
        self.next_at_ms = next;
        self.phase = RecPhase::Waiting;
        HttpStep::WaitUntil { wake_at_ms: next }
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

    // ----- RecommendationsMachine (plan 05 A5) -----

    #[allow(clippy::too_many_arguments)]
    fn run_machine(
        m: &mut RecommendationsMachine,
        ev: HttpEvent,
        state: &mut RecommendationsState,
        fs: &mut MemFs,
        enabled: bool,
        no_conn: bool,
        rng: &mut SplitMix64,
        now: i64,
    ) -> HttpStep<()> {
        m.step(ev, state, fs, enabled, no_conn, "SkinsRestorer/test (PUMPKIN)", rng, now)
    }

    fn texts(m: &mut RecommendationsMachine) -> Vec<String> {
        m.take_logs().into_iter().map(|l| l.message).collect()
    }

    #[test]
    fn machine_disabled_logs_and_finishes() {
        let (mut m, mut st, mut fs, mut rng) =
            (RecommendationsMachine::new(), RecommendationsState::new(), MemFs::new(), SplitMix64::new(1));
        let step = run_machine(&mut m, HttpEvent::Wake, &mut st, &mut fs, false, false, &mut rng, 1_000);
        assert_eq!(step, HttpStep::Done(()));
        assert_eq!(texts(&mut m), vec!["Fetching recommended skins is disabled.".to_string()]);
        assert_eq!(st.get_recommendations_count(&crate::config::GuiConfig::default().recommendations), 0);
    }

    #[test]
    fn machine_without_file_fetches_at_once_then_every_six_hours_and_writes_the_file() {
        let (mut m, mut st, mut fs, mut rng) =
            (RecommendationsMachine::new(), RecommendationsState::new(), MemFs::new(), SplitMix64::new(2));
        let t0 = 1_000_000;
        // start: no file -> offset 0 -> the first run is due now
        let step = run_machine(&mut m, HttpEvent::Wake, &mut st, &mut fs, true, false, &mut rng, t0);
        assert_eq!(step, HttpStep::WaitUntil { wake_at_ms: t0 });
        assert!(texts(&mut m).is_empty());
        // wake: the request
        let HttpStep::Request(req) = run_machine(&mut m, HttpEvent::Wake, &mut st, &mut fs, true, false, &mut rng, t0)
        else {
            panic!("expected a request")
        };
        assert_eq!(req.url, RECOMMENDATIONS_URL);
        assert_eq!(req.method, HttpMethod::Get);
        assert_eq!(req.timeout_ms, 20_000);
        assert_eq!(req.header("User-Agent"), Some("SkinsRestorer/test (PUMPKIN)"));
        // response: stored in memory, written to disk, next run 6 h after the previous start
        let resp = HttpResponse::new(200, sample_json(), Vec::new());
        let step = run_machine(&mut m, HttpEvent::Response(resp), &mut st, &mut fs, true, false, &mut rng, t0 + 400);
        assert_eq!(step, HttpStep::WaitUntil { wake_at_ms: t0 + 21_600_000 });
        assert!(texts(&mut m).is_empty());
        assert_eq!(st.get_recommendation("knight").unwrap().skin_name, "Knight");
        assert_eq!(
            String::from_utf8(fs.read(RECOMMENDATIONS_FILE).unwrap().unwrap()).unwrap(),
            sample_json()
        );
        // too early: keeps waiting without a request
        let step = run_machine(&mut m, HttpEvent::Wake, &mut st, &mut fs, true, false, &mut rng, t0 + 5_000);
        assert_eq!(step, HttpStep::WaitUntil { wake_at_ms: t0 + 21_600_000 });
        // due: the second request
        let step = run_machine(&mut m, HttpEvent::Wake, &mut st, &mut fs, true, false, &mut rng, t0 + 21_600_000);
        assert!(matches!(step, HttpStep::Request(_)));
    }

    #[test]
    fn machine_with_a_valid_file_loads_it_and_adds_the_random_offset() {
        let mut fs = MemFs::new();
        fs.write_atomic(RECOMMENDATIONS_FILE, sample_json().as_bytes()).unwrap();
        let (mut m, mut st, mut rng) = (RecommendationsMachine::new(), RecommendationsState::new(), SplitMix64::new(3));
        let t0 = 5_000;
        let step = run_machine(&mut m, HttpEvent::Wake, &mut st, &mut fs, true, false, &mut rng, t0);
        let HttpStep::WaitUntil { wake_at_ms } = step else { panic!("{step:?}") };
        assert!((t0..t0 + 300_000).contains(&wake_at_ms), "{wake_at_ms}");
        assert!(texts(&mut m).is_empty());
        assert!(st.get_recommendation("vampire").is_some());
        // period = 6 h + offset
        let offset = wake_at_ms - t0;
        let _ = run_machine(&mut m, HttpEvent::Wake, &mut st, &mut fs, true, false, &mut rng, wake_at_ms);
        let step = run_machine(
            &mut m,
            HttpEvent::TransportError("boom".into()),
            &mut st,
            &mut fs,
            true,
            false,
            &mut rng,
            wake_at_ms + 10,
        );
        assert_eq!(step, HttpStep::WaitUntil { wake_at_ms: wake_at_ms + 21_600_000 + offset });
        assert_eq!(texts(&mut m), vec!["Failed to get recommended skins: boom".to_string()]);
    }

    #[test]
    fn machine_invalid_files_warn_and_are_moved_aside() {
        for (body, expect) in [
            ("{not json", None),
            (r#"{"version":1,"skins":null}"#, Some("Failed to load recommendations from file: Invalid data")),
        ] {
            let mut fs = MemFs::new();
            fs.write_atomic(RECOMMENDATIONS_FILE, body.as_bytes()).unwrap();
            let (mut m, mut st, mut rng) = (RecommendationsMachine::new(), RecommendationsState::new(), SplitMix64::new(4));
            let step = run_machine(&mut m, HttpEvent::Wake, &mut st, &mut fs, true, false, &mut rng, 100_000);
            // the file existed, so the offset rule applies
            assert!(matches!(step, HttpStep::WaitUntil { .. }));
            let logs = texts(&mut m);
            assert!(logs[0].starts_with("Failed to load recommendations from file: "), "{logs:?}");
            if let Some(e) = expect {
                assert_eq!(logs[0], e);
            }
            assert!(!fs.exists(RECOMMENDATIONS_FILE));
            assert!(fs.exists("recommendations.json.corrupt-100"));
            assert_eq!(st.get_recommendations_count(&crate::config::GuiConfig::default().recommendations), 0);
        }
    }

    #[test]
    fn machine_fetch_failures_are_logged_like_java() {
        let (mut m, mut st, mut fs, mut rng) =
            (RecommendationsMachine::new(), RecommendationsState::new(), MemFs::new(), SplitMix64::new(5));
        let _ = run_machine(&mut m, HttpEvent::Wake, &mut st, &mut fs, true, false, &mut rng, 0);
        let _ = run_machine(&mut m, HttpEvent::Wake, &mut st, &mut fs, true, false, &mut rng, 0);
        // non-200
        let step = run_machine(
            &mut m,
            HttpEvent::Response(HttpResponse::new(503, "", Vec::new())),
            &mut st,
            &mut fs,
            true,
            false,
            &mut rng,
            10,
        );
        assert_eq!(step, HttpStep::WaitUntil { wake_at_ms: 21_600_000 });
        assert_eq!(texts(&mut m), vec!["Failed to get recommended skins. Response code: 503".to_string()]);
        assert!(!fs.exists(RECOMMENDATIONS_FILE));
        // invalid body
        let _ = run_machine(&mut m, HttpEvent::Wake, &mut st, &mut fs, true, false, &mut rng, 21_600_000);
        let _ = run_machine(
            &mut m,
            HttpEvent::Response(HttpResponse::new(200, "<html>", Vec::new())),
            &mut st,
            &mut fs,
            true,
            false,
            &mut rng,
            21_600_010,
        );
        let logs = texts(&mut m);
        assert!(logs[0].starts_with("Failed to get recommended skins: Invalid recommendations JSON"), "{logs:?}");
        // connections disabled: the request itself is refused, the schedule continues
        let step = run_machine(&mut m, HttpEvent::Wake, &mut st, &mut fs, true, true, &mut rng, 43_200_000);
        assert_eq!(step, HttpStep::WaitUntil { wake_at_ms: 64_800_000 });
        assert_eq!(texts(&mut m), vec!["Failed to get recommended skins: Connections are disabled.".to_string()]);
    }

    #[test]
    fn machine_save_failure_warns_but_keeps_the_data() {
        struct ReadOnly(MemFs);
        impl Fs for ReadOnly {
            fn read(&self, p: &str) -> Result<Option<Vec<u8>>, FsError> { self.0.read(p) }
            fn write_atomic(&mut self, _: &str, _: &[u8]) -> Result<(), FsError> { Err(FsError::Io("read-only".into())) }
            fn delete(&mut self, p: &str) -> Result<bool, FsError> { self.0.delete(p) }
            fn list_dir(&self, d: &str) -> Result<Vec<crate::storage::fs::DirEntry>, FsError> { self.0.list_dir(d) }
            fn rename(&mut self, a: &str, b: &str) -> Result<(), FsError> { self.0.rename(a, b) }
            fn create_dirs(&mut self, d: &str) -> Result<(), FsError> { self.0.create_dirs(d) }
            fn exists(&self, p: &str) -> bool { self.0.exists(p) }
            fn is_dir(&self, p: &str) -> bool { self.0.is_dir(p) }
        }
        let (mut m, mut st, mut rng) = (RecommendationsMachine::new(), RecommendationsState::new(), SplitMix64::new(6));
        let mut fs = ReadOnly(MemFs::new());
        let step = |m: &mut RecommendationsMachine, ev, st: &mut RecommendationsState, fs: &mut ReadOnly, rng: &mut SplitMix64| {
            m.step(ev, st, fs, true, false, "ua", rng, 0)
        };
        let _ = step(&mut m, HttpEvent::Wake, &mut st, &mut fs, &mut rng);
        let _ = step(&mut m, HttpEvent::Wake, &mut st, &mut fs, &mut rng);
        let _ = step(&mut m, HttpEvent::Response(HttpResponse::new(200, sample_json(), Vec::new())), &mut st, &mut fs, &mut rng);
        let logs = texts(&mut m);
        assert_eq!(logs.len(), 1);
        assert!(logs[0].starts_with("Failed to save recommendations to file: "), "{logs:?}");
        assert!(st.get_recommendation("vampire").is_some());
    }

    #[test]
    fn machine_count_and_lookup_follow_the_only_show_list() {
        let (mut m, mut st, mut fs, mut rng) =
            (RecommendationsMachine::new(), RecommendationsState::new(), MemFs::new(), SplitMix64::new(7));
        let _ = run_machine(&mut m, HttpEvent::Wake, &mut st, &mut fs, true, false, &mut rng, 0);
        let _ = run_machine(&mut m, HttpEvent::Wake, &mut st, &mut fs, true, false, &mut rng, 0);
        let _ = run_machine(
            &mut m,
            HttpEvent::Response(HttpResponse::new(200, sample_json(), Vec::new())),
            &mut st,
            &mut fs,
            true,
            false,
            &mut rng,
            1,
        );
        let mut cfg = crate::config::GuiConfig::default().recommendations;
        assert_eq!(st.get_recommendations_count(&cfg), 3);
        cfg.only_show_list = true;
        cfg.list = vec!["vampire".into(), "space-suit".into()];
        assert_eq!(st.get_recommendations_count(&cfg), 2);
        assert_eq!(st.get_recommendations_offset(1, 5, &cfg).len(), 1);
        // the id lookup (sr-recommendation-<id>) ignores the list
        assert!(st.get_recommendation("knight").is_some());
    }
}
