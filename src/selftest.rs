//! `skinsdebug selftest` (plan F2): logs `SELFTEST <name> OK|FAIL|SKIP <detail>` per check and
//! `SELFTEST DONE ok=<n> fail=<n> skip=<n>` when everything (including the network jobs) is done.
//!
//! `NETWORK` checks report `SKIP` instead of `FAIL` when the transport fails.

use std::sync::atomic::{AtomicU32, Ordering};

use pumpkin_plugin_api::Server;
use skins_core::commands::perm::{ALL, skin_node};
use skins_core::commands::{Answer, DispatchCtx, Env, PermSet, Root, Runner, Sender, dispatch};
use skins_core::config::Config;
use skins_core::connections::service_checker::ServiceCheckerMachine;
use skins_core::connections::http::{HttpEvent, HttpMethod, HttpStep, build_http_request};
use skins_core::connections::recommendations::{RecommendationsMachine, RecommendationsState};
use skins_core::connections::SplitMix64;
use skins_core::gui::create_gui_page;
use skins_core::storage::{MemFs, PageType, gui_storage_get_page};
use skins_core::storage::gui_storage::AllowAllPermissions;
use skins_core::event::SkinApplyEvent;
use skins_core::messages::{BUNDLED_LOCALES, Message, PumpkinMessage};
use skins_core::model::{
    FavouriteData, HistoryData, MojangCacheData, PlayerData, SkinIdentifier, SkinProperty,
    SkinVariant,
};
use skins_core::storage::{
    CooldownCheckResult, CooldownStore, FileAdapter, Fs, PlayerStorage, SkinStorage, StorageAdapter,
};
use skins_core::utils::{parse_sound, sound_to_minecraft_key};
use tracing::info;
use uuid::Uuid;

use crate::fsx::RealFs;
use crate::jobs::{self, Kind, Machine, Output};
use crate::msg::{Target, render, render_extra, send};
use crate::state::{data_dir, limbo_name, with_core, with_sched};
use crate::text::to_text_component;
use crate::util::now_secs;

static OK: AtomicU32 = AtomicU32::new(0);
static FAIL: AtomicU32 = AtomicU32::new(0);
static SKIP: AtomicU32 = AtomicU32::new(0);
/// Network jobs still running (plus 1 while the synchronous part runs).
static COLD_US: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static PENDING: AtomicU32 = AtomicU32::new(0);

fn report(name: &str, result: Result<String, String>) {
    match result {
        Ok(detail) => {
            OK.fetch_add(1, Ordering::Relaxed);
            info!("SELFTEST {name} OK {detail}");
        }
        Err(detail) => {
            FAIL.fetch_add(1, Ordering::Relaxed);
            info!("SELFTEST {name} FAIL {detail}");
        }
    }
}

fn skip(name: &str, why: &str) {
    SKIP.fetch_add(1, Ordering::Relaxed);
    info!("SELFTEST {name} SKIP NETWORK {why}");
}

fn finish_one() {
    if PENDING.fetch_sub(1, Ordering::Relaxed) == 1 {
        info!(
            "SELFTEST DONE ok={} fail={} skip={}",
            OK.load(Ordering::Relaxed),
            FAIL.load(Ordering::Relaxed),
            SKIP.load(Ordering::Relaxed)
        );
    }
}

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

/// Run the whole selftest.
pub async fn run(server: &Server) {
    OK.store(0, Ordering::Relaxed);
    FAIL.store(0, Ordering::Relaxed);
    SKIP.store(0, Ordering::Relaxed);
    PENDING.store(1, Ordering::Relaxed);

    report("data_folder", data_folder());
    report("atomic_rename", atomic_rename());
    report("config_roundtrip", config_roundtrip());
    report("locale_files", locale_files());
    report("message_render", message_render());
    report("sound_key", sound_key());
    report("apply_event", apply_event().await);
    report("storage_files", storage_files());
    report("storage_write_failure", storage_write_failure());
    report("limbo_world", limbo_world(server));
    report("tick_budget", tick_budget());
    report("permission_table", permission_table());
    report("command_help_renders", command_help_renders());
    report("sr_reload", sr_reload(server).await);
    report("gui_page_live", gui_page_live());
    report("gui_page_5000", gui_page_5000());
    report("recommendations_disabled", recommendations_disabled());
    report("recommendations_seeded", recommendations_seeded());
    report("recommendations_live", recommendations_live());
    report("update_check_decision", update_check_decision());

    start_network(server).await;
    finish_one(); // the synchronous part
}

