//! Pure state machines of the Pumpkin skin refresh (plan 03 D1, feasibility §3.2 / §4.1).
//!
//! The plugin drives host calls; every decision lives here so it is unit-tested natively:
//! - [`Trip`]: the world round trip through the limbo world that makes the server re-send the
//!   tab entry and the entity of a player to every viewer;
//! - [`TransferMark`]: hides the leave/join messages of a player who reconnects on purpose;
//! - [`LoginPhase`]: where the login resolution of one player stands.

use crate::model::SkinProperty;

/// Ticks after which a stuck round trip is rolled back (plan D1: "after 100 ticks").
pub const TRIP_TIMEOUT_TICKS: u64 = 100;

/// Ticks a transfer mark lives (the client needs a TCP + login round trip; generous).
pub const TRANSFER_MARK_TICKS: u64 = 20 * 60;

/// Ticks after a transfer during which the player is not transferred again (loop guard).
pub const TRANSFER_GUARD_TICKS: u64 = 20 * 60;

/// Host of a TRANSFER self-refresh: `pumpkin.transferHost` when set, else the address the
/// client connected with (the handshake address; Forge-style `\0` suffixes and a trailing dot
/// removed). `None` when no usable host exists.
#[must_use]
pub fn transfer_host(configured: &str, handshake_address: &str) -> Option<String> {
    let configured = configured.trim();
    if !configured.is_empty() {
        return Some(configured.to_string());
    }
    let address = handshake_address.split('\0').next().unwrap_or("").trim().trim_end_matches('.');
    let usable = !address.is_empty()
        && address.len() <= 255
        && address.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ':' | '[' | ']'));
    usable.then(|| address.to_string())
}

/// Where a login resolution stands for one player (E1-E3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginPhase {
    /// A job is resolving the skin; the player has not reached `player-login-event` yet.
    Resolving,
    /// The job finished before the login event: `Some(property)` is applied at login.
    Resolved(Option<SkinProperty>),
    /// The login event ran; late results go through the full apply.
    LoggedIn,
}

/// What the login event handler does with the phase of a player.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginDecision {
    /// Apply this property with `set_skin` now (before the join broadcast).
    ApplyNow(SkinProperty),
    /// Nothing to apply (no skin resolved, or no job known for the player).
    Nothing,
    /// The job is still running: the result is applied with a full refresh when it finishes.
    Wait,
}

impl LoginPhase {
    /// Decide at `player-login-event` and return the next phase.
    #[must_use]
    pub fn on_login(self) -> (LoginDecision, Self) {
        match self {
            Self::Resolved(Some(property)) => (LoginDecision::ApplyNow(property), Self::LoggedIn),
            Self::Resolved(None) => (LoginDecision::Nothing, Self::LoggedIn),
            Self::Resolving => (LoginDecision::Wait, Self::LoggedIn),
            Self::LoggedIn => (LoginDecision::Nothing, Self::LoggedIn),
        }
    }

    /// A resolution job finished. Returns the next phase and, when the player is already in
    /// the game, the property that needs the full apply (E3).
    #[must_use]
    pub fn on_resolved(self, result: Option<SkinProperty>) -> (Self, Option<SkinProperty>) {
        match self {
            Self::Resolving => (Self::Resolved(result), None),
            Self::LoggedIn => (Self::LoggedIn, result),
            Self::Resolved(old) => (Self::Resolved(result.or(old)), None),
        }
    }
}

/// Transfer mark (`pumpkin.selfRefresh = TRANSFER`): hides the leave/join messages of a
/// reconnecting player.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransferMark {
    pub expires_tick: u64,
    pub left: bool,
}

impl TransferMark {
    #[must_use]
    pub const fn new(now_tick: u64) -> Self {
        Self {
            expires_tick: now_tick.saturating_add(TRANSFER_MARK_TICKS),
            left: false,
        }
    }

    #[must_use]
    pub const fn expired(&self, now_tick: u64) -> bool {
        now_tick >= self.expires_tick
    }
}

/// Phase of a world round trip.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TripPhase {
    /// Teleport to limbo issued, waiting for `PlayerChangedWorldEvent(limbo)`.
    ToLimbo,
    /// Return teleport issued, waiting for `PlayerChangedWorldEvent(origin)`.
    Returning,
}

/// What the plugin does after an event or a timeout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TripAction {
    /// The event does not concern this trip.
    Ignore,
    /// Teleport the player back to the remembered position (return leg).
    ReturnToOrigin,
    /// The trip is over: resend XP and effects, then run `again` / the `notice` message.
    Finish { again: bool, notice: bool },
    /// The trip is over without the expected arrival (rollback): teleport home, no resend.
    Rollback,
}

/// One world round trip of a player (feasibility §4.1).
#[derive(Debug, Clone, PartialEq)]
pub struct Trip {
    pub origin_world: String,
    pub pos: (f64, f64, f64),
    pub yaw: f32,
    pub pitch: f32,
    pub phase: TripPhase,
    /// Bumped on every phase change; stale timeouts compare against it.
    pub generation: u64,
    /// A second apply arrived during the trip: run one more afterwards.
    pub again: bool,
    /// Tell the player after the trip that the own skin needs a rejoin (`NOTICE`).
    pub notice: bool,
}

