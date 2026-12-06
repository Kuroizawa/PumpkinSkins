//! Java `DataOutput` / `DataInput` binary codec helpers (big-endian primitives + modified UTF-8)
//! for proxy ↔ backend plugin messages (`sr:messagechannel`, spec05 §4).

use std::fmt;

use uuid::Uuid;

use crate::model::{SkinIdentifier, SkinProperty, SkinType, SkinVariant};

/// Maximum encoded byte length allowed by Java `DataOutput.writeUTF`.
pub const MAX_MODIFIED_UTF8_BYTES: usize = 65_535;

/// Errors produced by [`DataWriter`] / [`DataReader`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CodecError {
    /// Input buffer ended before the requested primitive could be read.
    UnexpectedEof,
    /// Encoded modified UTF-8 string exceeded 65535 bytes (`UTFDataFormatException`).
    UtfTooLong(usize),
    /// Malformed modified UTF-8 byte sequence (`UTFDataFormatException`).
    InvalidModifiedUtf8(&'static str),
    /// Negative length prefix read for a list/map.
    NegativeLength(i32),
}

impl fmt::Display for CodecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedEof => write!(f, "unexpected end of input buffer"),
            Self::UtfTooLong(len) => write!(
                f,
                "encoded modified UTF-8 string too long: {len} bytes (max {MAX_MODIFIED_UTF8_BYTES})"
            ),
            Self::InvalidModifiedUtf8(msg) => write!(f, "invalid modified UTF-8: {msg}"),
            Self::NegativeLength(n) => write!(f, "negative collection length: {n}"),
        }
    }
}

impl std::error::Error for CodecError {}

/// Big-endian Java `DataOutput` writer (`SROutputWriter`).
#[derive(Debug, Clone, Default)]
pub struct DataWriter {
    buf: Vec<u8>,
}

impl DataWriter {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    #[must_use]
    pub fn into_bytes(self) -> Vec<u8> {
        self.buf
    }

    #[must_use]
    pub fn as_bytes(&self) -> &[u8] {
        &self.buf
    }

    pub fn write_u8(&mut self, value: u8) {
        self.buf.push(value);
    }

    pub fn write_bool(&mut self, value: bool) {
        self.buf.push(u8::from(value));
    }

    pub fn write_i16(&mut self, value: i16) {
        self.buf.extend_from_slice(&value.to_be_bytes());
    }

    pub fn write_u16(&mut self, value: u16) {
        self.buf.extend_from_slice(&value.to_be_bytes());
    }

    pub fn write_i32(&mut self, value: i32) {
        self.buf.extend_from_slice(&value.to_be_bytes());
    }

    pub fn write_i64(&mut self, value: i64) {
        self.buf.extend_from_slice(&value.to_be_bytes());
    }

    pub fn write_uuid(&mut self, uuid: Uuid) {
        let (msb, lsb) = uuid.as_u64_pair();
        self.buf.extend_from_slice(&msb.to_be_bytes());
        self.buf.extend_from_slice(&lsb.to_be_bytes());
    }

