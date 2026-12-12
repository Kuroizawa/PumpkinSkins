//! Java and Bedrock players on Pumpkin: the pure decisions (PARITY D15, "Bedrock players").
//!
//! Pumpkin speaks the Bedrock protocol itself; there is no Geyser and no Floodgate. The facts the
//! decisions below rest on (Pumpkin `f8a6960`, `pumpkin-core/src/...`; the host calls rechecked on
//! `0.3.0+26.4-26.70`, whose lines are given as such):
//! - A Bedrock player is a normal `Player` whose connection is `ClientPlatform::Bedrock`
//!   (`net/mod.rs:146`, 0.3.0 `:148`); API v0.2 tells it by `player.as_bedrock()` being `some`
//!   (0.3.0 `pumpkin-wasm-host/src/player.rs:2880-2889`). `as_java()` is `none` for Bedrock players
//!   *and* for simulated players (`ClientPlatform::SimulatedPlayer`), so it is not a Bedrock test.
//! - The Bedrock login builds a profile with **no properties** (`net/bedrock/login/login.rs:93-98`);
//!   the uuid is a version-3 MD5 of `pocket-auth-1-xuid:<xuid>` (`pumpkin-auth/src/jwt/mod.rs:500-533`),
//!   the name the gamertag with the configured prefix, spaces maybe replaced (`login.rs:14`).
//!   The pre-login event carries only name, uuid and address (`login.rs:255-263`).
//! - The skin the Bedrock client sends (`ClientData.skin_data`) is parsed but used nowhere: Java
//!   viewers get the profile's `textures` (none, so Steve/Alex), Bedrock viewers get the
//!   server-side `bedrock_skin`, which is converted **once** from the `textures` property in a task
//!   spawned by `Server::add_player` before `player-login-event` (`server/mod.rs:792-801`, `:825`), else stays
//!   a white placeholder (`entity/player.rs:951-958`, `pumpkin-protocol/.../player_list.rs:118`).
//!   `set_skin` changes only the profile (0.3.0 `pumpkin-wasm-host/src/player.rs:2648-2662`).
//!
//! Consequences: a `textures` property set on a Bedrock player is what Java viewers see of them
//! (they see nothing else), it changes nothing for Bedrock viewers or the player, and a Mojang
//! lookup by a Bedrock name would show the skin of an unrelated Java account.

use uuid::Uuid;

use crate::config::SelfRefresh;
use crate::uuid_utils::offline_uuid;

/// A hint, before the player exists, that a connecting player is a Bedrock player.
///
/// The pre-login event has no platform flag. A Java player on Pumpkin has a version-4 uuid
/// (Mojang, or a forwarding proxy in online mode) or the offline uuid of their name; a Bedrock
/// player has a version-3 uuid made from the xuid, which is never the offline uuid of the name.
/// The login event decides for sure (`as_bedrock()`); this hint only saves the lookups that would
/// be started (and thrown away) for a Bedrock player in the meantime. A wrong `true` merely
/// starts the resolution of a Java player at the login event instead of the pre-login event.
#[must_use]
pub fn looks_like_bedrock(uuid: Uuid, name: &str) -> bool {
    uuid.get_version_num() == 3 && uuid != offline_uuid(name)
}

/// `true` when `name` can be used as a file name component: legacy player files are found by
/// name (`legacy/players/<name>.legacyplayer`). A Bedrock name in Bedrock offline mode comes from
/// an unverified client token, so it is checked before it touches the file system.
#[must_use]
pub fn is_plain_file_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && !name.contains(['/', '\\', '\0', ':'])
}

/// How the clients are refreshed after the skin of a player changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshPlan {
    /// No refresh: the player has no Java connection.
    Nothing,
    /// The world round trip (viewers) followed by the rejoin notice (the player).
    RoundTrip,
    /// A transfer (player and viewers); the round trip when no transfer can be made.
    Transfer,
    /// The world round trip, with the player's own tab entry replaced while they are parked in
    /// the limbo world, so the respawn of the way back shows them the new skin (no notice).
    RoundTripWithSelf,
}

/// The refresh for a player whose skin was just set.
///
/// - Java player: `pumpkin.selfRefresh` decides.
/// - Bedrock player: nothing. Neither the player nor Bedrock viewers can see a `textures` skin, so
///   a transfer would reconnect them for nothing; the round trip would refresh Java viewers, but
///   it moves the player through two same-dimension `CChangeDimension` loads on the Bedrock client
///   (`entity/player.rs:5205-5227`), which has not been tried with a real client. Java viewers
///   get the skin with the next tab entry the server builds (join, world change).
/// - Simulated players (neither): nothing, there is no client.
#[must_use]
pub fn refresh_plan(has_java_connection: bool, mode: SelfRefresh) -> RefreshPlan {
    if !has_java_connection {
        return RefreshPlan::Nothing;
    }
    match mode {
        SelfRefresh::Transfer => RefreshPlan::Transfer,
        SelfRefresh::Notice => RefreshPlan::RoundTrip,
        SelfRefresh::Respawn => RefreshPlan::RoundTripWithSelf,
    }
}

