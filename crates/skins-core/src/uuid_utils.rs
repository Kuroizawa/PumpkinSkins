//! UUID parsing (including Java's lenient `UUID.fromString`), formatting, and MD5 v3 name UUIDs
//! (spec03 §3.3, spec05 §5.3).

use md5::{Digest as _, Md5};
use uuid::Uuid;

/// Parse a dashed UUID using Java's lenient `UUID.fromString` rules (`UUIDUtils.parseUniqueIdNullable`).
///
/// Accepts:
/// - total length <= 36 characters;
/// - exactly 5 `-`-separated non-empty hex groups (`p0-p1-p2-p3-p4`), case-insensitive;
/// - group value bounds: `p0 <= 0xFFFF_FFFF`, `p1 <= 0xFFFF`, `p2 <= 0xFFFF`,
///   `p3 <= 0xFFFF`, `p4 <= 0xFFFF_FFFF_FFFF`.
///
/// Example: `"1-2-3-4-5"` parses to `00000001-0002-0003-0004-000000000005`.
#[must_use]
pub fn parse_unique_id_nullable(input: &str) -> Option<Uuid> {
    if input.len() > 36 {
        return None;
    }
    let mut parts = input.split('-');
    let p0 = parts.next()?;
    let p1 = parts.next()?;
    let p2 = parts.next()?;
    let p3 = parts.next()?;
    let p4 = parts.next()?;
    if parts.next().is_some() {
        return None;
    }

    let v0 = parse_hex_u64(p0, 0xFFFF_FFFF)?;
    let v1 = parse_hex_u64(p1, 0xFFFF)?;
    let v2 = parse_hex_u64(p2, 0xFFFF)?;
    let v3 = parse_hex_u64(p3, 0xFFFF)?;
    let v4 = parse_hex_u64(p4, 0xFFFF_FFFF_FFFF)?;

    let msb = (v0 << 32) | (v1 << 16) | v2;
    let lsb = (v3 << 48) | v4;
    Some(Uuid::from_u64_pair(msb, lsb))
}

fn parse_hex_u64(s: &str, max_value: u64) -> Option<u64> {
    if s.is_empty() || !s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let val = u64::from_str_radix(s, 16).ok()?;
    if val > max_value {
        return None;
    }
    Some(val)
}

/// Convert a 32-hex-character undashed UUID string into a [`Uuid`] (`UUIDUtils.convertToDashed`).
#[must_use]
pub fn convert_to_dashed(no_dashes: &str) -> Option<Uuid> {
    if no_dashes.len() != 32 || !no_dashes.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let val = u128::from_str_radix(no_dashes, 16).ok()?;
    Some(Uuid::from_u128(val))
}

/// Try parsing either a (possibly lenient) dashed UUID or a 32-hex undashed UUID
/// (`UUIDUtils.tryParseUniqueId`).
#[must_use]
pub fn try_parse_unique_id(input: &str) -> Option<Uuid> {
    if let Some(uuid) = parse_unique_id_nullable(input) {
        return Some(uuid);
    }
    if input.len() == 32 {
        return convert_to_dashed(input);
    }
    None
}

/// Format a UUID in canonical lower-case dashed form (`xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx`).
#[must_use]
pub fn format_dashed(uuid: Uuid) -> String {
    uuid.hyphenated().to_string()
}

/// Format a UUID in lower-case undashed 32-hex form (`UUIDUtils.convertToNoDashes`).
#[must_use]
pub fn convert_to_no_dashes(uuid: Uuid) -> String {
    uuid.simple().to_string()
}

/// Compute a version-3 MD5 name UUID from arbitrary bytes (`java.util.UUID.nameUUIDFromBytes`).
///
/// Used for offline-mode player UUIDs and deterministic skull/head profile UUIDs.
#[must_use]
pub fn name_uuid_from_bytes(bytes: &[u8]) -> Uuid {
    let mut digest: [u8; 16] = Md5::digest(bytes).into();
    // Version 3 (MD5)
    digest[6] = (digest[6] & 0x0F) | 0x30;
    // IETF RFC 4122 variant
    digest[8] = (digest[8] & 0x3F) | 0x80;
    Uuid::from_bytes(digest)
}