impl Trip {
    #[must_use]
    pub fn new(origin_world: impl Into<String>, pos: (f64, f64, f64), yaw: f32, pitch: f32) -> Self {
        Self {
            origin_world: origin_world.into(),
            pos,
            yaw,
            pitch,
            phase: TripPhase::ToLimbo,
            generation: 1,
            again: false,
            notice: false,
        }
    }

    /// `PlayerChangedWorldEvent` of the player: `to_world` is the world arrived in.
    pub fn on_changed_world(&mut self, to_world: &str, limbo: &str) -> TripAction {
        match self.phase {
            TripPhase::ToLimbo if to_world == limbo => {
                self.phase = TripPhase::Returning;
                self.generation = self.generation.saturating_add(1);
                TripAction::ReturnToOrigin
            }
            TripPhase::Returning if to_world == self.origin_world => TripAction::Finish {
                again: self.again,
                notice: self.notice,
            },
            _ => TripAction::Ignore,
        }
    }

    /// A timeout scheduled for `generation` fired: stale timeouts are ignored.
    #[must_use]
    pub fn on_timeout(&self, generation: u64) -> TripAction {
        if generation == self.generation {
            TripAction::Rollback
        } else {
            TripAction::Ignore
        }
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    #[test]
    fn transfer_host_choice() {
        assert_eq!(transfer_host("play.example.com", "other"), Some("play.example.com".to_string()));
        assert_eq!(transfer_host("  ", "mc.example.com."), Some("mc.example.com".to_string()));
        assert_eq!(transfer_host("", "mc.example.com\0FML\0"), Some("mc.example.com".to_string()));
        assert_eq!(transfer_host("", "127.0.0.1"), Some("127.0.0.1".to_string()));
        assert_eq!(transfer_host("", ""), None);
        assert_eq!(transfer_host("", "\0FML"), None);
        assert_eq!(transfer_host("", "bad host"), None);
    }

    use super::*;

    fn trip() -> Trip {
        Trip::new("world", (1.0, 64.0, 2.0), 90.0, 10.0)
    }

    #[test]
    fn trip_goes_to_limbo_and_back() {
        let mut t = trip();
        assert_eq!(t.on_changed_world("world", "limbo"), TripAction::Ignore);
        assert_eq!(t.on_changed_world("limbo", "limbo"), TripAction::ReturnToOrigin);
        assert_eq!(t.phase, TripPhase::Returning);
        assert_eq!(t.generation, 2);
        // the limbo arrival twice does not trigger a second return
        assert_eq!(t.on_changed_world("limbo", "limbo"), TripAction::Ignore);
        assert_eq!(
            t.on_changed_world("world", "limbo"),
            TripAction::Finish { again: false, notice: false }
        );
    }

    #[test]
    fn finish_carries_again_and_notice() {
        let mut t = trip();
        t.again = true;
        t.notice = true;
        t.on_changed_world("limbo", "limbo");
        assert_eq!(
            t.on_changed_world("world", "limbo"),
            TripAction::Finish { again: true, notice: true }
        );
    }

    #[test]
    fn stale_timeouts_are_ignored() {
        let mut t = trip();
        let first = t.generation;
        assert_eq!(t.on_timeout(first), TripAction::Rollback);
        t.on_changed_world("limbo", "limbo");
        assert_eq!(t.on_timeout(first), TripAction::Ignore);
        assert_eq!(t.on_timeout(t.generation), TripAction::Rollback);
    }

    #[test]
    fn login_phase_resolved_before_login_applies_at_login() {
        let p = SkinProperty::of("v", "s");
        let phase = LoginPhase::Resolving;
        let (phase, now) = phase.on_resolved(Some(p.clone()));
        assert_eq!(now, None);
        let (decision, phase) = phase.on_login();
        assert_eq!(decision, LoginDecision::ApplyNow(p));
        assert_eq!(phase, LoginPhase::LoggedIn);
    }

    #[test]
    fn login_phase_resolved_after_login_needs_full_apply() {
        let p = SkinProperty::of("v", "s");
        let (decision, phase) = LoginPhase::Resolving.on_login();
        assert_eq!(decision, LoginDecision::Wait);
        let (phase, now) = phase.on_resolved(Some(p.clone()));
        assert_eq!(phase, LoginPhase::LoggedIn);
        assert_eq!(now, Some(p));
        let (_, none) = LoginPhase::LoggedIn.on_resolved(None);
        assert_eq!(none, None);
    }

    #[test]
    fn login_phase_resolved_without_skin_does_nothing() {
        let (decision, _) = LoginPhase::Resolved(None).on_login();
        assert_eq!(decision, LoginDecision::Nothing);
    }

    #[test]
    fn transfer_mark_expires() {
        let m = TransferMark::new(100);
        assert!(!m.expired(100 + TRANSFER_MARK_TICKS - 1));
        assert!(m.expired(100 + TRANSFER_MARK_TICKS));
        assert!(!m.left);
    }
}
