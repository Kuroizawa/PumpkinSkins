//! Proxy mode (plan 06 D2, spec05 §2.5 / §4, spec09 §4): the messages of the `sr:messagechannel`
//! plugin channel between a SkinsRestorer proxy and a backend server, the detection of proxy
//! mode and its verbatim log lines. Pure: decoding, encoding and decisions; the plugin sends and
//! receives the bytes.
//!
//! Wire format: Java `DataOutput` (see [`crate::codec`]); an envelope is the channel type id
//! (`writeUTF`) followed by the payload. `openGUI` carries a gzip-compressed [`SRInventory`].

use std::collections::BTreeMap;

use uuid::Uuid;

use crate::codec::{CodecError, DataReader, DataWriter};
use crate::config::ProxyMode;
use crate::gui::{
    ClickEventAction, ClickEventType, GuiActionPayload, GuiItem, MaterialType, SRInventory,
};
use crate::model::{ComponentString, SkinProperty};
use crate::storage::PageType;

/// `SRHelpers.MESSAGE_CHANNEL`.
pub const MESSAGE_CHANNEL: &str = "sr:messagechannel";

/// Largest plugin message accepted from the proxy (a full GUI is a few KiB compressed).
pub const MAX_MESSAGE_BYTES: usize = 256 * 1024;
/// Largest inflated `openGUI` payload.
pub const MAX_INFLATED_BYTES: usize = 1024 * 1024;
/// Most items of one GUI (a 6-row chest).
const MAX_ITEMS: usize = 54;

/// The proxy's ack request of a `skinUpdateV3`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ack {
    pub id: Uuid,
    pub proxy_version: String,
}

/// A message from the proxy (`SRServerPluginMessage`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerMessage {
    OpenGui(SRInventory),
    SkinUpdateV2(SkinProperty),
    SkinUpdateV3 { property: SkinProperty, ack: Option<Ack> },
    GiveSkull { display_name: ComponentString, texture_hash: String },
    /// `unknown` and every unrecognised id.
    Unknown,
}

fn err(e: CodecError) -> String {
    e.to_string()
}

/// Decode one proxy -> backend message.
pub fn decode_server_message(bytes: &[u8]) -> Result<ServerMessage, String> {
    if bytes.len() > MAX_MESSAGE_BYTES {
        return Err(format!("message of {} bytes exceeds {MAX_MESSAGE_BYTES}", bytes.len()));
    }
    let mut r = DataReader::new(bytes);
    let kind = r.read_utf().map_err(err)?;
    match kind.as_str() {
        "openGUI" => {
            let rest = bytes.get(bytes.len() - r.remaining()..).unwrap_or_default();
            let inflated = gunzip(rest)?;
            Ok(ServerMessage::OpenGui(decode_inventory(&inflated)?))
        }
        "SkinUpdateV2" => Ok(ServerMessage::SkinUpdateV2(r.read_skin_property().map_err(err)?)),
        "skinUpdateV3" => {
            let property = r.read_skin_property().map_err(err)?;
            let ack = r
                .read_optional(|r| {
                    let id = r.read_uuid()?;
                    let proxy_version = r.read_utf()?;
                    Ok(Ack { id, proxy_version })
                })
                .map_err(err)?;
            Ok(ServerMessage::SkinUpdateV3 { property, ack })
        }
        "giveSkull" => {
            let display_name = ComponentString::new(r.read_utf().map_err(err)?);
            let texture_hash = r.read_utf().map_err(err)?;
            Ok(ServerMessage::GiveSkull { display_name, texture_hash })
        }
        _ => Ok(ServerMessage::Unknown),
    }
}

/// `ack`: uuid, server version (the reply to a `skinUpdateV3` with an ack payload).
pub fn encode_ack(id: Uuid, server_version: &str) -> Result<Vec<u8>, String> {
    let mut w = DataWriter::new();
    w.write_utf("ack").map_err(err)?;
    w.write_uuid(id);
    w.write_utf(server_version).map_err(err)?;
    Ok(w.into_bytes())
}

