//! Start-up pipeline (plan A3, B2, B3, B5; spec05 §2 / spec09 §1 as far as it applies):
//! data folder -> config -> locales -> storage (+ migrations) -> connections.
//!
//! A failing stage logs the Java-equivalent error and stops there; the plugin stays loaded in the
//! same half-initialised state Java has (spec05 fact 14): later code checks `with_core` and
//! degrades. Nothing here panics.

use skins_core::config::{
    Config, LogLevel as CfgLevel, PostLoadLog, apply_post_load_corrections, load_notices,
};
use skins_core::connections::mineskin::{MineSkinLimiter, MineSkinSettings};
use skins_core::connections::mojang::{MojangSettings, UUID_MOJANG_NEW};
use skins_core::connections::recommendations::RecommendationsState;
use skins_core::connections::{MetricsCounter, MojangBatchScheduler, SplitMix64, plugin_user_agent};
use skins_core::messages::{BUNDLED_LOCALES, LocaleRepository};
use skins_core::storage::{
    CooldownStore, FileAdapter, Fs, LogLevel, StorageAdapter, StorageLog,
};
use skins_core::utils::RateLimitBackoff;
use tracing::{debug, error, info, warn};

use crate::fsx::RealFs;
use crate::state::{Core, state};
use crate::util::{now_ms, now_secs};

/// Forward structured storage logs to `tracing`.
pub fn forward_logs(logs: Vec<StorageLog>) {
    for log in logs {
        match log.level {
            LogLevel::Debug => debug!("{}", log.message),
            LogLevel::Info => info!("{}", log.message),
            LogLevel::Warning => warn!("{}", log.message),
            LogLevel::Severe => error!("{}", log.message),
        }
    }
}

fn log_config(logs: Vec<PostLoadLog>) {
    for log in logs {
        match log.level {
            CfgLevel::Debug => debug!("{}", log.message),
            CfgLevel::Info => info!("{}", log.message),
            CfgLevel::Warn => warn!("{}", log.message),
            CfgLevel::Error => error!("{}", log.message),
        }
    }
}

/// Load `config.yml` (B2). Returns the typed config after the post-load corrections.
///
/// The file is rewritten only when [`skins_core::config::ParseReport::needs_rewrite`] says so
/// (missing or invalid keys, an old layout, settings removed on Pumpkin), which a rendered file
/// never does. Before an existing file is rewritten it is copied to `config.yml.backup-<unix time>`;
/// if that copy cannot be written the file is left alone and the values are still used.
pub fn load_config(fs: &mut RealFs) -> Config {
    let text = match fs.read("config.yml") {
        Ok(Some(bytes)) => Some(String::from_utf8_lossy(&bytes).into_owned()),
        Ok(None) => None,
        Err(e) => {
            error!("Could not read config.yml: {e}; using the defaults");
            return Config::default();
        }
    };

    let mut cfg = match text {
        None => {
            let cfg = Config::default();
            match fs.write_atomic("config.yml", cfg.render().as_bytes()) {
                Ok(()) => info!("Created the default config.yml"),
                Err(e) => error!("Could not write config.yml: {e}"),
            }
            cfg
        }
        Some(yaml) => match Config::parse(&yaml) {
            Ok((cfg, report)) => {
                let mut backup = None;
                let mut rewrite = report.needs_rewrite;
                if report.backup_before_rewrite() {
                    let name = format!("config.yml.backup-{}", now_secs());
                    match fs.write_atomic(&name, yaml.as_bytes()) {
                        Ok(()) => backup = Some(name),
                        Err(e) => {
                            error!("Could not save a copy of config.yml as {name} ({e}); the file is not updated");
                            rewrite = false;
                        }
                    }
                }
                log_config(load_notices(&report, rewrite, backup.as_deref()));
                if rewrite {
                    match fs.write_atomic("config.yml", cfg.render().as_bytes()) {
                        Ok(()) => info!("Updated config.yml"),
                        Err(e) => error!("Could not rewrite config.yml: {e}"),
                    }
                }
                cfg
            }
            Err(e) => {
                // Rule R6: never overwrite a file that does not parse.
                let quarantine = format!("config.yml.corrupt-{}", now_secs());
                error!("config.yml is not valid YAML ({e}); moved to {quarantine}, using the defaults");
                if fs.rename("config.yml", &quarantine).is_ok() {
                    let cfg = Config::default();
                    let _ = fs.write_atomic("config.yml", cfg.render().as_bytes());
                    cfg
                } else {
                    Config::default()
                }
            }
        },
    };

    log_config(apply_post_load_corrections(&mut cfg));
    cfg
}

/// Load the locale catalogue and the custom overrides (B3, spec07 §5.1).
pub fn load_locales(fs: &mut RealFs) -> Result<LocaleRepository, String> {
    let mut repo = LocaleRepository::load_bundled().map_err(|e| e.to_string())?;

    // The repository folder is an export for admins; it is never read back.
    for (name, content) in BUNDLED_LOCALES {
        if let Err(e) = fs.write_if_needed(&format!("locales/repository/{name}"), content.as_bytes()) {
            warn!("Could not export locales/repository/{name}: {e}");
            break;
        }
    }
    let _ = fs.create_dirs("locales/custom");
    match fs.list_dir("locales/custom") {
        Ok(entries) => {
            let mut announced = false;
            for entry in entries {
                if entry.is_dir || !entry.name.ends_with(".json") {
                    continue;
                }
                if !announced {
                    info!("Found custom translations, loading...");
                    announced = true;
                }
                let path = format!("locales/custom/{}", entry.name);
                let Ok(Some(bytes)) = fs.read(&path) else {
                    warn!("Could not read {path}");
                    continue;
                };
                match repo.load_custom_json(&entry.name, &String::from_utf8_lossy(&bytes)) {
                    Ok(report) => {
                        for key in &report.unknown_keys {
                            warn!("Skipping unknown message key {key}");
                        }
                        debug!(
                            "Loaded {} custom message strings for locale {}",
                            report.loaded_count,
                            report.locale.map(|l| l.to_string()).unwrap_or_default()
                        );
                    }
                    Err(e) => warn!("Could not load {path}: {e}"),
                }
            }
        }
        Err(e) => warn!("Could not list locales/custom: {e}"),
    }
    Ok(repo)
}