    /// Encode a string using Java's `DataOutput.writeUTF` (u16 BE length + modified UTF-8).
    ///
    /// - `U+0001..=U+007F` → 1 byte
    /// - `U+0000` and `U+0080..=U+07FF` → 2 bytes (`U+0000` becomes `0xC0 0x80`)
    /// - `U+0800..=U+FFFF` → 3 bytes
    /// - Supplementary codepoints (`U+10000..=U+10FFFF`) → UTF-16 surrogate pair encoded as two
    ///   3-byte sequences (6 bytes total).
    pub fn write_utf(&mut self, s: &str) -> Result<(), CodecError> {
        let mut encoded = Vec::with_capacity(s.len());
        for code_unit in s.encode_utf16() {
            if (0x0001..=0x007F).contains(&code_unit) {
                encoded.push(u8::try_from(code_unit).unwrap_or(0));
            } else if code_unit <= 0x07FF {
                let b0 = 0xC0u8 | u8::try_from((code_unit >> 6) & 0x1F).unwrap_or(0);
                let b1 = 0x80u8 | u8::try_from(code_unit & 0x3F).unwrap_or(0);
                encoded.push(b0);
                encoded.push(b1);
            } else {
                let b0 = 0xE0u8 | u8::try_from((code_unit >> 12) & 0x0F).unwrap_or(0);
                let b1 = 0x80u8 | u8::try_from((code_unit >> 6) & 0x3F).unwrap_or(0);
                let b2 = 0x80u8 | u8::try_from(code_unit & 0x3F).unwrap_or(0);
                encoded.push(b0);
                encoded.push(b1);
                encoded.push(b2);
            }
        }

        let len = u16::try_from(encoded.len())
            .map_err(|_| CodecError::UtfTooLong(encoded.len()))?;
        self.write_u16(len);
        self.buf.extend_from_slice(&encoded);
        Ok(())
    }

    pub fn write_skin_property(&mut self, prop: &SkinProperty) -> Result<(), CodecError> {
        self.write_utf(&prop.value)?;
        self.write_utf(&prop.signature)
    }

    pub fn write_skin_variant(&mut self, variant: SkinVariant) -> Result<(), CodecError> {
        self.write_utf(variant.as_lower())
    }

    pub fn write_skin_type(&mut self, skin_type: SkinType) -> Result<(), CodecError> {
        self.write_utf(skin_type.as_lower())
    }

    pub fn write_skin_identifier(&mut self, id: &SkinIdentifier) -> Result<(), CodecError> {
        self.write_utf(&id.identifier)?;
        self.write_optional(id.skin_variant.as_ref(), |w, &v| w.write_skin_variant(v))?;
        self.write_skin_type(id.skin_type)
    }

    pub fn write_optional<T>(
        &mut self,
        opt: Option<&T>,
        f: impl FnOnce(&mut Self, &T) -> Result<(), CodecError>,
    ) -> Result<(), CodecError> {
        match opt {
            Some(v) => {
                self.write_bool(true);
                f(self, v)
            }
            None => {
                self.write_bool(false);
                Ok(())
            }
        }
    }

    pub fn write_list<T>(
        &mut self,
        items: &[T],
        mut f: impl FnMut(&mut Self, &T) -> Result<(), CodecError>,
    ) -> Result<(), CodecError> {
        let len = i32::try_from(items.len()).unwrap_or(i32::MAX);
        self.write_i32(len);
        for item in items {
            f(self, item)?;
        }
        Ok(())
    }
}

