//! Pure-Rust HTTP state machines, lookup chains, and payload codecs (spec03).
//!
//! No networking or blocking I/O occurs inside `skins-core`. Every external call is
//! modelled as a pure state machine yielding [`http::HttpRequest`] descriptors and
//! resuming on [`http::HttpEvent`] responses or transport errors.

pub mod batch;
pub mod dump;
pub mod http;
pub mod mineskin;
pub mod mojang;
pub mod recommendations;
pub mod service_checker;

/// Deterministic or host-provided pseudo-random generator used for recommendation
/// shuffling, default-skin random picks, service-checker account selection, and
/// refresh jitter.
pub trait Rng {
    /// Produce the next 64-bit pseudo-random value.
    fn next_u64(&mut self) -> u64;

    /// Produce a pseudo-random index in `0..upper` (or `0` if `upper <= 1`).
    fn gen_range_usize(&mut self, upper: usize) -> usize {
        if upper <= 1 {
            return 0;
        }
        let bound = u64::try_from(upper).unwrap_or(u64::MAX);
        if bound <= 1 {
            return 0;
        }
        let threshold = (u64::MAX - bound + 1) % bound;
        let mut r = self.next_u64();
        let mut guard = 0u8;
        while r < threshold && guard < 16 {
            r = self.next_u64();
            guard = guard.saturating_add(1);
        }
        usize::try_from(r % bound).unwrap_or(0)
    }
}

/// Fast, deterministic SplitMix64 PRNG for unit tests and seeded shuffles.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SplitMix64 {
    state: u64,
}

impl SplitMix64 {
    /// Create a new generator with the given seed.
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self { state: seed }
    }
}

impl Rng for SplitMix64 {
    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }
}

/// Upstream service metrics buckets matching Java's `MetricsCounter.Service` (spec03 §3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Service {
    MojangUuid,
    MojangProfile,
    ElyByUuid,
    ElyByProfile,
    EclipseUuid,
    EclipseProfile,
    MineSkinCalls,
}

impl Service {
    /// All service variants in stable order.
    pub const ALL: [Self; 7] = [
        Self::MojangUuid,
        Self::MojangProfile,
        Self::ElyByUuid,
        Self::ElyByProfile,
        Self::EclipseUuid,
        Self::EclipseProfile,
        Self::MineSkinCalls,
    ];
}

/// In-memory per-service call counter (spec03 §3).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MetricsCounter {
    mojang_uuid: u64,
    mojang_profile: u64,
    ely_by_uuid: u64,
    ely_by_profile: u64,
    eclipse_uuid: u64,
    eclipse_profile: u64,
    mineskin_calls: u64,
}

impl MetricsCounter {
    /// Create a zeroed counter.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            mojang_uuid: 0,
            mojang_profile: 0,
            ely_by_uuid: 0,
            ely_by_profile: 0,
            eclipse_uuid: 0,
            eclipse_profile: 0,
            mineskin_calls: 0,
        }
    }

    /// Increment the counter for `service`.
    pub fn increment(&mut self, service: Service) {
        let slot = match service {
            Service::MojangUuid => &mut self.mojang_uuid,
            Service::MojangProfile => &mut self.mojang_profile,
            Service::ElyByUuid => &mut self.ely_by_uuid,
            Service::ElyByProfile => &mut self.ely_by_profile,
            Service::EclipseUuid => &mut self.eclipse_uuid,
            Service::EclipseProfile => &mut self.eclipse_profile,
            Service::MineSkinCalls => &mut self.mineskin_calls,
        };
        *slot = slot.saturating_add(1);
    }

    /// Read the current count for `service`.
    #[must_use]
    pub const fn get(&self, service: Service) -> u64 {
        match service {
            Service::MojangUuid => self.mojang_uuid,
            Service::MojangProfile => self.mojang_profile,
            Service::ElyByUuid => self.ely_by_uuid,
            Service::ElyByProfile => self.ely_by_profile,
            Service::EclipseUuid => self.eclipse_uuid,
            Service::EclipseProfile => self.eclipse_profile,
            Service::MineSkinCalls => self.mineskin_calls,
        }
    }

    /// Sum of all service counts.
    #[must_use]
    pub const fn total(&self) -> u64 {
        self.mojang_uuid
            .saturating_add(self.mojang_profile)
            .saturating_add(self.ely_by_uuid)
            .saturating_add(self.ely_by_profile)
            .saturating_add(self.eclipse_uuid)
            .saturating_add(self.eclipse_profile)
            .saturating_add(self.mineskin_calls)
    }

    /// Reset all counters to zero.
    pub fn reset(&mut self) {
        *self = Self::new();
    }
}

pub use batch::{BatchCompletion, BatchPollOutput, BatchTicket, EnqueueResult, MojangBatchScheduler};
pub use dump::{
    DumpBuildInfo, DumpEnvironmentInfo, DumpInfo, DumpOsInfo, DumpPlatformInfo, DumpPluginEntry,
    DumpPluginInfo, DumpStorageType, build_dump_plugin_info, build_dump_request,
    config_to_redacted_json, parse_dump_response,
};
pub use http::{
    HttpEvent, HttpMethod, HttpRequest, HttpResponse, HttpStep, build_http_request,
    plugin_user_agent,
};
pub use mineskin::{
    MineSkinGenMachine, MineSkinLimiter, MineSkinSettings, MineSkinUrlRequest, form_url_encode,
};
pub use mojang::{
    MojangSettings, MojangSkinLookupMachine, ProfileLookupMachine, UuidLookupMachine,
};
pub use recommendations::{
    RecommendationsLoadOutcome, RecommendationsMachine, RecommendationsResponse,
    RecommendationsState, SkinInfo,
};
pub use service_checker::{
    OFFLINE_CRITICAL_BANNER, ServiceCheckResponse, ServiceCheckerMachine,
};