fn write_action(w: &mut DataWriter, a: &GuiActionPayload) -> Result<(), CodecError> {
    match a {
        GuiActionPayload::OpenPage { page, page_type } => {
            w.write_utf("openPage")?;
            w.write_i32(*page);
            w.write_utf(page_type.wire_id())
        }
        GuiActionPayload::ClearSkin => w.write_utf("clearSkin"),
        GuiActionPayload::SetSkin(id) => {
            w.write_utf("setSkin")?;
            w.write_skin_identifier(id)
        }
        GuiActionPayload::AddFavourite(id) => {
            w.write_utf("addFavourite")?;
            w.write_skin_identifier(id)
        }
        GuiActionPayload::RemoveFavourite(id) => {
            w.write_utf("removeFavourite")?;
            w.write_skin_identifier(id)
        }
        GuiActionPayload::Unknown => w.write_utf("unknownAction"),
    }
}

fn read_action(r: &mut DataReader<'_>) -> Result<GuiActionPayload, CodecError> {
    let kind = r.read_utf()?;
    Ok(match kind.as_str() {
        "openPage" => {
            let page = r.read_i32()?;
            let page_type = PageType::from_wire_id(&r.read_utf()?);
            GuiActionPayload::OpenPage { page, page_type }
        }
        "clearSkin" => GuiActionPayload::ClearSkin,
        "setSkin" => GuiActionPayload::SetSkin(r.read_skin_identifier()?),
        "addFavourite" => GuiActionPayload::AddFavourite(r.read_skin_identifier()?),
        "removeFavourite" => GuiActionPayload::RemoveFavourite(r.read_skin_identifier()?),
        _ => GuiActionPayload::Unknown,
    })
}

/// `guiActionList`: the actions of a click, sent to the proxy.
pub fn encode_gui_action_list(actions: &[GuiActionPayload]) -> Result<Vec<u8>, String> {
    let mut w = DataWriter::new();
    w.write_utf("guiActionList").map_err(err)?;
    w.write_list(actions, write_action).map_err(err)?;
    Ok(w.into_bytes())
}

/// Decode a `guiActionList` (used by tests and tools that play the proxy).
pub fn decode_gui_action_list(bytes: &[u8]) -> Result<Vec<GuiActionPayload>, String> {
    let mut r = DataReader::new(bytes);
    let kind = r.read_utf().map_err(err)?;
    if kind != "guiActionList" {
        return Err(format!("not a guiActionList: {kind}"));
    }
    r.read_list(read_action).map_err(err)
}

fn read_item(r: &mut DataReader<'_>) -> Result<GuiItem, CodecError> {
    let material = MaterialType::from_wire_id(&r.read_utf()?);
    let display_name = ComponentString::new(r.read_utf()?);
    let lore: Vec<ComponentString> = r.read_list(|r| Ok(ComponentString::new(r.read_utf()?)))?;
    let texture_hash = r.read_optional(DataReader::read_utf)?;
    let enchantment_glow = r.read_bool()?;
    let handlers: Vec<(ClickEventType, ClickEventAction)> = r.read_list(|r| {
        let kind = ClickEventType::from_wire_id(&r.read_utf()?);
        let payloads = r.read_list(read_action)?;
        let close_inventory = r.read_bool()?;
        Ok((kind, ClickEventAction { payloads, close_inventory }))
    })?;
    Ok(GuiItem {
        material,
        display_name,
        lore,
        texture_hash,
        enchantment_glow,
        click_handlers: handlers.into_iter().collect(),
    })
}

/// `SRInventory.CODEC` without the gzip layer: rows, title, map<slot, item>.
pub fn decode_inventory(bytes: &[u8]) -> Result<SRInventory, String> {
    let mut r = DataReader::new(bytes);
    let rows = r.read_i32().map_err(err)?;
    let rows = u8::try_from(rows).ok().filter(|r| (1..=6).contains(r)).ok_or_else(|| format!("bad row count {rows}"))?;
    let title = ComponentString::new(r.read_utf().map_err(err)?);
    let count = r.read_i32().map_err(err)?;
    let count = usize::try_from(count).map_err(|_| format!("negative item count {count}"))?;
    if count > MAX_ITEMS {
        return Err(format!("{count} items exceed {MAX_ITEMS}"));
    }
    let mut items = BTreeMap::new();
    for _ in 0..count {
        let slot = r.read_i32().map_err(err)?;
        let item = read_item(&mut r).map_err(err)?;
        if let Ok(slot) = usize::try_from(slot) {
            items.insert(slot, item);
        }
    }
    Ok(SRInventory { rows, title, items })
}

