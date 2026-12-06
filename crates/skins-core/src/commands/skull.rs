//! The `minecraft:profile` component of a skull (spec09 §6, feasibility §5).

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use uuid::Uuid;

use crate::uuid_utils::name_uuid_from_bytes;

/// `https://textures.minecraft.net/texture/`.
pub const TEXTURE_BASE: &str = "https://textures.minecraft.net/texture/";

/// The profile id of a skull: `UUID.nameUUIDFromBytes(hash)`.
#[must_use]
pub fn skull_profile_id(hash: &str) -> Uuid {
    name_uuid_from_bytes(hash.as_bytes())
}

/// The unsigned `textures` value of a skull.
#[must_use]
pub fn skull_textures_value(hash: &str) -> String {
    let json = format!("{{\"textures\":{{\"SKIN\":{{\"url\":\"{TEXTURE_BASE}{hash}\"}}}}}}");
    STANDARD.encode(json.as_bytes())
}

fn push_varint(out: &mut Vec<u8>, mut v: u32) {
    loop {
        let byte = u8::try_from(v & 0x7f).unwrap_or(0);
        v >>= 7;
        if v == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

fn push_string(out: &mut Vec<u8>, s: &str) {
    push_varint(out, u32::try_from(s.len()).unwrap_or(u32::MAX));
    out.extend_from_slice(s.as_bytes());
}

/// Network encoding of the `profile` component value for a textured head (no name, id from the
/// hash, one unsigned `textures` property, no skin patch).
#[must_use]
pub fn skull_profile_component(hash: &str) -> Vec<u8> {
    let mut out = vec![0x00]; // partial profile
    out.push(0x00); // no name
    out.push(0x01); // uuid present
    out.extend_from_slice(skull_profile_id(hash).as_bytes());
    push_varint(&mut out, 1); // one property
    push_string(&mut out, "textures");
    push_string(&mut out, &skull_textures_value(hash));
    out.push(0x00); // no signature
    out.extend_from_slice(&[0x00, 0x00, 0x00, 0x00]); // texture / cape / elytra / model
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_bytes_have_the_documented_layout() {
        let b = skull_profile_component("abc");
        assert_eq!(b.first(), Some(&0x00));
        assert_eq!(b.get(1), Some(&0x00));
        assert_eq!(b.get(2), Some(&0x01));
        assert_eq!(b.get(3..19), Some(skull_profile_id("abc").as_bytes().as_slice()));
        assert_eq!(b.get(19), Some(&1));
        assert_eq!(b.get(20), Some(&8));
        assert_eq!(b.get(21..29), Some(b"textures".as_slice()));
        assert!(b.ends_with(&[0x00, 0x00, 0x00, 0x00, 0x00]));
    }

    #[test]
    fn value_is_the_base64_texture_json() {
        let v = skull_textures_value("abc");
        let json = String::from_utf8(STANDARD.decode(v).unwrap_or_default()).unwrap_or_default();
        assert_eq!(json, r#"{"textures":{"SKIN":{"url":"https://textures.minecraft.net/texture/abc"}}}"#);
    }
}
