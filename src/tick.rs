//! The single repeating task (plan A2, rule R5): job driver, delayed work queue, housekeeping.
//!
//! No other scheduled task exists anywhere in the plugin. Delayed work is a queue inside this
//! task ([`run_later`]); every run is time-budgeted (default 1 ms, hard cap 3 ms) and the whole
//! thing measures itself so `skinsdebug info` can show the worst tick.

use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use pumpkin_plugin_api::Server;
use pumpkin_plugin_api::scheduler;
use skins_core::storage::CooldownStore;
use tracing::{debug, warn};
use uuid::Uuid;

use crate::state::{state, with_core, with_marks, with_sched};
use crate::util::now_secs;

/// Default time budget of the job driver per tick.
pub const DEFAULT_BUDGET: Duration = Duration::from_millis(1);
/// Hard cap of the budget.
pub const HARD_CAP: Duration = Duration::from_millis(3);
/// Delayed jobs run per tick at most.
const LATER_PER_TICK: usize = 32;

/// Delayed work (plain data, never closures: rule R2/R8).
#[derive(Debug, Clone)]
pub enum Later {
    /// The round trip of `uuid` did not progress for `generation` (rollback).
    TripTimeout { uuid: Uuid, generation: u64 },
    /// Send the return teleport of the round trip (after `PlayerChangedWorldEvent(limbo)`).
    TripReturn { uuid: Uuid },
    /// XP and effects are resent after the return (feasibility §3.4).
    Resend { uuid: Uuid },
    /// The `NOTICE` message after a round trip.
    Notice { uuid: Uuid },
    /// A player who joined inside the limbo world is sent home.
    LimboRescue { uuid: Uuid },
    /// The offline-mode skin warning of a player who just joined (spec09 §1.11).
    OfflineWarning { uuid: Uuid },
    /// Put a player back onto the vehicle they were dismounted from (spec09 §3.7).
    Remount { uuid: Uuid, vehicle: Uuid, world: String, tries: u8 },
    /// `apply_skin_property` / `apply_skin_identifier` of the plugin API (needs the server handle).
    IpcApply { uuid: Uuid, property: skins_core::model::SkinProperty },
    /// `apply_skin` of the plugin API: resolve the skin of the player, then apply it.
    IpcResolve { uuid: Uuid },
    /// A refresh that had to wait (player dead / not ready yet).
    RetryRefresh { uuid: Uuid, tries: u8 },
    /// The actions of a GUI click (`GUIActionListener.handle`, run after the click event).
    GuiActions { uuid: Uuid, payloads: Vec<skins_core::gui::GuiActionPayload> },
    /// The actions of a click in a GUI the proxy opened: sent back to the proxy.
    ProxyGuiActions { uuid: Uuid, payloads: Vec<skins_core::gui::GuiActionPayload> },
    /// `skinUpdateV2/V3` from the proxy: apply, then answer the ack.
    ProxyApply { uuid: Uuid, property: skins_core::model::SkinProperty, ack: Option<skins_core::proxy::Ack> },
    /// `giveSkull` from the proxy.
    ProxyGiveSkull { uuid: Uuid, display_name: String, texture_hash: String, tries: u8 },
    /// The scheduled update check (spec09 §1.8).
    UpdateCheck,
    /// The `OUTDATED` message for an admin who joined.
    OutdatedNotice { uuid: Uuid },
    /// Close the skins window of a player (`player.close_inventory`, after a click).
    /// `opens`: the player's `gui_opens` count when the click was handled.
    CloseGui { uuid: Uuid, opens: u32 },
    /// `openGUI` from the proxy.
    ProxyOpenGui { uuid: Uuid, inv: Box<skins_core::gui::SRInventory> },
}

/// Scheduler state (behind one mutex in the global state).
#[derive(Default)]
pub struct Sched {
    pub tick: u64,
    later: Vec<(u64, Later)>,
    /// Cooldown rows to delete when due: `(delete_at_epoch_secs, owner, group)`.
    cooldowns: Vec<(i64, Uuid, String)>,
    pub last_tick_us: u64,
    pub max_tick_us: u64,
    pub ticks_over_hard_cap: u64,
    /// The slowest event handler of this plugin (login, join, leave, world change), microseconds.
    pub max_handler_us: u64,
}

impl Sched {
    #[must_use]
    pub fn pending_later(&self) -> usize {
        self.later.len()
    }