/// The update check's request and decision on canned marketplace answers (no network: the real
/// endpoint is never contacted by a test).
fn update_check_decision() -> Result<String, String> {
    use skins_core::connections::http::HttpResponse;
    use skins_core::update::{UpdateOutcome, build_update_request, decide};
    let req = build_update_request(false, "ua", "1.1.1").map_err(err)?;
    if !req.url.starts_with("https://market.pumpkinmc.org/api/v1/rest/check-update?plugin_name=PumpkinSkins&current_version=1.1.1") {
        return Err(req.url);
    }
    let answer = |body: &str| Ok(HttpResponse::new(200, body, Vec::new()));
    match decide("1.1.1", &answer(r#"{"update_available":true,"latest_version":"1.1.2","api_version":"0.2.0"}"#)) {
        Ok(UpdateOutcome::Available(v)) if v == "1.1.2" => {}
        other => return Err(format!("update: {other:?}")),
    }
    match decide("1.1.1", &answer(r#"{"update_available":false,"latest_version":"1.1.1","api_version":"0.2.0"}"#)) {
        Ok(UpdateOutcome::UpToDate) => {}
        other => return Err(format!("no update: {other:?}")),
    }
    if decide("1.1.1", &Ok(HttpResponse::new(404, "Plugin not found on Pumpkin Market", Vec::new()))).is_ok() {
        return Err("404 was accepted".to_string());
    }
    Ok(req.url)
}

/// The permission table: 35 distinct nodes in the plugin namespace, dynamic skin node lower-cased.
fn permission_table() -> Result<String, String> {
    let mut nodes: Vec<String> = ALL.iter().map(|p| p.node()).collect();
    nodes.sort();
    nodes.dedup();
    if nodes.len() != ALL.len() || nodes.iter().any(|n| !n.starts_with("PumpkinSkins:")) {
        return Err(format!("{} distinct nodes", nodes.len()));
    }
    if skin_node("Notch") != "PumpkinSkins:skin.notch" {
        return Err(skin_node("Notch"));
    }
    Ok(format!("nodes={}", nodes.len()))
}

/// `/skin help` as the console: the help machine asks for the permissions and renders lines.
fn command_help_renders() -> Result<String, String> {
    let sender = Sender::Console;
    let has = |_: skins_core::commands::Perm| true;
    let ctx = DispatchCtx { sender: &sender, online: &[], has: &has, offline_warning_dismissed: false };
    let parsed = dispatch(Root::Skin, "help", &ctx).map_err(|e| format!("{e:?}"))?;
    let mut runner = Runner::new(sender, parsed);
    let help = crate::msg::help_text(&Target::Console);
    let run = |answer: Answer, runner: &mut Runner| {
        with_core(|c| {
            let mut env = Env {
                cfg: &c.cfg,
                adapter: &mut c.adapter,
                recs: &c.recommendations,
                rng: &mut c.rng,
                now_secs: now_secs(),
                online: &[],
                sender_skin: None,
                help_text: &help,
                platform_version: "",
                plugin_version: env!("CARGO_PKG_VERSION"),
                commit: "",
                proxy_mode: false,
            };
            runner.step(&mut env, answer)
        })
    };
    let first = run(Answer::Start, &mut runner).ok_or("not initialised")?;
    if first.need.is_none() {
        return Err("help did not ask for the permissions".to_string());
    }
    let second = run(Answer::Perms(PermSet::new(true)), &mut runner).ok_or("not initialised")?;
    if second.effects.len() < 5 {
        return Err(format!("only {} lines", second.effects.len()));
    }
    Ok(format!("lines={}", second.effects.len()))
}

/// `/sr reload` through the real command: the configuration survives a reload.
async fn sr_reload(server: &Server) -> Result<String, String> {
    let before = with_core(|c| c.cfg.commands.skin_change_cooldown).ok_or("not initialised")?;
    crate::commands::run_console(server, Root::Sr, "reload").await;
    let after = with_core(|c| c.cfg.commands.skin_change_cooldown).ok_or("core lost by the reload")?;
    if before == after {
        Ok(format!("skinChangeCooldown={after}"))
    } else {
        Err(format!("{before} -> {after}"))
    }
}

fn root() -> RealFs {
    RealFs::new(data_dir())
}

fn data_folder() -> Result<String, String> {
    let mut fs = root();
    fs.write_atomic("selftest/a.txt", b"hello").map_err(err)?;
    let read = fs.read("selftest/a.txt").map_err(err)?;
    if read.as_deref() != Some(b"hello".as_slice()) {
        return Err("read back differs".to_string());
    }
    fs.rename("selftest/a.txt", "selftest/b.txt").map_err(err)?;
    if fs.exists("selftest/a.txt") || !fs.exists("selftest/b.txt") {
        return Err("rename did not move the file".to_string());
    }
    let names = fs.list_dir_names("selftest").map_err(err)?;
    if !names.iter().any(|n| n == "b.txt") {
        return Err(format!("list_dir lacks b.txt: {names:?}"));
    }
    if !fs.delete("selftest/b.txt").map_err(err)? {
        return Err("delete reported nothing to delete".to_string());
    }
    Ok(format!("dir={}", data_dir()))
}

fn atomic_rename() -> Result<String, String> {
    let mut fs = root();
    fs.write_atomic("selftest/atomic.json", b"{\"a\":1}").map_err(err)?;
    fs.write_atomic("selftest/atomic.json", b"{\"a\":2}").map_err(err)?;
    let read = fs.read("selftest/atomic.json").map_err(err)?;
    if read.as_deref() != Some(b"{\"a\":2}".as_slice()) {
        return Err("overwrite failed".to_string());
    }
    if fs.exists("selftest/atomic.json.tmp") {
        return Err("tmp file left behind".to_string());
    }
    let _ = fs.delete("selftest/atomic.json");
    Ok(format!("rename_fallback_used={}", crate::fsx::rename_fallback_used()))
}

fn config_roundtrip() -> Result<String, String> {
    let default = Config::default();
    let yaml = default.render();
    let mut fs = root();
    fs.write_atomic("selftest/config.yml", yaml.as_bytes()).map_err(err)?;
    let bytes = fs
        .read("selftest/config.yml")
        .map_err(err)?
        .ok_or("config.yml vanished")?;
    let (parsed, report) = Config::parse(&String::from_utf8_lossy(&bytes)).map_err(|e| e.message)?;
    if parsed != default {
        return Err("rendered default config does not parse back to the default".to_string());
    }
    let _ = fs.delete("selftest/config.yml");
    // the live file
    let live = fs.read("config.yml").map_err(err)?.ok_or("config.yml missing")?;
    let (_, live_report) = Config::parse(&String::from_utf8_lossy(&live)).map_err(|e| e.message)?;
    Ok(format!(
        "bytes={} default_needs_rewrite={} live_needs_rewrite={}",
        yaml.len(),
        report.needs_rewrite,
        live_report.needs_rewrite
    ))
}

fn locale_files() -> Result<String, String> {
    let fs = root();
    let mut missing = Vec::new();
    for (name, content) in BUNDLED_LOCALES {
        match fs.read(&format!("locales/repository/{name}")).map_err(err)? {
            Some(bytes) if bytes == content.as_bytes() => {}
            _ => missing.push(*name),
        }
    }
    if !missing.is_empty() {
        return Err(format!("missing or different: {missing:?}"));
    }
    if !fs.is_dir("locales/custom") {
        return Err("locales/custom is missing".to_string());
    }
    Ok(format!("files={}", BUNDLED_LOCALES.len()))
}

fn message_render() -> Result<String, String> {
    // The catalogue path (parent chain + prefix) through the delivery helper.
    let catalogue = render(&Target::Console, Message::SuccessSkinChange, &[])
        .ok_or("SuccessSkinChange rendered to nothing")?
        .to_plain();
    if !catalogue.starts_with("[PumpkinSkins]") {
        return Err(format!("unexpected catalogue text '{catalogue}'"));
    }
    send(&Target::Console, Message::SuccessSkinChange, &[]);
    let component = render_extra(&Target::Console, PumpkinMessage::SelfRefreshNotice, &[])
        .ok_or("the notice rendered to nothing")?;
    let plain = component.to_plain();
    let text = to_text_component(&component);
    let encoded = text.encode();
    if encoded.is_empty() {
        return Err("TextComponent::encode is empty".to_string());
    }
    Ok(format!("catalogue='{catalogue}' notice='{plain}' nbt_bytes={}", encoded.len()))
}

fn sound_key() -> Result<String, String> {
    let rec = parse_sound("ENTITY_PLAYER_TELEPORT, 0.7")
        .map_err(|e| format!("{e:?}"))?
        .ok_or("no sound parsed")?;
    let key = sound_to_minecraft_key(&rec.sound);
    if key != "minecraft:entity.player.teleport" {
        return Err(format!("unexpected key {key}"));
    }
    Ok(format!("{key} volume={}", rec.volume))
}

/// Test hook: acts only on the nil uuid, so it is inert for real players.
fn test_hook(event: &mut SkinApplyEvent<Uuid>) {
    if event.player != Some(Uuid::nil()) {
        return;
    }
    match event.property.value.as_str() {
        "cancel-me" => event.set_cancelled(true),
        "replace-me" => event.set_property(SkinProperty::of("replaced", "sig")),
        _ => {}
    }
}

async fn apply_event() -> Result<String, String> {
    static REGISTERED: AtomicU32 = AtomicU32::new(0);
    if REGISTERED.swap(1, Ordering::Relaxed) == 0 {
        crate::apply::subscribe(test_hook);
    }
    let mut cancelled = SkinApplyEvent::new(Some(Uuid::nil()), SkinProperty::of("cancel-me", ""));
    crate::apply::fire_apply_event(&mut cancelled).await;
    let mut replaced = SkinApplyEvent::new(Some(Uuid::nil()), SkinProperty::of("replace-me", ""));
    crate::apply::fire_apply_event(&mut replaced).await;
    let mut other = SkinApplyEvent::new(Some(Uuid::from_u128(7)), SkinProperty::of("cancel-me", ""));
    crate::apply::fire_apply_event(&mut other).await;
    if !cancelled.is_cancelled() || replaced.property.value != "replaced" || other.is_cancelled() {
        return Err("hooks did not cancel/replace as expected".to_string());
    }
    Ok("cancel and replace".to_string())
}

fn storage_files() -> Result<String, String> {
    let storage_root = format!("{}/selftest/storage", data_dir());
    std::fs::create_dir_all(&storage_root).map_err(err)?;
    let fs = RealFs::new(storage_root);
    let gui = Config::default().gui;
    let mut a = FileAdapter::open(fs, gui, now_secs()).map_err(err)?;
    let uuid = Uuid::from_u128(0x1234_5678_9abc_def0_1234_5678_9abc_def0);
    let prop = SkinProperty::of("dmFsdWU=", "c2ln");
    let now = now_secs();

    // player data + history + favourites
    let id = SkinIdentifier::of_custom("selftest");
    PlayerStorage::set_skin_id_of_player(&mut a, uuid, id.clone(), now);
    if PlayerStorage::get_skin_id_of_player(&mut a, uuid, now) != Some(id.clone()) {
        return Err("player data".to_string());
    }
    a.set_player_data(uuid, &PlayerData::of(uuid, Some(id.clone()), true));
    a.add_player_history(uuid, HistoryData::of(now, id.clone()));
    if a.get_player_history_count(uuid).map_err(err)? != 1 {
        return Err("history".to_string());
    }
    a.add_player_favourite(uuid, FavouriteData::of(now, id.clone()));
    if a.get_player_favourite_count(uuid).map_err(err)? != 1 {
        return Err("favourites".to_string());
    }
    // player skin
    SkinStorage::set_player_skin_data(&mut a, uuid, "SelfTest", prop.clone(), now);
    let skin = a.get_player_skin_data(uuid).map_err(err)?.ok_or("player skin")?;
    if skin.property != prop {
        return Err("player skin property".to_string());
    }
    // url skin + index
    let url = "https://example.invalid/skin.png";
    SkinStorage::set_url_skin_data(&mut a, url, "ms1", prop.clone(), SkinVariant::Slim);
    SkinStorage::set_url_skin_index(&mut a, url, SkinVariant::Slim);
    if a.get_url_skin_data(url, SkinVariant::Slim).map_err(err)?.is_none()
        || a.get_url_skin_index(url).map_err(err)?.is_none()
    {
        return Err("url skin".to_string());
    }
    // custom skin
    SkinStorage::set_custom_skin_data(&mut a, "selftest", prop.clone());
    if a.get_custom_skin_data("selftest").map_err(err)?.is_none() {
        return Err("custom skin".to_string());
    }
    // mojang cache
    a.set_cached_uuid("selftest", MojangCacheData { unique_id: Some(uuid), timestamp: now });
    if a.get_cached_uuid("selftest").map_err(err)?.is_none() {
        return Err("uuid cache".to_string());
    }
    // cooldown
    let _ = CooldownStore::set(&mut a, uuid, "skin", 60, now);
    match CooldownStore::check(&mut a, uuid, "skin", false, now).map_err(err)? {
        CooldownCheckResult::OnCooldown { .. } => {}
        CooldownCheckResult::Allowed => return Err("cooldown".to_string()),
    }
    // clean up what we created
    a.remove_player_history(uuid, now);
    a.remove_player_favourite(uuid, &id);
    a.remove_player_skin_data(uuid);
    a.remove_url_skin_data(url, SkinVariant::Slim);
    a.remove_url_skin_index(url);
    a.remove_custom_skin_data("selftest");
    a.remove_cooldown(uuid, "skin");
    Ok("player,history,favourite,playerskin,url,urlindex,custom,cache,cooldown".to_string())
}

/// C1 on the real file system: a write that fails must leave the old file as it was and no
/// temporary file behind. The failure is made by a directory squatting on the temporary name and
/// by a regular file where a folder is needed.
fn storage_write_failure() -> Result<String, String> {
    use skins_core::storage::Fs;
    let dir = format!("{}/selftest/failure", data_dir());
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).map_err(err)?;
    let mut fs = RealFs::new(dir.clone());
    fs.write_atomic("good.json", b"{\"old\":true}").map_err(err)?;
    std::fs::create_dir_all(format!("{dir}/good.json.tmp")).map_err(err)?;
    if fs.write_atomic("good.json", b"{\"new\":true}").is_ok() {
        return Err("write over a squatted temporary name succeeded".to_string());
    }
    let kept = std::fs::read_to_string(format!("{dir}/good.json")).map_err(err)?;
    if kept != "{\"old\":true}" {
        return Err(format!("old file changed: {kept}"));
    }
    std::fs::write(format!("{dir}/blocker"), b"x").map_err(err)?;
    if fs.write_atomic("blocker/inside.json", b"{}").is_ok() {
        return Err("write below a regular file succeeded".to_string());
    }
    if !std::fs::metadata(format!("{dir}/blocker")).is_ok_and(|m| m.is_file()) {
        return Err("the blocking file was damaged".to_string());
    }
    let _ = std::fs::remove_dir_all(&dir);
    Ok("old file intact, no temporary file left".to_string())
}

fn limbo_world(server: &Server) -> Result<String, String> {
    match limbo_name() {
        Some(name) => {
            if server.get_world_by_name(&name).is_some() {
                Ok(format!("world={name}"))
            } else {
                Err(format!("world {name} does not exist"))
            }
        }
        None => Err("limbo world was not created".to_string()),
    }
}

fn tick_budget() -> Result<String, String> {
    let (tick, last, max, over) =
        with_sched(|s| (s.tick, s.last_tick_us, s.max_tick_us, s.ticks_over_hard_cap));
    if tick == 0 {
        return Err("the repeating task has not run".to_string());
    }
    Ok(format!("ticks={tick} lastUs={last} maxUs={max} overHardCap={over}"))
}

// ---------------------------------------------------------------------------------------------
// Network checks
// ---------------------------------------------------------------------------------------------

async fn start_network(server: &Server) {
    let Some((ua, no_conn)) = with_core(|c| (c.user_agent.clone(), c.cfg.advanced.no_connections)) else {
        report("network_setup", Err("PumpkinSkins is not initialised".to_string()));
        return;
    };
    if no_conn {
        skip("mojang_https_get", "advanced.noConnections is set");
        skip("mojang_profile_lookup", "advanced.noConnections is set");
        return;
    }
    // The console `/sr status` goes through the real command and the job system.
    crate::commands::run_console(server, skins_core::commands::Root::Sr, "status").await;
    match build_http_request(false, HttpMethod::Get, "https://api.mojang.com/", &ua, &[], None, 8_000) {
        Ok(req) => {
            PENDING.fetch_add(1, Ordering::Relaxed);
            jobs::spawn(Kind::Selftest { name: "mojang_https_get" }, Machine::Raw(Some(req)));
        }
        Err(e) => report("mojang_https_get", Err(err(e))),
    }
    if let Some(machine) = with_core(|c| ServiceCheckerMachine::new(&mut c.rng)) {
        PENDING.fetch_add(1, Ordering::Relaxed);
        jobs::spawn(Kind::Selftest { name: "sr_status" }, Machine::Status(Box::new(machine)));
    }
    PENDING.fetch_add(1, Ordering::Relaxed);
    jobs::spawn(
        Kind::Selftest { name: "mojang_profile_lookup" },
        Machine::PlayerSkin(Box::new(skins_core::storage::GetPlayerSkinMachine::new("Notch", false, true))),
    );
}

/// A selftest job finished.
pub fn on_job(name: &'static str, out: Output) {
    match (name, out) {
        ("mojang_https_get", Output::Raw(Ok(resp))) => {
            report(
                name,
                Ok(format!("status={} bytes={}", resp.status, resp.body.len())),
            );
        }
        ("mojang_https_get", Output::Raw(Err(e))) => skip(name, &e),
        ("mojang_profile_lookup", Output::PlayerSkin(Ok(Some(found)))) => {
            let signed = !found.skin_property.signature.is_empty();
            report(
                name,
                if signed {
                    Ok(format!(
                        "uuid={} value_len={} signed=true",
                        found.unique_id,
                        found.skin_property.value.len()
                    ))
                } else {
                    Err("the Mojang profile has no signature".to_string())
                },
            );
        }
        ("mojang_profile_lookup", Output::PlayerSkin(Ok(None))) => {
            report(name, Err("Notch was not found".to_string()));
        }
        ("mojang_profile_lookup", Output::PlayerSkin(Err(e))) => skip(name, &e.to_string()),
        ("sr_status", Output::Status(resp)) => {
            let good = resp.results.iter().filter(|r| r.success).count();
            if good > 0 {
                report(name, Ok(format!("services ok={good}/{}", resp.results.len())));
            } else {
                skip(name, "no service answered");
            }
        }
        (other, _) => report(other, Err("unexpected output".to_string())),
    }
    finish_one();
}

/// Page assembly and layout on the live storage (read only): the SELECT page has exactly the four
/// buttons, MAIN page 0 has the barrier, at most 36 heads and its back arrow.
fn gui_page_live() -> Result<String, String> {
    let player = Uuid::from_u128(0x5e1f_7e57_0000_4000_8000_0000_0000_0001);
    let now = now_secs();
    let (select, main) = with_core(|c| {
        crate::state::with_locales(|repo| {
            let locale = skins_core::utils::LocaleTag::english();
            let mut build = |page_type: PageType| {
                let info = gui_storage_get_page(
                    player,
                    &locale,
                    repo,
                    &c.cfg,
                    &mut c.adapter,
                    &c.recommendations,
                    &AllowAllPermissions,
                    0,
                    page_type,
                    now,
                );
                (info.skin_list.len(), create_gui_page(repo, &locale, c.cfg.messages.disable_prefix, &info))
            };
            (build(PageType::Select), build(PageType::Main))
        })
    })
    .flatten()
    .ok_or("not initialised")?;
    let keys: Vec<usize> = select.1.inventory.items.keys().copied().collect();
    if keys != [20, 22, 24, 49] || select.0 != 0 {
        return Err(format!("SELECT page slots {keys:?} with {} heads", select.0));
    }
    if select.1.inventory.rows != 6 {
        return Err("not 6 rows".to_string());
    }
    let heads = main.0;
    let inv = &main.1.inventory;
    if heads > 36 || !inv.items.contains_key(&49) || !inv.items.contains_key(&48) {
        return Err(format!("MAIN page 0: {heads} heads, slots {:?}", inv.items.keys().collect::<Vec<_>>()));
    }
    Ok(format!("select_slots=4 main_heads={heads}"))
}

/// A7: page assembly with 5 000 custom skins on an in-memory store. A GUI page is built by two
/// storage passes (permissions recorded, then resolved) plus the layout; the whole thing must
/// stay under 5 ms. Prints the measured times.
fn gui_page_5000() -> Result<String, String> {
    let player = Uuid::from_u128(0x5e1f_7e57_0000_4000_8000_0000_0000_0005);
    let cfg = Config::default();
    let mut a = FileAdapter::open(MemFs::new(), cfg.gui.clone(), now_secs()).map_err(err)?;
    for i in 0..5000u32 {
        SkinStorage::set_custom_skin_data(
            &mut a,
            &format!("custom{i:05}"),
            SkinProperty::of(
                skins_core::model::base64_encode(&format!(
                    r#"{{"textures":{{"SKIN":{{"url":"https://textures.minecraft.net/texture/{i:064x}"}}}}}}"#
                )),
                "c2ln",
            ),
        );
    }
    let now = now_secs();
    let recs = RecommendationsState::new();
    let locale = skins_core::utils::LocaleTag::english();
    let (pass, total, heads) = crate::state::with_locales(|repo| {
        let one = |a: &mut FileAdapter<MemFs>| {
            gui_storage_get_page(
                player, &locale, repo, &cfg, a, &recs, &AllowAllPermissions, 0, PageType::Main, now,
            )
        };
        // Warm up (first access builds the sorted indexes), then measure.
        let cold_start = std::time::Instant::now();
        let _ = one(&mut a);
        COLD_US.store(u64::try_from(cold_start.elapsed().as_micros()).unwrap_or(u64::MAX), Ordering::Relaxed);
        let start = std::time::Instant::now();
        let info = one(&mut a);
        let pass = start.elapsed();
        let built_start = std::time::Instant::now();
        let _built = create_gui_page(repo, &locale, cfg.messages.disable_prefix, &info);
        let layout = built_start.elapsed();
        let _ = one(&mut a);
        let second = start.elapsed();
        (pass, second.saturating_add(layout), info.skin_list.len())
    })
    .ok_or("no locales")?;
    let pass_us = pass.as_micros();
    let total_us = total.as_micros();
    if total_us > 5000 {
        return Err(format!("page assembly {total_us} us (one pass {pass_us} us) > 5000 us, heads={heads}"));
    }
    Ok(format!(
        "cold_first_pass_us={} one_pass_us={pass_us} two_passes_and_layout_us={total_us} heads={heads}",
        COLD_US.load(Ordering::Relaxed)
    ))
}

fn seeded_json() -> &'static str {
    r#"{"version":1,"skins":[{"skinName":"Vampire","skinId":"vampire","value":"v1","signature":"s1"},{"skinName":"Knight","skinId":"knight","value":"v2","signature":"s2"}]}"#
}