/// Run the whole pipeline and publish the result into the global state.
pub fn boot(data_dir: &str) {
    let st = state();
    crate::state::set_data_dir(data_dir);
    let mut fs = RealFs::new(data_dir);

    // 1. data folder
    if let Err(e) = std::fs::create_dir_all(data_dir) {
        error!("Data folder {data_dir} is not usable: {e}");
        return;
    }

    // 1b. test-only HTTP host map (a fixture file that production folders never contain)
    if let Ok(Some(bytes)) = fs.read(crate::http::HOSTMAP_FILE) {
        let map = crate::http::parse_hostmap(&String::from_utf8_lossy(&bytes));
        warn!(
            "TEST ONLY: {} is present; HTTP requests to {:?} go to 127.0.0.1 over plain HTTP",
            crate::http::HOSTMAP_FILE,
            map.iter().map(|(h, p)| format!("{h}={p}")).collect::<Vec<_>>()
        );
        crate::http::set_hostmap(map);
    } else {
        crate::http::set_hostmap(Vec::new());
    }

    // 2. config
    let cfg = load_config(&mut fs);

    // 3. locales
    match load_locales(&mut fs) {
        Ok(repo) => *st.locales.lock().unwrap_or_else(|e| e.into_inner()) = Some(repo),
        Err(e) => {
            error!("An unexpected error occurred while starting the plugin: locales: {e}");
            return;
        }
    }

    // 4. storage (directories, migrations, indexes)
    let mut adapter = match FileAdapter::open(fs.clone(), cfg.gui.clone(), now_secs()) {
        Ok(a) => a,
        Err(e) => {
            error!("An unexpected error occurred while starting the plugin: storage: {e}");
            return;
        }
    };
    forward_logs(adapter.take_logs());
    match CooldownStore::startup_cleanup(&mut adapter, now_secs()) {
        Ok(result) => {
            if result.removed > 0 {
                debug!("Removed {} expired cooldowns", result.removed);
            }
            crate::tick::schedule_cooldown_deletions(
                result
                    .scheduled
                    .into_iter()
                    .map(|d| (d.delete_at_secs, d.owner, d.group_name))
                    .collect(),
            );
        }
        Err(e) => warn!("Cooldown cleanup failed: {e}"),
    }
    forward_logs(adapter.take_logs());

    // 5. connections
    let user_agent = plugin_user_agent(env!("CARGO_PKG_VERSION"));
    let rng = SplitMix64::new(u64::try_from(now_ms()).unwrap_or(0));
    // The recommendations file is loaded by the feed machine (`start_recommendations`), which
    // is Java's `scheduleRecommendations`.
    let recommendations = RecommendationsState::new();
    let core = Core {
        mojang: MojangSettings::from_config(&cfg, user_agent.clone()),
        mineskin: MineSkinSettings::from_config(&cfg),
        cfg,
        adapter,
        recommendations,
        backoff: RateLimitBackoff::new(),
        limiter: MineSkinLimiter::new(),
        metrics: MetricsCounter::new(),
        batch: MojangBatchScheduler::new(UUID_MOJANG_NEW, now_ms()),
        rng,
        user_agent,
    };
    *st.core.lock().unwrap_or_else(|e| e.into_inner()) = Some(core);
}

/// `/sr reload` (spec06 §4.20): `loadConfig`, then `loadLocales`, then `loadStorage`. A failing
/// stage is logged and the next one still runs.
pub fn reload() {
    let dir = crate::state::data_dir();
    let mut fs = RealFs::new(dir);
    let cfg = load_config(&mut fs);
    match load_locales(&mut fs) {
        Ok(repo) => *state().locales.lock().unwrap_or_else(|e| e.into_inner()) = Some(repo),
        Err(e) => error!("Failed to load locales: {e}"),
    }
    let adapter = match FileAdapter::open(fs.clone(), cfg.gui.clone(), now_secs()) {
        Ok(mut a) => {
            forward_logs(a.take_logs());
            Some(a)
        }
        Err(e) => {
            error!("Failed to load storage: {e}");
            None
        }
    };
    let _ = crate::state::with_core(|core| {
        core.mojang = MojangSettings::from_config(&cfg, core.user_agent.clone());
        core.mineskin = MineSkinSettings::from_config(&cfg);
        core.cfg = cfg;
        if let Some(a) = adapter {
            core.adapter = a;
        }
    });
}

/// `RecommendationsState.scheduleRecommendations()` at plugin start (spec08 §3.3): the feed
/// machine runs as a long-lived job (start-up sequence, then a fetch every 6 h). `/sr reload`
/// does not restart it, as in Java.
pub async fn start_recommendations(server: &pumpkin_plugin_api::Server) {
    if crate::state::with_core(|_| ()).is_none() {
        return;
    }
    crate::jobs::spawn_now(
        server,
        crate::jobs::Kind::Recommendations,
        crate::jobs::Machine::Recs(Box::new(
            skins_core::connections::recommendations::RecommendationsMachine::new(),
        )),
    )
    .await;
}
