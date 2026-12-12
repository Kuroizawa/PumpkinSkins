//! The update checker (spec09 §1.8): a check at start-up, then one every 60..240 minutes.
//!
//! The result only sets the "outdated" flag, prints the banner and lets admins see the
//! `OUTDATED` message when they join (spec09 §2.6). There is no downloader: a WASM plugin cannot
//! replace its own module.

use std::sync::atomic::{AtomicBool, Ordering};

use pumpkin_plugin_api::Server;
use skins_core::connections::Rng;
use skins_core::update::{
    INFO_AUTO_UPDATER_DISABLED, UpdateCause, WARN_RELEASE_FAILED, build_update_request, is_version_newer, parse_release,
    up_to_date_banner, update_available_banner,
};
use tracing::{debug, info, warn};

use crate::jobs::{Kind, Machine, Output};
use crate::msg::Target;
use crate::state::{is_proxy_mode, with_core};
use crate::tick::{Later, run_later};

static OUTDATED: AtomicBool = AtomicBool::new(false);
static BANNER_PRINTED: AtomicBool = AtomicBool::new(false);
static INITIALISED: AtomicBool = AtomicBool::new(false);

/// Ticks per minute (the server tick rate is 20 per second).
const TICKS_PER_MINUTE: u64 = 1200;

const VERSION: &str = env!("CARGO_PKG_VERSION");
const COMMIT: &str = env!("PUMPKINSKINS_COMMIT");

/// Has a newer release been seen (`SRPlugin.isOutdated`)?
#[must_use]
pub fn is_outdated() -> bool {
    OUTDATED.load(Ordering::Relaxed)
}

/// `noautoupdate.txt` or the legacy `noupdate.txt` in the data folder.
fn updater_disabled() -> bool {
    let dir = std::path::PathBuf::from(crate::state::data_dir());
    dir.join("noautoupdate.txt").exists() || dir.join("noupdate.txt").exists()
}

/// `UpdateCheckInit.run` (once): check now, then repeat at a random 60..240 minutes.
pub fn init(server: &Server) {
    if INITIALISED.swap(true, Ordering::Relaxed) {
        return;
    }
    // `noautoupdate.txt` switches the check off (Java only stops the downloader, which this port
    // does not have; a file that left the check running would do nothing here).
    if updater_disabled() {
        info!("{INFO_AUTO_UPDATER_DISABLED}");
        return;
    }
    run_check(server, UpdateCause::Startup);
    schedule_next();
}

fn schedule_next() {
    let minutes = with_core(|c| 60 + c.rng.gen_range_usize(181)).unwrap_or(60);
    let ticks = u64::try_from(minutes).unwrap_or(60).saturating_mul(TICKS_PER_MINUTE);
    run_later(ticks, Later::UpdateCheck);
}

/// The scheduled run (`Later::UpdateCheck`).
pub fn scheduled(server: &Server) {
    if updater_disabled() {
        return;
    }
    run_check(server, UpdateCause::Scheduled);
    schedule_next();
}

fn print(lines: &[String]) {
    for line in lines {
        info!("{line}");
    }
}

fn run_check(_server: &Server, cause: UpdateCause) {
    let Some((no_connections, ua)) = with_core(|c| (c.cfg.advanced.no_connections, c.user_agent.clone())) else {
        return;
    };
    // `UpdateCheckExecutor`: with no connections the banner is printed on every run.
    if no_connections {
        print(&up_to_date_banner(UpdateCause::NetworkDisabled, VERSION, COMMIT, is_proxy_mode(), updater_disabled()));
        return;
    }
    match build_update_request(false, &ua) {
        Ok(req) => {
            crate::jobs::spawn(Kind::UpdateCheck { cause }, Machine::Raw(Some(req)));
        }
        Err(e) => debug!("Update check not started: {e}"),
    }
}

/// The request finished (`UpdateCheckerGitHub.checkUpdate`).
pub fn on_result(cause: UpdateCause, out: Output) {
    let Output::Raw(result) = out else { return };
    let tag = match result {
        Ok(resp) => parse_release(&resp),
        Err(e) => Err(e),
    };
    let tag = match tag {
        Ok(tag) => tag,
        Err(e) => {
            warn!("{WARN_RELEASE_FAILED}");
            debug!("Update check failed: {e}");
            return;
        }
    };
    match is_version_newer(VERSION, &tag) {
        Ok(true) => {
            OUTDATED.store(true, Ordering::Relaxed);
            let first = !BANNER_PRINTED.swap(true, Ordering::Relaxed);
            print(&update_available_banner(first, &tag, VERSION, COMMIT, is_proxy_mode()));
        }
        Ok(false) => {
            if cause != UpdateCause::Scheduled {
                print(&up_to_date_banner(cause, VERSION, COMMIT, is_proxy_mode(), updater_disabled()));
            }
        }
        // Java lets the NumberFormatException escape; the port logs it.
        Err(e) => debug!("Update check: cannot compare versions: {e}"),
    }
}

/// `AdminInfoListenerAdapter` (spec09 §2.6): the `OUTDATED` message for admins who join.
pub async fn notify_admin(server: &Server, uuid: uuid::Uuid) {
    if !is_outdated() {
        return;
    }
    let Some(player) = server.get_player_by_uuid(crate::util::to_wit(uuid)) else { return };
    if player.has_permission(skins_core::commands::Perm::Sr.node()).await {
        crate::msg::send(&Target::Player(&player), skins_core::messages::Message::Outdated,
            &[skins_core::messages::Placeholder::parsed("platform", "Pumpkin Server")],
        );
    }
}