/// The feed machine with `api.fetchRecommendedSkins=false`: logs the Java line and finishes.
fn recommendations_disabled() -> Result<String, String> {
    let mut machine = RecommendationsMachine::new();
    let mut state = RecommendationsState::new();
    let mut fs = MemFs::new();
    let mut rng = SplitMix64::new(7);
    let step = machine.step(HttpEvent::Wake, &mut state, &mut fs, false, false, "selftest", &mut rng, 1_000);
    let logs: Vec<String> = machine.take_logs().into_iter().map(|l| l.message).collect();
    if step != HttpStep::Done(()) || logs != ["Fetching recommended skins is disabled."] {
        return Err(format!("{step:?} {logs:?}"));
    }
    Ok("done, logged".to_string())
}

/// The feed machine with a seeded `recommendations.json`: the file is loaded and the first fetch
/// is delayed by the random offset in [0, 300) s.
fn recommendations_seeded() -> Result<String, String> {
    let mut machine = RecommendationsMachine::new();
    let mut state = RecommendationsState::new();
    let mut fs = MemFs::new();
    fs.write_atomic("recommendations.json", seeded_json().as_bytes()).map_err(err)?;
    let mut rng = SplitMix64::new(11);
    let t0 = 1_000_000_i64;
    let step = machine.step(HttpEvent::Wake, &mut state, &mut fs, true, false, "selftest", &mut rng, t0);
    let HttpStep::WaitUntil { wake_at_ms } = step else { return Err(format!("{step:?}")) };
    if !(t0..t0 + 300_000).contains(&wake_at_ms) {
        return Err(format!("first fetch at +{} ms", wake_at_ms - t0));
    }
    if state.get_recommendation("vampire").is_none() || state.get_recommendation("knight").is_none() {
        return Err("the file was not loaded".to_string());
    }
    if !machine.take_logs().is_empty() {
        return Err("unexpected log lines".to_string());
    }
    Ok(format!("loaded 2, first fetch in {} s", (wake_at_ms - t0) / 1000))
}

/// The live machine: running as a job when fetching is enabled, absent when disabled.
fn recommendations_live() -> Result<String, String> {
    let enabled = with_core(|c| c.cfg.api.fetch_recommended_skins).ok_or("not initialised")?;
    let running = crate::state::with_jobs(|j| j.has_recommendations());
    if enabled != running {
        return Err(format!("fetchRecommendedSkins={enabled} but the feed job running={running}"));
    }
    Ok(format!("enabled={enabled} running={running}"))
}