/// `SRInventory.CODEC` without the gzip layer (the encoder side, for tests and tools).
pub fn encode_inventory(inv: &SRInventory) -> Result<Vec<u8>, String> {
    let mut w = DataWriter::new();
    w.write_i32(i32::from(inv.rows));
    w.write_utf(inv.title.as_str()).map_err(err)?;
    w.write_i32(i32::try_from(inv.items.len()).map_err(|e| e.to_string())?);
    for (slot, item) in &inv.items {
        w.write_i32(i32::try_from(*slot).map_err(|e| e.to_string())?);
        w.write_utf(item.material.wire_id()).map_err(err)?;
        w.write_utf(item.display_name.as_str()).map_err(err)?;
        w.write_i32(i32::try_from(item.lore.len()).map_err(|e| e.to_string())?);
        for l in &item.lore {
            w.write_utf(l.as_str()).map_err(err)?;
        }
        w.write_bool(item.texture_hash.is_some());
        if let Some(h) = &item.texture_hash {
            w.write_utf(h).map_err(err)?;
        }
        w.write_bool(item.enchantment_glow);
        w.write_i32(i32::try_from(item.click_handlers.len()).map_err(|e| e.to_string())?);
        for (kind, action) in &item.click_handlers {
            w.write_utf(kind.wire_id()).map_err(err)?;
            w.write_list(&action.payloads, write_action).map_err(err)?;
            w.write_bool(action.close_inventory);
        }
    }
    Ok(w.into_bytes())
}

// ---------------------------------------------------------------------------------------------
// gzip (RFC 1952) over miniz_oxide's raw inflate; the only compression the protocol uses
// ---------------------------------------------------------------------------------------------

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= u32::from(b);
        for _ in 0..8 {
            let mask = (crc & 1).wrapping_neg();
            crc = (crc >> 1) ^ (0xEDB8_8320 & mask);
        }
    }
    !crc
}

/// Inflate a gzip stream (`GZIPOutputStream`), bounded by [`MAX_INFLATED_BYTES`]; header flags,
/// the CRC-32 and the length of the trailer are checked.
pub fn gunzip(data: &[u8]) -> Result<Vec<u8>, String> {
    let at = |i: usize| data.get(i).copied().ok_or_else(|| "truncated gzip header".to_string());
    if at(0)? != 0x1f || at(1)? != 0x8b {
        return Err("not a gzip stream".to_string());
    }
    if at(2)? != 8 {
        return Err("unsupported gzip compression method".to_string());
    }
    let flags = at(3)?;
    let mut pos = 10usize;
    if flags & 0x04 != 0 {
        let len = usize::from(at(pos)?) | (usize::from(at(pos + 1)?) << 8);
        pos = pos.saturating_add(2).saturating_add(len);
    }
    for bit in [0x08u8, 0x10] {
        if flags & bit != 0 {
            while at(pos)? != 0 {
                pos += 1;
            }
            pos += 1;
        }
    }
    if flags & 0x02 != 0 {
        pos = pos.saturating_add(2);
    }
    if data.len() < pos.saturating_add(8) {
        return Err("truncated gzip stream".to_string());
    }
    let body = data.get(pos..data.len() - 8).ok_or("truncated gzip stream")?;
    let out = miniz_oxide::inflate::decompress_to_vec_with_limit(body, MAX_INFLATED_BYTES)
        .map_err(|e| format!("corrupt gzip stream: {:?}", e.status))?;
    let trailer = data.get(data.len() - 8..).ok_or("truncated gzip trailer")?;
    let crc = u32::from_le_bytes([
        trailer.first().copied().unwrap_or(0),
        trailer.get(1).copied().unwrap_or(0),
        trailer.get(2).copied().unwrap_or(0),
        trailer.get(3).copied().unwrap_or(0),
    ]);
    let size = u32::from_le_bytes([
        trailer.get(4).copied().unwrap_or(0),
        trailer.get(5).copied().unwrap_or(0),
        trailer.get(6).copied().unwrap_or(0),
        trailer.get(7).copied().unwrap_or(0),
    ]);
    if crc != crc32(&out) {
        return Err("gzip CRC mismatch".to_string());
    }
    // ISIZE is the length modulo 2^32; the inflated size is capped far below that.
    if u32::try_from(out.len()).ok() != Some(size) {
        return Err("gzip length mismatch".to_string());
    }
    Ok(out)
}

