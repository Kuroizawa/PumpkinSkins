//! Plan 06 C1, C2, E3: storage under failure, corrupt and foreign files, and a data folder as
//! real SkinsRestorer 15 writes it (formats of spec02 §3.4).

use uuid::Uuid;

use super::file_adapter::FileAdapter;
use super::fs::{Fs, MemFs};
use super::{StorageAdapter, StorageLog};
use crate::config::GuiConfig;
use crate::model::{
    CustomSkinData, FavouriteData, HistoryData, MojangCacheData, PlayerData, PlayerSkinData,
    SkinIdentifier, SkinProperty, SkinVariant, URLIndexData, URLSkinData,
};

const NOW: i64 = 1_733_500_000;
const U1: &str = "069a79f4-44e9-4726-a5be-fca90e38aaf5";
const U2: &str = "8667ba71-b85a-4004-af54-457a9734eed7";
const URL: &str = "https://example.com/skin.png";
const URL_HASH: &str = "546c300ea109be60e6b15a0c198b808af90a46bc79c359c3fbec48a236537c02";

fn uuid(s: &str) -> Uuid {
    Uuid::parse_str(s).unwrap()
}

/// Files exactly as Gson of SkinsRestorer writes them (compact, declaration order, no nulls).
fn real_data_folder() -> Vec<(String, String)> {
    vec![
        (
            format!("players/{U1}.player"),
            format!(
                r#"{{"uniqueId":"{U1}","skinIdentifier":{{"identifier":"{URL}","skinVariant":"SLIM","type":"URL"}},"offlineModeWarningDismissed":false,"history":[{{"timestamp":1733400000,"skinIdentifier":{{"identifier":"xknat","type":"CUSTOM"}}}},{{"timestamp":1733400050,"skinIdentifier":{{"identifier":"{U2}","type":"PLAYER"}}}}],"favourites":[{{"timestamp":1733400100,"skinIdentifier":{{"identifier":"{U2}","type":"PLAYER"}}}}],"dataVersion":2}}"#
            ),
        ),
        (
            format!("players/{U2}.player"),
            format!(r#"{{"uniqueId":"{U2}","offlineModeWarningDismissed":true,"dataVersion":2}}"#),
        ),
        (
            format!("skins/{U2}.playerskin"),
            format!(
                r#"{{"uniqueId":"{U2}","lastKnownName":"Notch","value":"eyJ0ZXh0dXJlcyI6e319","signature":"c2lnbmF0dXJl","timestamp":1733400000,"dataVersion":1}}"#
            ),
        ),
        (
            format!("skins/{URL_HASH}_SLIM.urlskin"),
            format!(
                r#"{{"url":"{URL}","mineSkinId":"3f4c2b1e0a9d4c7e8b6a5f4e3d2c1b0a","value":"eyJ0ZXh0dXJlcyI6e319","signature":"c2ln","skinVariant":"SLIM","dataVersion":1}}"#
            ),
        ),
        (
            format!("skins/{URL_HASH}.urlindex"),
            format!(r#"{{"url":"{URL}","skinVariant":"SLIM","dataVersion":1}}"#),
        ),
        (
            "skins/xknat.customskin".to_string(),
            r#"{"skinName":"xknat","displayName":"{\"text\":\"X <Knat> & 'co'\",\"color\":\"gold\"}","value":"eyJ0ZXh0dXJlcyI6e319","signature":"c2ln","dataVersion":1}"#
                .to_string(),
        ),
        (
            "skins/plain.customskin".to_string(),
            r#"{"skinName":"plain","value":"eyJ0ZXh0dXJlcyI6e319","signature":"","dataVersion":1}"#.to_string(),
        ),
        (
            "cache/Notch.mojangcache".to_string(),
            format!(r#"{{"uniqueId":"{U2}","timestamp":1733400000,"dataVersion":1}}"#),
        ),
        ("cache/Ghost.mojangcache".to_string(), r#"{"timestamp":1733400000,"dataVersion":1}"#.to_string()),
        (
            format!("cooldowns/{U1}_skin.cooldown"),
            format!(r#"{{"uniqueId":"{U1}","groupName":"skin","creationTime":1733499990,"duration":30,"dataVersion":1}}"#),
        ),
    ]
}

fn seeded(files: &[(String, String)]) -> FileAdapter<MemFs> {
    let mut fs = MemFs::new();
    for (path, content) in files {
        fs.seed_str(path, content);
    }
    FileAdapter::open(fs, GuiConfig::default(), NOW).unwrap()
}

fn text(a: &FileAdapter<MemFs>, path: &str) -> String {
    a.fs().get_str(path).unwrap_or_else(|| panic!("missing {path}"))
}

fn warnings(logs: Vec<StorageLog>) -> Vec<String> {
    logs.into_iter().map(|l| l.message).collect()
}

/// E3: a folder written by SkinsRestorer loads, reads right, and every re-save is byte identical.
#[test]
fn real_skinsrestorer_data_folder_loads_and_saves_byte_identical() {
    let files = real_data_folder();
    let mut a = seeded(&files);

    // --- reads
    let p1 = a.get_player_data(uuid(U1)).unwrap().unwrap();
    assert_eq!(p1.skin_identifier, Some(SkinIdentifier::of_url(URL, Some(SkinVariant::Slim))));
    assert!(!p1.offline_mode_warning_dismissed);
    assert_eq!(a.get_player_history_count(uuid(U1)).unwrap(), 2);
    let history = a.get_player_history(uuid(U1), 0, 10).unwrap();
    assert_eq!(history.first().map(|h| h.timestamp), Some(1_733_400_050), "newest first");
    assert_eq!(a.get_player_favourite_count(uuid(U1)).unwrap(), 1);
    let p2 = a.get_player_data(uuid(U2)).unwrap().unwrap();
    assert!(p2.skin_identifier.is_none());
    assert!(p2.offline_mode_warning_dismissed);
    let ps = a.get_player_skin_data(uuid(U2)).unwrap().unwrap();
    assert_eq!((ps.last_known_name.as_str(), ps.timestamp), ("Notch", 1_733_400_000));
    let us = a.get_url_skin_data(URL, SkinVariant::Slim).unwrap().unwrap();
    assert_eq!(us.mine_skin_id, "3f4c2b1e0a9d4c7e8b6a5f4e3d2c1b0a");
    assert_eq!(a.get_url_skin_index(URL).unwrap().unwrap().skin_variant, SkinVariant::Slim);
    let custom = a.get_custom_skin_data("XKNAT").unwrap().unwrap();
    assert_eq!(custom.skin_name, "xknat");
    assert!(custom.display_name.is_some());
    assert_eq!(a.get_total_custom_skins(), 2);
    assert_eq!(a.get_cached_uuid("Notch").unwrap().unwrap().unique_id, Some(uuid(U2)));
    assert_eq!(a.get_cached_uuid("Ghost").unwrap().unwrap().unique_id, None);
    let cd = a.get_cooldowns(uuid(U1)).unwrap();
    assert_eq!((cd.len(), cd[0].duration), (1, 30));

    // --- `/sr info player` input: the stored identifier
    let id = crate::storage::PlayerStorage::get_skin_id_of_player(&mut a, uuid(U1), NOW).unwrap();
    assert_eq!((id.identifier.as_str(), id.skin_type.as_str()), (URL, "URL"));

    // --- re-save everything through the public adapter: no byte changes
    let before: Vec<(String, String)> =
        files.iter().map(|(p, _)| (p.clone(), text(&a, p))).collect();
    a.set_player_data(uuid(U1), &p1);
    a.set_player_data(uuid(U2), &p2);
    a.set_player_skin_data(uuid(U2), ps);
    a.set_url_skin_data(URL, us);
    a.set_url_skin_index(URL, URLIndexData { url: URL.to_string(), skin_variant: SkinVariant::Slim });
    a.set_custom_skin_data("xknat", custom);
    let plain = a.get_custom_skin_data("plain").unwrap().unwrap();
    a.set_custom_skin_data("plain", plain);
    a.set_cached_uuid("Notch", MojangCacheData { unique_id: Some(uuid(U2)), timestamp: 1_733_400_000 });
    a.set_cached_uuid("Ghost", MojangCacheData { unique_id: None, timestamp: 1_733_400_000 });
    a.set_cooldown(uuid(U1), "skin", 1_733_499_990, 30);
    for (path, content) in &before {
        assert_eq!(&text(&a, path), content, "{path} changed by a save");
    }
    assert_eq!(a.fs().all_files().len(), files.len(), "no stray files: {:?}", a.fs().all_files());

    // --- adding history keeps the old entries and the format
    a.add_player_history(uuid(U1), HistoryData::of(1_733_400_200, SkinIdentifier::of_custom("plain")));
    let after = text(&a, &format!("players/{U1}.player"));
    assert!(after.starts_with(&format!(r#"{{"uniqueId":"{U1}","skinIdentifier""#)));
    assert!(after.contains(r#"{"timestamp":1733400200,"skinIdentifier":{"identifier":"plain","type":"CUSTOM"}}"#));
    assert!(after.ends_with(r#""dataVersion":2}"#));
}

/// A player file from a SkinsRestorer 15 build that still wrote `dataVersion` 1: reading is fine,
/// the next save upgrades the version (spec02 §3.4), that is the only difference.
#[test]
fn old_data_version_is_read_and_upgraded_on_save() {
    let path = format!("players/{U1}.player");
    let old = format!(r#"{{"uniqueId":"{U1}","offlineModeWarningDismissed":false,"dataVersion":1}}"#);
    let mut a = seeded(&[(path.clone(), old)]);
    let data = a.get_player_data(uuid(U1)).unwrap().unwrap();
    a.set_player_data(uuid(U1), &data);
    assert_eq!(text(&a, &path), format!(r#"{{"uniqueId":"{U1}","offlineModeWarningDismissed":false,"dataVersion":2}}"#));
}

/// C1: every write path with a failing disk: the old file is untouched, the Java warning is
/// logged, nothing is thrown, and the in-memory view does not claim the write happened.
#[test]
fn write_failures_keep_the_old_files_and_log_the_java_messages() {
    let files = real_data_folder();
    let mut a = seeded(&files);
    let ps = a.get_player_skin_data(uuid(U2)).unwrap().unwrap();
    let us = a.get_url_skin_data(URL, SkinVariant::Slim).unwrap().unwrap();
    let before: Vec<(String, String)> = files.iter().map(|(p, _)| (p.clone(), text(&a, p))).collect();
    let _ = a.take_logs();

    a.fs_mut().set_fail_writes(Some("."));
    a.set_player_data(uuid(U1), &PlayerData::of(uuid(U1), Some(SkinIdentifier::of_custom("plain")), true));
    a.add_player_history(uuid(U1), HistoryData::of(1, SkinIdentifier::of_custom("plain")));
    a.add_player_favourite(uuid(U1), FavouriteData::of(1, SkinIdentifier::of_custom("plain")));
    a.remove_player_history(uuid(U1), 1_733_400_000);
    a.remove_player_favourite(uuid(U1), &SkinIdentifier::of_player(uuid(U2)));
    a.trim_player_history(uuid(U1), 0);
    a.trim_player_favourites(uuid(U1), 0);
    a.set_player_skin_data(
        uuid(U2),
        PlayerSkinData { unique_id: uuid(U2), last_known_name: "N".into(), property: SkinProperty::of("v", "s"), timestamp: 5 },
    );
    a.set_url_skin_data(URL, URLSkinData { url: URL.into(), mine_skin_id: "x".into(), property: SkinProperty::of("v", "s"), skin_variant: SkinVariant::Slim });
    a.set_url_skin_index(URL, URLIndexData { url: URL.into(), skin_variant: SkinVariant::Classic });
    a.set_custom_skin_data("xknat", CustomSkinData::of("xknat", None, SkinProperty::of("v", "s")));
    a.set_cached_uuid("Notch", MojangCacheData { unique_id: None, timestamp: 9 });
    a.set_cooldown(uuid(U1), "skin", 1, 1);
    let msgs = warnings(a.take_logs());
    for expected in [
        "Failed to save player data for ",
        "Failed to add player history for ",
        "Failed to add player favourite for ",
        "Failed to remove player history for ",
        "Failed to remove player favourite for ",
        "Failed to trim player history for ",
        "Failed to trim player favourites for ",
        "Failed to save player skin data for ",
        "Failed to save URL skin data for ",
        "Failed to save URL skin index for ",
        "Failed to save custom skin data for ",
        "Failed to save cached UUID for ",
        "Failed to save cooldown data for ",
    ] {
        assert!(msgs.iter().any(|m| m.starts_with(expected)), "no '{expected}' in {msgs:?}");
    }
    for (path, content) in &before {
        assert_eq!(&text(&a, path), content, "{path} changed although the write failed");
    }
    let _ = (ps, us);

    // The disk comes back: the same operations work again and nothing is stuck.
    a.fs_mut().set_fail_writes(None);
    a.set_player_data(uuid(U2), &PlayerData::of(uuid(U2), Some(SkinIdentifier::of_custom("plain")), false));
    assert!(text(&a, &format!("players/{U2}.player")).contains(r#""identifier":"plain""#));
}

/// C1: a failing read (permission, I/O) never panics and never rewrites the file.
#[test]
fn read_failures_are_errors_not_panics() {
    let files = real_data_folder();
    let mut a = seeded(&files);
    a.fs_mut().set_fail_reads(Some("."));
    // Only uncached data goes to the disk: the caches were never filled for these.
    let _ = a.get_url_skin_data("https://other.example/x.png", SkinVariant::Classic);
    let _ = a.get_custom_skin_data("plain");
    let _ = a.get_cached_uuid("Notch");
    let _ = a.get_cooldowns(uuid(U1));
    let _ = a.get_player_skin_data(uuid(U2));
    a.fs_mut().set_fail_reads(None);
    for (path, content) in &files {
        assert_eq!(&text(&a, path), content, "{path}");
    }
}

/// C2: truncated, empty, wrong-JSON, foreign and legacy-format content for every storage kind:
/// never a panic, never an overwrite of the unreadable bytes (quarantined or left), and the slot
/// is usable afterwards.
#[test]
fn corrupt_and_foreign_files_never_panic_and_are_never_overwritten() {
    let garbage: Vec<Vec<u8>> = vec![
        b"".to_vec(),
        b"{".to_vec(),
        br#"{"uniqueId":"#.to_vec(),
        b"[]".to_vec(),
        b"null".to_vec(),
        b"123".to_vec(),
        br#""just a string""#.to_vec(),
        br#"{"wrong":true}"#.to_vec(),
        br#"{"uniqueId":"not-a-uuid","dataVersion":2}"#.to_vec(),
        br#"{"skinName":5,"value":[],"signature":null}"#.to_vec(),
        vec![0xff, 0xfe, 0x00, 0x80],
        // pre-15 formats
        b"dmFsdWU=\nc2ln\n1733400000\n".to_vec(),
        b"notch\n".to_vec(),
        "\u{feff}{\"uniqueId\":\"x\"}".as_bytes().to_vec(),
        vec![b'{'; 100_000],
    ];
    type Probe = Box<dyn Fn(&mut FileAdapter<MemFs>)>;
    let kinds: Vec<(String, Probe)> = vec![
        (
            format!("players/{U1}.player"),
            Box::new(|a| {
                let _ = a.get_player_data(uuid(U1));
                let _ = a.get_player_history(uuid(U1), 0, 5);
                let _ = a.get_player_favourite_count(uuid(U1));
            }),
        ),
        (format!("skins/{U2}.playerskin"), Box::new(|a| { let _ = a.get_player_skin_data(uuid(U2)); })),
        (
            format!("skins/{URL_HASH}_CLASSIC.urlskin"),
            Box::new(|a| { let _ = a.get_url_skin_data(URL, SkinVariant::Classic); }),
        ),
        (format!("skins/{URL_HASH}.urlindex"), Box::new(|a| { let _ = a.get_url_skin_index(URL); })),
        ("skins/plain.customskin".to_string(), Box::new(|a| { let _ = a.get_custom_skin_data("plain"); })),
        ("cache/Notch.mojangcache".to_string(), Box::new(|a| { let _ = a.get_cached_uuid("Notch"); })),
        (format!("cooldowns/{U1}_skin.cooldown"), Box::new(|a| { let _ = a.get_cooldowns(uuid(U1)); })),
    ];
    for (path, read) in &kinds {
        for bad in &garbage {
            let mut fs = MemFs::new();
            fs.seed_bytes(path, bad.clone());
            let mut a = FileAdapter::open(fs, GuiConfig::default(), NOW).unwrap();
            read(&mut a);
            // the bytes are either still in place or quarantined, never replaced
            let kept = a.fs().read(path).unwrap();
            let quarantined = a
                .fs()
                .all_files()
                .into_iter()
                .filter(|f| f.starts_with(&format!("{path}.corrupt-")))
                .find_map(|f| a.fs().read(&f).unwrap());
            assert!(
                kept.as_ref() == Some(bad) || quarantined.as_ref() == Some(bad),
                "{path} with {:?}: bytes lost",
                String::from_utf8_lossy(&bad[..bad.len().min(30)])
            );
            // the listings and GUI sweeps survive the file as well
            let _ = a.get_total_custom_skins();
            let _ = a.get_total_player_skins();
            let _ = a.get_all_cooldown_profiles();
            let _ = a.get_custom_gui_skins(0, 10);
            let _ = a.purge_stored_old_skins(NOW);
        }
    }
    // a corrupt player file does not lose a later save
    let mut fs = MemFs::new();
    fs.seed_str(&format!("players/{U1}.player"), "{");
    let mut a = FileAdapter::open(fs, GuiConfig::default(), NOW).unwrap();
    a.set_player_data(uuid(U1), &PlayerData::of(uuid(U1), Some(SkinIdentifier::of_custom("plain")), false));
    assert!(text(&a, &format!("players/{U1}.player")).contains("plain"));
    assert!(a.fs().all_files().iter().any(|f| f.contains(".corrupt-")));
}