/// What the login event does with the resolution the pre-login event started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginRestart {
    /// Keep it (or none was started and none is needed).
    Keep,
    /// Drop what the pre-login event started (if anything) and resolve again with the facts of
    /// the login event.
    Restart,
}

/// Decide at the login event, where platform and profile are known.
///
/// `pre_login_online` is the guess the pre-login event made (the server's `online_mode`; the
/// profile is not available there), `has_online_properties` whether the login profile carries a
/// `textures` property (Bukkit's `hasOnlineProperties`, which is what holds behind Pumpkin's own
/// Velocity / BungeeCord forwarding, where `online_mode` is usually off but the profile is
/// Mojang's). `resolution_started` whether the pre-login event started a resolution.
#[must_use]
pub fn login_restart(
    is_bedrock: bool,
    resolution_started: bool,
    pre_login_online: bool,
    has_online_properties: bool,
) -> LoginRestart {
    if is_bedrock || !resolution_started || pre_login_online != has_online_properties {
        LoginRestart::Restart
    } else {
        LoginRestart::Keep
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::uuid_utils::name_uuid_from_bytes;

    #[test]
    fn bedrock_hint_matches_pumpkin_bedrock_uuids_only() {
        // `pumpkin-auth/src/jwt/mod.rs:527` `xuid_to_uuid`.
        let bedrock = name_uuid_from_bytes(b"pocket-auth-1-xuid:2535400000000000");
        assert!(looks_like_bedrock(bedrock, "Some_Player"));
        assert!(looks_like_bedrock(bedrock, ".Some_Player"));
        // Offline-mode Java player (and BungeeCord forwarding in offline mode).
        assert!(!looks_like_bedrock(offline_uuid("Steve"), "Steve"));
        // Mojang uuid (version 4).
        let mojang = Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap();
        assert!(!looks_like_bedrock(mojang, "Notch"));
        // Floodgate-style uuid behind a Geyser proxy (version 0) is not a Pumpkin Bedrock player.
        let floodgate = Uuid::parse_str("00000000-0000-0000-0009-01f2a3b4c5d6").unwrap();
        assert!(!looks_like_bedrock(floodgate, ".Bob"));
        // The offline uuid of another name: still flagged (a hint only, the login event decides).
        assert!(looks_like_bedrock(offline_uuid("Alex"), "Steve"));
    }

    #[test]
    fn plain_file_names() {
        assert!(is_plain_file_name("Steve"));
        assert!(is_plain_file_name(".Some_Player"));
        assert!(is_plain_file_name("Some Player"));
        assert!(!is_plain_file_name(""));
        assert!(!is_plain_file_name(".."));
        assert!(!is_plain_file_name("../skins/x"));
        assert!(!is_plain_file_name("a\\b"));
        assert!(!is_plain_file_name("c:x"));
        assert!(!is_plain_file_name("a\0b"));
    }

    #[test]
    fn refresh_plans() {
        assert_eq!(refresh_plan(false, SelfRefresh::Transfer), RefreshPlan::Nothing);
        assert_eq!(refresh_plan(false, SelfRefresh::Notice), RefreshPlan::Nothing);
        assert_eq!(refresh_plan(true, SelfRefresh::Transfer), RefreshPlan::Transfer);
        assert_eq!(refresh_plan(true, SelfRefresh::Notice), RefreshPlan::RoundTrip);
        assert_eq!(refresh_plan(false, SelfRefresh::Respawn), RefreshPlan::Nothing);
        assert_eq!(refresh_plan(true, SelfRefresh::Respawn), RefreshPlan::RoundTripWithSelf);
    }

    #[test]
    fn login_restart_matrix() {
        use LoginRestart::{Keep, Restart};
        // Bedrock: always resolved again (the pre-login event could not know).
        assert_eq!(login_restart(true, true, false, false), Restart);
        assert_eq!(login_restart(true, false, true, false), Restart);
        // Nothing started at pre-login (late load, or skipped by the Bedrock hint).
        assert_eq!(login_restart(false, false, true, true), Restart);
        // Guess right.
        assert_eq!(login_restart(false, true, true, true), Keep);
        assert_eq!(login_restart(false, true, false, false), Keep);
        // Offline-mode server behind a forwarding proxy: the profile is online.
        assert_eq!(login_restart(false, true, false, true), Restart);
        // Online-mode server, profile without textures (third-party auth server).
        assert_eq!(login_restart(false, true, true, false), Restart);
    }
}