/// A valid gzip stream of `data` using stored (uncompressed) deflate blocks (encoder for tests and
/// tools that play the proxy; the plugin itself never compresses).
#[must_use]
pub fn gzip_stored(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 0xff];
    let mut chunks = data.chunks(65_535).peekable();
    if chunks.peek().is_none() {
        out.extend_from_slice(&[1, 0, 0, 0xff, 0xff]);
    }
    while let Some(chunk) = chunks.next() {
        let last = chunks.peek().is_none();
        let len = u16::try_from(chunk.len()).unwrap_or(u16::MAX);
        out.push(u8::from(last));
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(chunk);
    }
    out.extend_from_slice(&crc32(data).to_le_bytes());
    out.extend_from_slice(&u32::try_from(data.len()).unwrap_or(0).to_le_bytes());
    out
}

// ---------------------------------------------------------------------------------------------
// Detection and log lines (spec05 §2.5)
// ---------------------------------------------------------------------------------------------

/// `checkProxy()` as far as the platform allows. `ENABLED` / `DISABLED` are exact, the deprecated
/// marker files are honoured in `AUTO`. `AUTO` without a marker cannot ask the host whether it
/// sits behind a proxy (plugin API v0.2 exposes neither the proxy settings nor `pumpkin.toml`),
/// so it is `false`; `warn` lists the log lines (Java WARN texts) the decision produced.
#[must_use]
pub fn detect_proxy(mode: ProxyMode, enable_file: bool, disable_file: bool, warn: &mut Vec<String>) -> bool {
    match mode {
        ProxyMode::Enabled => true,
        ProxyMode::Disabled => false,
        ProxyMode::Auto => {
            if enable_file {
                warn.push("Proxy mode files are deprecated, please use the config file instead.".to_string());
                true
            } else if disable_file {
                warn.push("Proxy mode files are deprecated, please use the config file instead.".to_string());
                false
            } else {
                false
            }
        }
    }
}

/// The five INFO lines of `checkProxyMode()` (verbatim, spec05 §2.5).
pub const PROXY_MODE_BANNER: [&str; 5] = [
    "-------------------------/Warning\\-------------------------",
    "This plugin is running in PROXY mode!",
    "You have to put the same config.yml on all servers and on the proxy.",
    "(<proxy>/plugins/SkinsRestorer/)",
    "-------------------------\\Warning/-------------------------",
];

/// WARN of `startupPlatform` when the proxy API is on but the storage is a FILE.
pub const WARN_PROXY_API_NO_DB: &str = "Proxy mode API is enabled (server.proxyMode.api), but database storage is not set up. Configure MySQL or PostgreSQL on all servers and on the proxy and use the same settings.";
/// WARN for a deprecated `enableSkinStorageAPI.txt`.
pub const WARN_PROXY_API_FILE: &str = "Proxy mode API files are deprecated, please use the config file instead.";
/// WARN once for a `SkinUpdateV2` message.
pub const WARN_PROXY_OUTDATED: &str = "The proxy is running an outdated version of SkinsRestorer. Please update the proxy to the latest version. https://modrinth.com/plugin/skinsrestorer";
/// WARN for an unknown payload.
pub const WARN_PROXY_UNKNOWN: &str = "Received unknown channel payload from proxy (Make sure the server and proxy are running the same version of SkinsRestorer) https://modrinth.com/plugin/skinsrestorer";

