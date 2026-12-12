//! Hand-encoded clientbound packets for `java-player.send-raw-packet` (plan 07 W1).
//!
//! Only what plugin API v0.2 cannot send typed: a Player Info Update ADD that carries the
//! `textures` property (the WIT record `player-action-add-player` reuses the attribute `property`
//! record and the host does not serialize `c-player-info-update` at all, see
//! `docs/port/research/api-v0.2-migration.md` §7 W1). Protocol 778 (Minecraft 26.4); layout from
//! `pumpkin-protocol/src/java/client/play/player_info_update.rs` at `0.3.0+26.4-26.70`.

use uuid::Uuid;

/// Java protocol version these encoders follow.
pub const PROTOCOL: i32 = 778;
/// `minecraft:player_info_update` (clientbound play) at protocol 778.
pub const PLAYER_INFO_UPDATE_ID: i32 = 72;

/// `PlayerInfoFlags` bits.
pub const ADD_PLAYER: u8 = 0x01;
pub const UPDATE_GAME_MODE: u8 = 0x04;
pub const UPDATE_LISTED: u8 = 0x08;
pub const UPDATE_LATENCY: u8 = 0x10;
pub const UPDATE_LIST_PRIORITY: u8 = 0x40;
pub const UPDATE_HAT: u8 = 0x80;

/// The actions of the server's own join ADD (`pumpkin-core/src/world/mod.rs:4191-4210`).
pub const ADD_ACTIONS: u8 =
    ADD_PLAYER | UPDATE_GAME_MODE | UPDATE_LISTED | UPDATE_LATENCY | UPDATE_LIST_PRIORITY | UPDATE_HAT;

fn var_int(out: &mut Vec<u8>, value: i32) {
    // Two's complement as u32, 7 bits per byte, low group first.
    let mut v = u32::from_ne_bytes(value.to_ne_bytes());
    loop {
        let byte = (v & 0x7F) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

fn string(out: &mut Vec<u8>, s: &str) -> Result<(), String> {
    let len = i32::try_from(s.len()).map_err(|_| "string too long".to_string())?;
    var_int(out, len);
    out.extend_from_slice(s.as_bytes());
    Ok(())
}

/// One player's ADD entry: name, the `textures` property, game mode, listed, latency 0,
/// list order 0, hat shown, exactly as the server's own join ADD.
///
/// # Errors
/// A string longer than `i32::MAX` bytes.
pub fn player_info_add(
    uuid: Uuid,
    name: &str,
    textures: Option<(&str, Option<&str>)>,
    game_mode: i32,
) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(64 + textures.map_or(0, |(v, s)| v.len() + s.map_or(0, str::len)));
    out.push(ADD_ACTIONS);
    var_int(&mut out, 1);
    out.extend_from_slice(uuid.as_bytes());
    // ADD_PLAYER
    string(&mut out, name)?;
    match textures {
        Some((value, signature)) => {
            var_int(&mut out, 1);
            string(&mut out, "textures")?;
            string(&mut out, value)?;
            match signature {
                Some(sig) => {
                    out.push(1);
                    string(&mut out, sig)?;
                }
                None => out.push(0),
            }
        }
        None => var_int(&mut out, 0),
    }
    // UPDATE_GAME_MODE, UPDATE_LISTED, UPDATE_LATENCY, UPDATE_LIST_PRIORITY, UPDATE_HAT
    var_int(&mut out, game_mode);
    out.push(1);
    var_int(&mut out, 0);
    var_int(&mut out, 0);
    out.push(1);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const UUID: Uuid = Uuid::from_bytes([
        0x00, 0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xAA, 0xBB, 0xCC, 0xDD, 0xEE, 0xFF,
    ]);

    fn head() -> Vec<u8> {
        let mut v = vec![0xDD, 0x01];
        v.extend_from_slice(UUID.as_bytes());
        v
    }

    #[test]
    fn actions_are_the_join_add_flags() {
        assert_eq!(ADD_ACTIONS, 0xDD);
    }

    #[test]
    fn var_int_matches_the_protocol_examples() {
        let cases: [(i32, &[u8]); 7] = [
            (0, &[0x00]),
            (1, &[0x01]),
            (127, &[0x7F]),
            (128, &[0x80, 0x01]),
            (25_565, &[0xDD, 0xC7, 0x01]),
            (i32::MAX, &[0xFF, 0xFF, 0xFF, 0xFF, 0x07]),
            (-1, &[0xFF, 0xFF, 0xFF, 0xFF, 0x0F]),
        ];
        for (value, bytes) in cases {
            let mut out = Vec::new();
            var_int(&mut out, value);
            assert_eq!(out, bytes, "{value}");
        }
    }

    #[test]
    fn add_with_signed_textures() {
        let got = player_info_add(UUID, "Ab", Some(("vv", Some("s"))), 1).expect("encode");
        let mut want = head();
        want.extend_from_slice(&[2, b'A', b'b']); // name
        want.push(1); // one property
        want.extend_from_slice(&[8]);
        want.extend_from_slice(b"textures");
        want.extend_from_slice(&[2, b'v', b'v', 1, 1, b's']); // value, signature present
        want.extend_from_slice(&[1, 1, 0, 0, 1]); // creative, listed, latency, order, hat
        assert_eq!(got, want);
    }

    #[test]
    fn add_with_unsigned_textures() {
        let got = player_info_add(UUID, "x", Some(("v", None)), 3).expect("encode");
        let mut want = head();
        want.extend_from_slice(&[1, b'x', 1, 8]);
        want.extend_from_slice(b"textures");
        want.extend_from_slice(&[1, b'v', 0]);
        want.extend_from_slice(&[3, 1, 0, 0, 1]);
        assert_eq!(got, want);
    }

    #[test]
    fn add_without_textures() {
        let got = player_info_add(UUID, "x", None, 0).expect("encode");
        let mut want = head();
        want.extend_from_slice(&[1, b'x', 0, 0, 1, 0, 0, 1]);
        assert_eq!(got, want);
    }

    #[test]
    fn long_value_uses_a_two_byte_length() {
        let value = "a".repeat(300);
        let got = player_info_add(UUID, "x", Some((&value, None)), 0).expect("encode");
        let at = head().len() + 2 + 1 + 9; // name, property count, "textures"
        assert_eq!(&got[at..at + 2], &[0xAC, 0x02]);
        assert_eq!(got.len(), at + 2 + 300 + 1 + 5);
    }
}