    #[must_use]
    pub fn pending_cooldowns(&self) -> usize {
        self.cooldowns.len()
    }
}

/// Measures one event handler of this plugin (plan 06 C4): records its duration when dropped.
pub struct HandlerTimer(Instant);

impl HandlerTimer {
    #[must_use]
    pub fn start() -> Self {
        Self(Instant::now())
    }
}

impl Drop for HandlerTimer {
    fn drop(&mut self) {
        let us = u64::try_from(self.0.elapsed().as_micros()).unwrap_or(u64::MAX);
        with_sched(|s| s.max_handler_us = s.max_handler_us.max(us));
    }
}

/// Current tick counter of the plugin task.
#[must_use]
pub fn now_tick() -> u64 {
    with_sched(|s| s.tick)
}

/// Queue `job` to run in `ticks` ticks (1 = next tick).
pub fn run_later(ticks: u64, job: Later) {
    with_sched(|s| {
        let at = s.tick.saturating_add(ticks.max(1));
        s.later.push((at, job));
    });
}

/// Remember cooldown deletions (B5, spec06 §2.6).
pub fn schedule_cooldown_deletions(list: Vec<(i64, Uuid, String)>) {
    with_sched(|s| s.cooldowns.extend(list));
}

/// Start the repeating task.
pub fn start() {
    let id = scheduler::schedule_repeating_task(1, 1, on_tick);
    state().tick_task.store(id, Ordering::Relaxed);
}

/// Cancel the repeating task (plugin unload).
pub fn stop() {
    let id = state().tick_task.swap(u32::MAX, Ordering::Relaxed);
    if id != u32::MAX {
        scheduler::cancel_task(id);
    }
}

async fn on_tick(server: Server) {
    if state().shutting_down.load(Ordering::Relaxed) {
        return;
    }
    let start = Instant::now();
    let tick = with_sched(|s| {
        s.tick = s.tick.saturating_add(1);
        s.tick
    });

    // 1. due delayed work
    let due: Vec<Later> = with_sched(|s| {
        let mut due = Vec::new();
        let mut i = 0;
        while i < s.later.len() && due.len() < LATER_PER_TICK {
            if s.later.get(i).is_some_and(|(at, _)| *at <= tick) {
                due.push(s.later.remove(i).1);
            } else {
                i += 1;
            }
        }
        due
    });
    for job in due {
        crate::apply::run_job(&server, job).await;
    }

    // 2. the job driver gets whatever is left of the budget
    let used = start.elapsed();
    let budget = DEFAULT_BUDGET.saturating_sub(used).max(Duration::from_micros(200));
    crate::jobs::poll_jobs(&server, budget.min(HARD_CAP)).await;

    // 3. housekeeping once per second
    if tick % 20 == 0 {
        housekeeping(tick);
    }

    let us = u64::try_from(start.elapsed().as_micros()).unwrap_or(u64::MAX);
    with_sched(|s| {
        s.last_tick_us = us;
        s.max_tick_us = s.max_tick_us.max(us);
        if us > u64::try_from(HARD_CAP.as_micros()).unwrap_or(3000) {
            s.ticks_over_hard_cap = s.ticks_over_hard_cap.saturating_add(1);
        }
    });
}

fn housekeeping(tick: u64) {
    // transfer marks
    with_marks(|m| {
        m.transfers.retain(|_, mark| !mark.expired(tick));
        m.transferred.retain(|_, until| *until > tick);
    });

    // due cooldown deletions (bounded)
    let now = now_secs();
    let due: Vec<(Uuid, String)> = with_sched(|s| {
        let mut due = Vec::new();
        let mut i = 0;
        while i < s.cooldowns.len() && due.len() < 16 {
            if s.cooldowns.get(i).is_some_and(|(at, _, _)| *at <= now) {
                let (_, owner, group) = s.cooldowns.remove(i);
                due.push((owner, group));
            } else {
                i += 1;
            }
        }
        due
    });
    if due.is_empty() {
        return;
    }
    let removed = with_core(|core| {
        for (owner, group) in &due {
            CooldownStore::remove(&mut core.adapter, *owner, group);
        }
        due.len()
    });
    match removed {
        Some(n) => debug!("Removed {n} expired cooldowns"),
        None => warn!("Cooldown deletions skipped: storage is not initialised"),
    }
}