/// Compute the Minecraft offline-mode UUID for a player name (`OfflinePlayer:<name>`).
#[must_use]
pub fn offline_uuid(player_name: &str) -> Uuid {
    let input = format!("OfflinePlayer:{player_name}");
    name_uuid_from_bytes(input.as_bytes())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    const TEST_UUID_STR: &str = "069a79f4-44e9-4726-a5be-fca90e38aaf5";
    const TEST_UUID_NODASH: &str = "069a79f444e94726a5befca90e38aaf5";

    fn test_uuid() -> Uuid {
        Uuid::parse_str(TEST_UUID_STR).unwrap()
    }

    // --- Ported UUIDUtilsTest ---

    #[test]
    fn try_parse_unique_id_dashed() {
        assert_eq!(try_parse_unique_id(TEST_UUID_STR), Some(test_uuid()));
        assert_eq!(
            try_parse_unique_id("069A79F4-44E9-4726-A5BE-FCA90E38AAF5"),
            Some(test_uuid())
        );
    }

    #[test]
    fn try_parse_unique_id_no_dashes() {
        assert_eq!(try_parse_unique_id(TEST_UUID_NODASH), Some(test_uuid()));
        assert_eq!(
            try_parse_unique_id("069A79F444E94726A5BEFCA90E38AAF5"),
            Some(test_uuid())
        );
    }

    #[test]
    fn try_parse_unique_id_lenient_java_form() {
        let parsed = try_parse_unique_id("1-2-3-4-5").unwrap();
        assert_eq!(
            format_dashed(parsed),
            "00000001-0002-0003-0004-000000000005"
        );
        let parsed2 = try_parse_unique_id("1-1-1-1-1").unwrap();
        assert_eq!(
            format_dashed(parsed2),
            "00000001-0001-0001-0001-000000000001"
        );
    }

    #[test]
    fn try_parse_unique_id_invalid() {
        assert!(try_parse_unique_id("not-a-uuid").is_none());
        assert!(try_parse_unique_id("").is_none());
        assert!(try_parse_unique_id("zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz").is_none());
        assert!(try_parse_unique_id("1-2-3-4").is_none());
        assert!(try_parse_unique_id("1-2-3-4-5-6").is_none());
        assert!(try_parse_unique_id("1-2-3-4-").is_none());
        // Over 36 chars rejected
        assert!(
            try_parse_unique_id("0069a79f4-44e9-4726-a5be-fca90e38aaf5").is_none()
        );
    }

    #[test]
    fn parse_unique_id_nullable_cases() {
        assert_eq!(parse_unique_id_nullable(TEST_UUID_STR), Some(test_uuid()));
        assert_eq!(parse_unique_id_nullable("not-a-uuid"), None);
        assert_eq!(parse_unique_id_nullable(TEST_UUID_NODASH), None);
    }

    #[test]
    fn convert_to_dashed_and_no_dashes_round_trip() {
        assert_eq!(convert_to_dashed(TEST_UUID_NODASH), Some(test_uuid()));
        assert_eq!(convert_to_no_dashes(test_uuid()), TEST_UUID_NODASH);
        assert_eq!(format_dashed(test_uuid()), TEST_UUID_STR);
    }

    #[test]
    fn offline_uuid_and_name_uuid_from_bytes() {
        // Known Minecraft offline UUID for "Notch" = UUID.nameUUIDFromBytes("OfflinePlayer:Notch")
        let notch_offline = offline_uuid("Notch");
        assert_eq!(
            format_dashed(notch_offline),
            "b50ad385-829d-3141-a216-7e7d7539ba7f"
        );
        assert_eq!(notch_offline.get_version_num(), 3);

        // Deterministic head UUID from arbitrary bytes
        let h1 = name_uuid_from_bytes(b"https://textures.minecraft.net/texture/abc");
        let h2 = name_uuid_from_bytes(b"https://textures.minecraft.net/texture/abc");
        assert_eq!(h1, h2);
        assert_eq!(h1.get_version_num(), 3);
    }
}