/// Big-endian Java `DataInput` reader (`SRInputReader`).
#[derive(Debug, Clone)]
pub struct DataReader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> DataReader<'a> {
    #[must_use]
    pub const fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    #[must_use]
    pub fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    fn read_slice(&mut self, len: usize) -> Result<&'a [u8], CodecError> {
        let end = self.pos.checked_add(len).ok_or(CodecError::UnexpectedEof)?;
        let slice = self.buf.get(self.pos..end).ok_or(CodecError::UnexpectedEof)?;
        self.pos = end;
        Ok(slice)
    }

    pub fn read_u8(&mut self) -> Result<u8, CodecError> {
        let s = self.read_slice(1)?;
        s.first().copied().ok_or(CodecError::UnexpectedEof)
    }

    /// Reads 1 byte; any non-zero value is `true` (matching Java `DataInput.readBoolean`).
    pub fn read_bool(&mut self) -> Result<bool, CodecError> {
        Ok(self.read_u8()? != 0)
    }

    pub fn read_i16(&mut self) -> Result<i16, CodecError> {
        let arr: [u8; 2] = self
            .read_slice(2)?
            .try_into()
            .map_err(|_| CodecError::UnexpectedEof)?;
        Ok(i16::from_be_bytes(arr))
    }

    pub fn read_u16(&mut self) -> Result<u16, CodecError> {
        let arr: [u8; 2] = self
            .read_slice(2)?
            .try_into()
            .map_err(|_| CodecError::UnexpectedEof)?;
        Ok(u16::from_be_bytes(arr))
    }

    pub fn read_i32(&mut self) -> Result<i32, CodecError> {
        let arr: [u8; 4] = self
            .read_slice(4)?
            .try_into()
            .map_err(|_| CodecError::UnexpectedEof)?;
        Ok(i32::from_be_bytes(arr))
    }

    pub fn read_i64(&mut self) -> Result<i64, CodecError> {
        let arr: [u8; 8] = self
            .read_slice(8)?
            .try_into()
            .map_err(|_| CodecError::UnexpectedEof)?;
        Ok(i64::from_be_bytes(arr))
    }

    pub fn read_uuid(&mut self) -> Result<Uuid, CodecError> {
        let msb = self.read_i64()?.cast_unsigned();
        let lsb = self.read_i64()?.cast_unsigned();
        Ok(Uuid::from_u64_pair(msb, lsb))
    }

    /// Decode a string using Java's `DataInput.readUTF` (u16 BE length + modified UTF-8).
    pub fn read_utf(&mut self) -> Result<String, CodecError> {
        let utflen = usize::from(self.read_u16()?);
        let bytes = self.read_slice(utflen)?;
        decode_modified_utf8(bytes)
    }

    pub fn read_skin_property(&mut self) -> Result<SkinProperty, CodecError> {
        let value = self.read_utf()?;
        let signature = self.read_utf()?;
        Ok(SkinProperty::of(value, signature))
    }

    /// Unknown variant string defaults to [`SkinVariant::Classic`] (spec05 §4.2).
    pub fn read_skin_variant(&mut self) -> Result<SkinVariant, CodecError> {
        let s = self.read_utf()?;
        Ok(SkinVariant::parse(&s).unwrap_or(SkinVariant::Classic))
    }

    /// Unknown skin type string defaults to [`SkinType::Custom`] (spec05 §4.2).
    pub fn read_skin_type(&mut self) -> Result<SkinType, CodecError> {
        let s = self.read_utf()?;
        Ok(SkinType::parse(&s).unwrap_or(SkinType::Custom))
    }

    pub fn read_skin_identifier(&mut self) -> Result<SkinIdentifier, CodecError> {
        let identifier = self.read_utf()?;
        let skin_variant = self.read_optional(Self::read_skin_variant)?;
        let skin_type = self.read_skin_type()?;
        Ok(SkinIdentifier::of(identifier, skin_variant, skin_type))
    }

    pub fn read_optional<T>(
        &mut self,
        f: impl FnOnce(&mut Self) -> Result<T, CodecError>,
    ) -> Result<Option<T>, CodecError> {
        if self.read_bool()? {
            Ok(Some(f(self)?))
        } else {
            Ok(None)
        }
    }

    pub fn read_list<T>(
        &mut self,
        mut f: impl FnMut(&mut Self) -> Result<T, CodecError>,
    ) -> Result<Vec<T>, CodecError> {
        let count = self.read_i32()?;
        let count_usize = usize::try_from(count).map_err(|_| CodecError::NegativeLength(count))?;
        let mut items = Vec::with_capacity(count_usize.min(1024));
        for _ in 0..count_usize {
            items.push(f(self)?);
        }
        Ok(items)
    }
}

