//! Pure storage-backed command cooldown logic (spec02 §3, spec06 §2.6, Plan A6).
//!
//! Matches Java's `SRCommandManager` / `CustomCooldownProcessor` semantics:
//! - Check does **not** compare expiry; any existing row blocks until removed by
//!   scheduled deletion or startup/periodic cleanup.
//! - Creation always writes the row (even for players with bypass permission, and
//!   even when `duration == 0`) and returns the scheduled deletion instant for the
//!   caller's scheduler.
//! - Startup cleanup deletes rows with `creation_time + duration <= now_secs` and
//!   schedules the rest for deletion at `creation_time + duration`.

use std::collections::BTreeSet;

use uuid::Uuid;

use crate::model::StorageCooldown;
use crate::storage::{StorageAdapter, StorageError};

/// Cooldown group used by `/skin` subcommands (`SkinCommand.java:85-86`).
pub const GROUP_SKIN: &str = "skin";
/// Cooldown group used by `/skull` (`SkullCommand.java:83-84`).
pub const GROUP_SKULL: &str = "skull";

/// Result of checking whether a player is currently on cooldown for a group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CooldownCheckResult {
    /// Player is not blocked (either bypassed or no stored cooldown row for the group).
    Allowed,
    /// Player has a stored cooldown row for the group.
    ///
    /// Note: `remaining_secs` may be `<= 0` if the row has not yet been swept by
    /// deletion/cleanup; callers pass this to `format_duration_localized`, which
    /// formats non-positive durations as `"1 second"` (spec06 §2.6).
    OnCooldown {
        cooldown: StorageCooldown,
        remaining_secs: i64,
    },
}

/// Deletion task produced by [`CooldownStore::set_cooldown`] or [`CooldownStore::startup_cleanup`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScheduledDeletion {
    pub owner: Uuid,
    pub group_name: String,
    pub delete_at_secs: i64,
    pub delay_secs: i64,
}

/// Summary of [`CooldownStore::startup_cleanup`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CooldownCleanupResult {
    /// Number of already-expired cooldown rows deleted immediately.
    pub removed: usize,
    /// Active cooldowns that should be scheduled for future deletion.
    pub scheduled: Vec<ScheduledDeletion>,
}

/// Pure facade for cooldown operations over any [`StorageAdapter`].
#[derive(Debug, Default, Clone, Copy)]
pub struct CooldownStore;

impl CooldownStore {
    /// Check whether `owner` is blocked on `group_name` (spec06 §2.6).
    ///
    /// - If `bypass` is `true` (console or `skinsrestorer.bypasscooldown`), returns `Allowed`.
    /// - Otherwise checks stored rows for `owner` without comparing expiry (exact Java quirk).
    pub fn check<A: StorageAdapter>(
        adapter: &mut A,
        owner: Uuid,
        group_name: &str,
        bypass: bool,
        now_secs: i64,
    ) -> Result<CooldownCheckResult, StorageError> {
        if bypass {
            return Ok(CooldownCheckResult::Allowed);
        }
        adapter.set_now_secs(now_secs);
        let cooldowns = adapter.get_cooldowns(owner)?;
        if let Some(cd) = cooldowns.into_iter().find(|c| c.group_name == group_name) {
            let expires_at = cd.creation_time.saturating_add(cd.duration);
            let remaining_secs = expires_at.saturating_sub(now_secs);
            Ok(CooldownCheckResult::OnCooldown {
                cooldown: cd,
                remaining_secs,
            })
        } else {
            Ok(CooldownCheckResult::Allowed)
        }
    }

    /// Persist a cooldown for `owner` and `group_name` at `now_secs` with `duration_secs`
    /// (spec06 §2.6). Writes even when `duration_secs == 0` or the player has bypass.
    #[must_use]
    pub fn set<A: StorageAdapter>(
        adapter: &mut A,
        owner: Uuid,
        group_name: &str,
        now_secs: i64,
        duration_secs: i64,
    ) -> ScheduledDeletion {
        adapter.set_now_secs(now_secs);
        let duration = duration_secs.max(0);
        adapter.set_cooldown(owner, group_name, now_secs, duration);
        ScheduledDeletion {
            owner,
            group_name: group_name.to_string(),
            delete_at_secs: now_secs.saturating_add(duration),
            delay_secs: duration,
        }
    }

    /// Delete a stored cooldown row (invoked when a scheduled deletion fires).
    pub fn remove<A: StorageAdapter>(adapter: &mut A, owner: Uuid, group_name: &str) {
        adapter.remove_cooldown(owner, group_name);
    }

    /// Startup sweep mirroring `SRCommandManager.java:115-129` (spec06 §2.6):
    /// - Deletes any cooldown where `(creation_time + duration) - now_secs <= 0`.
    /// - Returns future deletions for all remaining active cooldowns.
    pub fn startup_cleanup<A: StorageAdapter>(
        adapter: &mut A,
        now_secs: i64,
    ) -> Result<CooldownCleanupResult, StorageError> {
        adapter.set_now_secs(now_secs);
        let profiles: BTreeSet<Uuid> = adapter.get_all_cooldown_profiles()?.into_iter().collect();
        let mut result = CooldownCleanupResult::default();

        for uuid in profiles {
            let cooldowns = adapter.get_cooldowns(uuid)?;
            for cd in cooldowns {
                let delete_at = cd.creation_time.saturating_add(cd.duration);
                let seconds_until_deletion = delete_at.saturating_sub(now_secs);
                if seconds_until_deletion > 0 {
                    result.scheduled.push(ScheduledDeletion {
                        owner: uuid,
                        group_name: cd.group_name,
                        delete_at_secs: delete_at,
                        delay_secs: seconds_until_deletion,
                    });
                } else {
                    adapter.remove_cooldown(uuid, &cd.group_name);
                    result.removed += 1;
                }
            }
        }

        Ok(result)
    }