/// WARN when the proxy's version differs from the backend's (`skinUpdateV3` with an ack).
#[must_use]
pub fn warn_proxy_version(proxy: &str, server: &str) -> String {
    format!(
        "The proxy is running a different version of SkinsRestorer ({proxy}) than this server ({server}). Make sure both proxy and server run the latest version of SkinsRestorer. https://modrinth.com/plugin/skinsrestorer"
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::model::SkinIdentifier;

    fn sample_inventory() -> SRInventory {
        let mut handlers = BTreeMap::new();
        handlers.insert(
            ClickEventType::Left,
            ClickEventAction {
                payloads: vec![
                    GuiActionPayload::SetSkin(SkinIdentifier::of_custom("knight")),
                    GuiActionPayload::OpenPage { page: 2, page_type: PageType::History },
                ],
                close_inventory: true,
            },
        );
        handlers.insert(
            ClickEventType::ShiftLeft,
            ClickEventAction::single(GuiActionPayload::AddFavourite(SkinIdentifier::of_custom("knight")), false),
        );
        let mut items = BTreeMap::new();
        items.insert(
            4,
            GuiItem {
                material: MaterialType::Skull,
                display_name: ComponentString::new(r#"{"text":"Knight é","color":"gold"}"#),
                lore: vec![ComponentString::new(r#"{"text":"line one"}"#), ComponentString::new(r#"{"text":"line two"}"#)],
                texture_hash: Some("abcdef0123456789".to_string()),
                enchantment_glow: true,
                click_handlers: handlers,
            },
        );
        items.insert(
            49,
            GuiItem {
                material: MaterialType::Barrier,
                display_name: ComponentString::new(r#"{"text":"Close"}"#),
                lore: vec![],
                texture_hash: None,
                enchantment_glow: false,
                click_handlers: BTreeMap::new(),
            },
        );
        SRInventory { rows: 6, title: ComponentString::new(r#"{"text":"Skins"}"#), items }
    }

    #[test]
    fn inventory_round_trips_through_gzip() {
        let inv = sample_inventory();
        let raw = encode_inventory(&inv).unwrap();
        assert_eq!(decode_inventory(&raw).unwrap(), inv);
        let mut w = DataWriter::new();
        w.write_utf("openGUI").unwrap();
        let mut msg = w.into_bytes();
        msg.extend_from_slice(&gzip_stored(&raw));
        assert_eq!(decode_server_message(&msg).unwrap(), ServerMessage::OpenGui(inv));
    }

    #[test]
    fn gunzip_reads_a_real_compressed_deflate_stream() {
        // The deflate bytes were made by zlib (level 9, raw), i.e. real Huffman blocks, not stored ones.
        let plain = b"hello hello hello hello, a longer line with repetition repetition repetition";
        let deflate: [u8; 43] = [0xcb, 0x48, 0xcd, 0xc9, 0xc9, 0x57, 0xc8, 0x40, 0x27, 0x75, 0x14, 0x12, 0x15, 0x72, 0xf2, 0xf3, 0xd2, 0x53, 0x8b, 0x14, 0x72, 0x32, 0xf3, 0x52, 0x15, 0xca, 0x33, 0x4b, 0x32, 0x14, 0x8a, 0x52, 0x0b, 0x52, 0x4b, 0x32, 0x4b, 0x32, 0xf3, 0xf3, 0xb0, 0x33, 0x01];
        let mut data = vec![0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 2, 0xff];
        data.extend_from_slice(&deflate);
        data.extend_from_slice(&crc32(plain).to_le_bytes());
        data.extend_from_slice(&u32::try_from(plain.len()).unwrap().to_le_bytes());
        assert_eq!(gunzip(&data).unwrap(), plain);
    }

    #[test]
    fn gunzip_rejects_corruption_and_bombs() {
        let mut good = gzip_stored(b"some payload");
        assert_eq!(gunzip(&good).unwrap(), b"some payload");
        let n = good.len();
        good[n - 8] ^= 0xFF; // CRC
        assert!(gunzip(&good).is_err());
        assert!(gunzip(b"not gzip at all").is_err());
        assert!(gunzip(&[0x1f, 0x8b, 8]).is_err());
        // a bomb: a stored stream above the inflated limit
        let big = vec![0u8; MAX_INFLATED_BYTES + 1];
        assert!(gunzip(&gzip_stored(&big)).is_err());
    }

    #[test]
    fn skin_update_ack_and_gui_action_messages() {
        let mut w = DataWriter::new();
        w.write_utf("skinUpdateV3").unwrap();
        w.write_skin_property(&SkinProperty::of("val", "sig")).unwrap();
        w.write_bool(true);
        let id = Uuid::parse_str("069a79f4-44e9-4726-a5be-fca90e38aaf5").unwrap();
        w.write_uuid(id);
        w.write_utf("15.12.7").unwrap();
        let msg = decode_server_message(w.as_bytes()).unwrap();
        assert_eq!(
            msg,
            ServerMessage::SkinUpdateV3 {
                property: SkinProperty::of("val", "sig"),
                ack: Some(Ack { id, proxy_version: "15.12.7".to_string() })
            }
        );
        // spec05 §4.5: the server's ack reply
        let ack = encode_ack(id, "1.0.0").unwrap();
        assert_eq!(&ack[..5], &[0x00, 0x03, b'a', b'c', b'k']);
        assert_eq!(ack.len(), 5 + 16 + 2 + 5);

        let actions = vec![
            GuiActionPayload::ClearSkin,
            GuiActionPayload::OpenPage { page: 1, page_type: PageType::Favourites },
            GuiActionPayload::SetSkin(SkinIdentifier::of_custom("a")),
        ];
        let bytes = encode_gui_action_list(&actions).unwrap();
        assert_eq!(decode_gui_action_list(&bytes).unwrap(), actions);

        let mut w = DataWriter::new();
        w.write_utf("giveSkull").unwrap();
        w.write_utf(r#"{"text":"Head"}"#).unwrap();
        w.write_utf("deadbeef").unwrap();
        assert_eq!(
            decode_server_message(w.as_bytes()).unwrap(),
            ServerMessage::GiveSkull { display_name: ComponentString::new(r#"{"text":"Head"}"#), texture_hash: "deadbeef".to_string() }
        );
        let mut w = DataWriter::new();
        w.write_utf("SkinUpdateV2").unwrap();
        w.write_skin_property(&SkinProperty::of("v", "s")).unwrap();
        assert_eq!(decode_server_message(w.as_bytes()).unwrap(), ServerMessage::SkinUpdateV2(SkinProperty::of("v", "s")));
    }

    #[test]
    fn unknown_ids_and_garbage_never_panic() {
        let mut w = DataWriter::new();
        w.write_utf("somethingNew").unwrap();
        assert_eq!(decode_server_message(w.as_bytes()).unwrap(), ServerMessage::Unknown);
        let mut w = DataWriter::new();
        w.write_utf("unknown").unwrap();
        assert_eq!(decode_server_message(w.as_bytes()).unwrap(), ServerMessage::Unknown);
        for len in 0..64usize {
            let junk: Vec<u8> = (0..len).map(|i| u8::try_from((i * 37 + 11) % 256).unwrap()).collect();
            let _ = decode_server_message(&junk);
            let mut gui = vec![0x00, 0x07];
            gui.extend_from_slice(b"openGUI");
            gui.extend_from_slice(&junk);
            let _ = decode_server_message(&gui);
        }
        assert!(decode_server_message(&vec![0u8; MAX_MESSAGE_BYTES + 1]).is_err());
        // an inventory with absurd counts is refused, not allocated
        let mut w = DataWriter::new();
        w.write_i32(6);
        w.write_utf("{}").unwrap();
        w.write_i32(i32::MAX);
        assert!(decode_inventory(w.as_bytes()).is_err());
        let mut w = DataWriter::new();
        w.write_i32(99);
        assert!(decode_inventory(w.as_bytes()).is_err());
    }

    #[test]
    fn detection_follows_spec05() {
        let mut warn = Vec::new();
        assert!(detect_proxy(ProxyMode::Enabled, false, true, &mut warn));
        assert!(!detect_proxy(ProxyMode::Disabled, true, false, &mut warn));
        assert!(warn.is_empty());
        assert!(detect_proxy(ProxyMode::Auto, true, false, &mut warn));
        assert!(!detect_proxy(ProxyMode::Auto, false, true, &mut warn));
        assert_eq!(warn.len(), 2);
        assert!(!detect_proxy(ProxyMode::Auto, false, false, &mut warn));
        assert_eq!(warn.len(), 2);
    }
}