fn decode_modified_utf8(bytes: &[u8]) -> Result<String, CodecError> {
    let mut utf16 = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    while let Some(&b0) = bytes.get(i) {
        match b0 >> 4 {
            0..=7 => {
                // 0xxxxxxx (1-byte ASCII; note raw 0x00 is rejected by strict Java readUTF? Actually Java accepts 0x00 in readUTF fast loop, wait: in modified UTF-8 0x00..0x7F is single byte)
                utf16.push(u16::from(b0));
                i += 1;
            }
            12 | 13 => {
                // 110xxxxx 10xxxxxx
                let b1 = *bytes
                    .get(i + 1)
                    .ok_or(CodecError::InvalidModifiedUtf8("truncated 2-byte sequence"))?;
                if (b1 & 0xC0) != 0x80 {
                    return Err(CodecError::InvalidModifiedUtf8(
                        "invalid continuation byte in 2-byte sequence",
                    ));
                }
                let cu = (u16::from(b0 & 0x1F) << 6) | u16::from(b1 & 0x3F);
                utf16.push(cu);
                i += 2;
            }
            14 => {
                // 1110xxxx 10xxxxxx 10xxxxxx
                let b1 = *bytes
                    .get(i + 1)
                    .ok_or(CodecError::InvalidModifiedUtf8("truncated 3-byte sequence"))?;
                let b2 = *bytes
                    .get(i + 2)
                    .ok_or(CodecError::InvalidModifiedUtf8("truncated 3-byte sequence"))?;
                if (b1 & 0xC0) != 0x80 || (b2 & 0xC0) != 0x80 {
                    return Err(CodecError::InvalidModifiedUtf8(
                        "invalid continuation byte in 3-byte sequence",
                    ));
                }
                let cu = (u16::from(b0 & 0x0F) << 12)
                    | (u16::from(b1 & 0x3F) << 6)
                    | u16::from(b2 & 0x3F);
                utf16.push(cu);
                i += 3;
            }
            _ => {
                // 10xxxxxx (unexpected continuation) or 1111xxxx (4-byte UTF-8 forbidden in modified UTF-8)
                return Err(CodecError::InvalidModifiedUtf8(
                    "invalid lead byte in modified UTF-8",
                ));
            }
        }
    }
    String::from_utf16(&utf16)
        .map_err(|_| CodecError::InvalidModifiedUtf8("unpaired UTF-16 surrogate"))
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn primitives_round_trip() {
        let mut w = DataWriter::new();
        w.write_bool(true);
        w.write_bool(false);
        w.write_i16(-12_345);
        w.write_u16(60_000);
        w.write_i32(0);
        w.write_i32(42);
        w.write_i32(-1);
        w.write_i32(i32::MAX);
        w.write_i64(i64::MIN);
        let uuid = Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap();
        w.write_uuid(uuid);

        let bytes = w.into_bytes();
        let mut r = DataReader::new(&bytes);
        assert!(r.read_bool().unwrap());
        assert!(!r.read_bool().unwrap());
        assert_eq!(r.read_i16().unwrap(), -12_345);
        assert_eq!(r.read_u16().unwrap(), 60_000);
        assert_eq!(r.read_i32().unwrap(), 0);
        assert_eq!(r.read_i32().unwrap(), 42);
        assert_eq!(r.read_i32().unwrap(), -1);
        assert_eq!(r.read_i32().unwrap(), i32::MAX);
        assert_eq!(r.read_i64().unwrap(), i64::MIN);
        assert_eq!(r.read_uuid().unwrap(), uuid);
        assert_eq!(r.remaining(), 0);
    }

    #[test]
    fn modified_utf8_nul_and_supplementary() {
        // NUL encodes as 0xC0 0x80 (2 bytes)
        let mut w = DataWriter::new();
        w.write_utf("a\0b").unwrap();
        let bytes = w.into_bytes();
        assert_eq!(bytes, vec![0x00, 0x04, b'a', 0xC0, 0x80, b'b']);
        let mut r = DataReader::new(&bytes);
        assert_eq!(r.read_utf().unwrap(), "a\0b");

        // Supplementary emoji U+1F600 (😀) encodes as UTF-16 surrogate pair D83D DE00 -> 6 bytes
        let mut w = DataWriter::new();
        w.write_utf("😀").unwrap();
        let bytes = w.into_bytes();
        assert_eq!(
            bytes,
            vec![0x00, 0x06, 0xED, 0xA0, 0xBD, 0xED, 0xB8, 0x80]
        );
        let mut r = DataReader::new(&bytes);
        assert_eq!(r.read_utf().unwrap(), "😀");

        // Regular unicode from NetworkCodecTest
        let mut w = DataWriter::new();
        w.write_utf("unicode: \u{00e9}\u{00e0}\u{00fc}").unwrap();
        let bytes = w.into_bytes();
        let mut r = DataReader::new(&bytes);
        assert_eq!(r.read_utf().unwrap(), "unicode: \u{00e9}\u{00e0}\u{00fc}");
    }

    #[test]
    fn modified_utf8_65535_byte_limit() {
        let exact = "a".repeat(MAX_MODIFIED_UTF8_BYTES);
        let mut w = DataWriter::new();
        w.write_utf(&exact).unwrap();
        let bytes = w.into_bytes();
        let mut r = DataReader::new(&bytes);
        assert_eq!(r.read_utf().unwrap(), exact);

        let too_long = "a".repeat(MAX_MODIFIED_UTF8_BYTES + 1);
        let mut w2 = DataWriter::new();
        assert_eq!(
            w2.write_utf(&too_long),
            Err(CodecError::UtfTooLong(MAX_MODIFIED_UTF8_BYTES + 1))
        );

        // 4-byte standard UTF-8 is rejected as invalid modified UTF-8
        let bad = [0x00u8, 0x04, 0xF0, 0x9F, 0x98, 0x80];
        let mut r_bad = DataReader::new(&bad);
        assert!(matches!(
            r_bad.read_utf(),
            Err(CodecError::InvalidModifiedUtf8(_))
        ));
    }

    #[test]
    fn spec05_concrete_skin_update_v3_bytes() {
        // From spec05 §4.5: skinUpdateV3 value="abc", signature="sig", no ack
        let mut w = DataWriter::new();
        w.write_utf("skinUpdateV3").unwrap();
        w.write_skin_property(&SkinProperty::of("abc", "sig"))
            .unwrap();
        w.write_bool(false);

        let expected: Vec<u8> = vec![
            0x00, 0x0C, b's', b'k', b'i', b'n', b'U', b'p', b'd', b'a', b't', b'e', b'V', b'3',
            0x00, 0x03, b'a', b'b', b'c', 0x00, 0x03, b's', b'i', b'g', 0x00,
        ];
        assert_eq!(w.as_bytes(), expected.as_slice());
    }

    // --- Ported NetworkCodecTest skin types ---

    #[test]
    fn skin_property_and_identifier_round_trips() {
        let uuid = Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap();
        let ids = vec![
            SkinIdentifier::of_custom("myskin"),
            SkinIdentifier::of_player(uuid),
            SkinIdentifier::of_url("https://example.com/skin.png", Some(SkinVariant::Slim)),
            SkinIdentifier::of_url("https://example.com/skin.png", None),
        ];

        let mut w = DataWriter::new();
        w.write_list(&ids, DataWriter::write_skin_identifier)
            .unwrap();
        let bytes = w.into_bytes();

        let mut r = DataReader::new(&bytes);
        let decoded = r.read_list(DataReader::read_skin_identifier).unwrap();
        assert_eq!(decoded, ids);
    }

    #[test]
    fn unknown_variant_and_type_fall_back_to_defaults() {
        let mut w = DataWriter::new();
        w.write_utf("unknown_variant").unwrap();
        w.write_utf("unknown_type").unwrap();
        let bytes = w.into_bytes();

        let mut r = DataReader::new(&bytes);
        assert_eq!(r.read_skin_variant().unwrap(), SkinVariant::Classic);
        assert_eq!(r.read_skin_type().unwrap(), SkinType::Custom);
    }
}