    /// Remove all due cooldowns (`creation_time + duration <= now_secs`) for a single player.
    pub fn sweep_owner<A: StorageAdapter>(
        adapter: &mut A,
        owner: Uuid,
        now_secs: i64,
    ) -> Result<usize, StorageError> {
        adapter.set_now_secs(now_secs);
        let cooldowns = adapter.get_cooldowns(owner)?;
        let mut removed = 0usize;
        for cd in cooldowns {
            if cd.creation_time.saturating_add(cd.duration) <= now_secs {
                adapter.remove_cooldown(owner, &cd.group_name);
                removed += 1;
            }
        }
        Ok(removed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::GuiConfig;
    use crate::storage::file_adapter::FileAdapter;
    use crate::storage::fs::MemFs;

    fn adapter_at(now: i64) -> FileAdapter<MemFs> {
        FileAdapter::open(MemFs::new(), GuiConfig::default(), now).unwrap()
    }

    #[test]
    fn cooldown_check_blocks_until_deleted_even_past_expiry_and_bypass_skips_check() {
        let mut adapter = adapter_at(1_000);
        let player = Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap();

        assert_eq!(
            CooldownStore::check(&mut adapter, player, GROUP_SKIN, false, 1_000).unwrap(),
            CooldownCheckResult::Allowed
        );

        let sched = CooldownStore::set(&mut adapter, player, GROUP_SKIN, 1_000, 30);
        assert_eq!(sched.delete_at_secs, 1_030);
        assert_eq!(sched.delay_secs, 30);

        // Active cooldown blocks non-bypass player
        match CooldownStore::check(&mut adapter, player, GROUP_SKIN, false, 1_010).unwrap() {
            CooldownCheckResult::OnCooldown { remaining_secs, .. } => {
                assert_eq!(remaining_secs, 20);
            }
            CooldownCheckResult::Allowed => panic!("expected OnCooldown"),
        }

        // Bypass skips check even while row exists
        assert_eq!(
            CooldownStore::check(&mut adapter, player, GROUP_SKIN, true, 1_010).unwrap(),
            CooldownCheckResult::Allowed
        );

        // Exact Java spec06 §2.6 quirk: check does NOT compare expiry; row still blocks at t=2000
        match CooldownStore::check(&mut adapter, player, GROUP_SKIN, false, 2_000).unwrap() {
            CooldownCheckResult::OnCooldown { remaining_secs, .. } => {
                assert_eq!(remaining_secs, -970);
            }
            CooldownCheckResult::Allowed => panic!("expected OnCooldown until row removed"),
        }

        // Removing the row unblocks immediately
        CooldownStore::remove(&mut adapter, player, GROUP_SKIN);
        assert_eq!(
            CooldownStore::check(&mut adapter, player, GROUP_SKIN, false, 2_000).unwrap(),
            CooldownCheckResult::Allowed
        );
    }

    #[test]
    fn cooldown_startup_cleanup_deletes_expired_and_schedules_active() {
        let mut adapter = adapter_at(1_000);
        let p1 = Uuid::parse_str("00000000-0000-0000-0000-000000000001").unwrap();
        let p2 = Uuid::parse_str("00000000-0000-0000-0000-000000000002").unwrap();

        // Expired at 1030, exact boundary at 1050, active until 1080, zero-duration at 1050
        let _ = CooldownStore::set(&mut adapter, p1, GROUP_SKIN, 1_000, 30);
        let _ = CooldownStore::set(&mut adapter, p1, GROUP_SKULL, 1_020, 30);
        let _ = CooldownStore::set(&mut adapter, p2, GROUP_SKIN, 1_050, 30);
        let _ = CooldownStore::set(&mut adapter, p2, GROUP_SKULL, 1_050, 0);

        let res = CooldownStore::startup_cleanup(&mut adapter, 1_050).unwrap();
        assert_eq!(res.removed, 3);
        assert_eq!(res.scheduled.len(), 1);
        assert_eq!(res.scheduled[0].owner, p2);
        assert_eq!(res.scheduled[0].group_name, GROUP_SKIN);
        assert_eq!(res.scheduled[0].delay_secs, 30);
        assert_eq!(res.scheduled[0].delete_at_secs, 1_080);

        assert_eq!(
            CooldownStore::check(&mut adapter, p1, GROUP_SKIN, false, 1_050).unwrap(),
            CooldownCheckResult::Allowed
        );
        assert_eq!(
            CooldownStore::check(&mut adapter, p2, GROUP_SKULL, false, 1_050).unwrap(),
            CooldownCheckResult::Allowed
        );
        assert!(matches!(
            CooldownStore::check(&mut adapter, p2, GROUP_SKIN, false, 1_050).unwrap(),
            CooldownCheckResult::OnCooldown { .. }
        ));
    }
}
