# 09 — Platform, login, skin-apply layer (SkinsRestorer @ 162ed40)

Behavioural specification of the platform/login/skin-apply layer of SkinsRestorer (SR), written so it
can be re-implemented 1:1 in Rust for Pumpkin without reading the Java. Everything below is derived
from the read-only source at `.reference/skinsrestorer` (commit `162ed40`). Where NMS / Paper internals
matter for the packet-level behaviour, they were read from the decompiled Minecraft **1.21.11**
(world version 4671, protocol 774) server sources and the Paper 1.21.11 dev-bundle jar in the local
paperweight cache; those citations are marked **[NMS]** / **[Paper]** and are not SR code.

Non-Java notes for the porter are marked **Port note:** and are advisory, not part of the Java behaviour.

## 0. Path abbreviations used in citations

| Prefix | Path |
|---|---|
| `sh/` | `shared/src/main/java/net/skinsrestorer/shared/` |
| `bk/` | `bukkit/src/main/java/net/skinsrestorer/bukkit/` |
| `mv/bs/` | `multiver/bukkit/shared/src/main/java/net/skinsrestorer/bukkit/` |
| `mv/pp/` | `multiver/bukkit/paper/src/main/java/net/skinsrestorer/bukkit/` |
| `mv/via/` | `multiver/viaversion/src/main/java/net/skinsrestorer/viaversion/` |
| `mv/mp/` | `multiver/miniplaceholders/src/main/java/net/skinsrestorer/miniplaceholders/` |
| `map/<module>/` | `mappings/<module>/src/main/java/net/skinsrestorer/bukkit/mappings/` |
| `api/` | `api/src/main/java/net/skinsrestorer/api/` |
| `vel/` | `velocity/src/main/java/net/skinsrestorer/velocity/` |
| `bun/` | `bungee/src/main/java/net/skinsrestorer/bungee/` |
| `res/` | `shared/src/main/resources/` |

Key constants (verbatim):

| Constant | Value | Source |
|---|---|---|
| `SRHelpers.MESSAGE_CHANNEL` | `"sr:messagechannel"` | `sh/utils/SRHelpers.java:56` |
| `SRHelpers.DOWNLOAD_URL` | `"https://modrinth.com/plugin/skinsrestorer"` | `sh/utils/SRHelpers.java:58` |
| `SkinProperty.TEXTURES_NAME` | `"textures"` | `api/property/SkinProperty.java:33` |
| `PropertyUtils.EMPTY_SKIN` | `SkinProperty.of("", "")` | `api/PropertyUtils.java:34` |
| Update API | `https://api.github.com/repos/SkinsRestorer/SkinsRestorer/releases/latest` | `sh/update/UpdateCheckerGitHub.java:47` |
| Jar asset name | `"SkinsRestorer.jar"` | `sh/update/UpdateCheckerGitHub.java:48` |
| bStats id Bukkit / Bungee / Velocity | `1669` / `1686` / `10606` | `bk/SRBukkitAdapter.java:87`, `bun/SRBungeeAdapter.java:56`, `vel/SRVelocityAdapter.java:56` |
| JVM "already loaded" property | `"sr.jvm.loaded"` | `sh/plugin/SRPlugin.java:83` |
| Unit-test property | `"sr.unit.test"` | `sh/plugin/SRPlugin.java:82` |

There is **no** `sr:skinchange` channel in this version; the only plugin-messaging channel is
`sr:messagechannel` (grep of the whole tree: only `SRHelpers.java:56`).

Config keys referenced by this layer (defaults verbatim; full config spec belongs to the storage/config agent):

| Java constant | YAML path | Default | Source |
|---|---|---|---|
| `AdvancedConfig.DISABLE_ON_JOIN_SKINS` | `advanced.disableOnJoinSkins` | `false` | `sh/config/AdvancedConfig.java:35` |
| `AdvancedConfig.ENABLE_PAPER_JOIN_LISTENER` | `advanced.enablePaperJoinListener` | `true` | `sh/config/AdvancedConfig.java:41` |
| `AdvancedConfig.TELEPORT_REFRESH` | `advanced.teleportRefresh` | `false` | `sh/config/AdvancedConfig.java:48` |
| `AdvancedConfig.NO_CONNECTIONS` | `advanced.noConnections` | `false` | `sh/config/AdvancedConfig.java:56` |
| `LoginConfig.NO_SKIN_IF_LOGIN_CANCELED` | `login.noSkinIfLoginCanceled` | `true` | `sh/config/LoginConfig.java:31` |
| `LoginConfig.ALWAYS_APPLY_PREMIUM` | `login.alwaysApplyPremium` | `false` | `sh/config/LoginConfig.java:33` |
| `LoginConfig.OFFLINE_MODE_WARNING_ENABLED` | `login.offlineModeWarning.enabled` | `true` | `sh/config/LoginConfig.java:39` |
| `ServerConfig.RESOURCE_PACK_FIX` | `server.resourcePackFix` | `true` | `sh/config/ServerConfig.java:33` |
| `ServerConfig.DISMOUNT_PLAYER_ON_UPDATE` | `server.dismountPlayerOnSkinUpdate` | `true` | `sh/config/ServerConfig.java:38` |
| `ServerConfig.REMOUNT_PLAYER_ON_UPDATE` | `server.remountPlayerOnSkinUpdate` | `true` | `sh/config/ServerConfig.java:44` |
| `ServerConfig.DISMOUNT_PASSENGERS_ON_UPDATE` | `server.dismountPassengersOnSkinUpdate` | `false` | `sh/config/ServerConfig.java:49` |
| `ServerConfig.SOUND_ENABLED` | `server.sound.enabled` | `true` | `sh/config/ServerConfig.java:53` |
| `ServerConfig.SOUND_VALUE` | `server.sound.value` | `"ENTITY_PLAYER_TELEPORT, 0.7"` | `sh/config/ServerConfig.java:59` |
| `ServerConfig.PROXY_MODE_DETECTION` | `server.proxyMode.detection` | `AUTO` (`ENABLED`/`DISABLED`/`AUTO`) | `sh/config/ServerConfig.java:64,85-89` |
| `ServerConfig.PROXY_MODE_API` | `server.proxyMode.api` | `true` | `sh/config/ServerConfig.java:69` |
| `DevConfig.DEBUG` | `dev.debug` | `false` | `sh/config/DevConfig.java:29` |
| `StorageConfig.DEFAULT_SKINS_ENABLED` | `storage.defaultSkins.enabled` | `false` | `sh/config/StorageConfig.java:36` |
| `StorageConfig.DEFAULT_SKINS_PREMIUM` | `storage.defaultSkins.applyForPremium` | `false` | `sh/config/StorageConfig.java:37` |
| `StorageConfig.DEFAULT_SKINS` | `storage.defaultSkins.list` | (see config spec) | `sh/config/StorageConfig.java:38` |

---

## 1. Plugin lifecycle

### 1.1 Bukkit entry point

`SRBukkitBootstrap extends JavaPlugin` (`bk/SRBukkitBootstrap.java:36`), declared in
`bukkit/src/main/resources/plugin.yml` with: `name: SkinsRestorer`, `load: STARTUP`,
`softdepend: [ "ProtocolLib", "ViaVersion", "ViaBackwards", "ProtocolSupport", "MundoSK", "floodgate", "PlaceholderAPI", "MiniPlaceholders" ]`,
`api-version: 1.13`, `folia-supported: true`, authors `[ "knat", "AlexProgrammerDE", "Th3Tr0LLeR", "McLive", "DoNotSpamPls" ]`.

`onEnable()` (`bk/SRBukkitBootstrap.java:40-58`) calls `SRBootstrapper.startPlugin(...)` with:
1. shutdown-hook consumer storing the runnable into `this.shutdownHook`;
2. platform registrations: `JavaPlugin -> this`, `Server -> server`, `PluginJarProvider -> () -> getFile().toPath()`, `DownloaderClassProvider -> () -> UpdateDownloaderGithub.class` (Bukkit is the **only** platform that registers a downloader; grep shows no other registration);
3. logger `new JavaLoggerImpl(new BukkitConsoleImpl(server.getConsoleSender()), server.getLogger())`, `loggerColor = true`;
4. adapter class `SRBukkitAdapter`, platform class `SRServerPlugin`, data folder `getDataFolder()`, init class `SRBukkitInit`.

`onDisable()` (`:61-63`) runs `shutdownHook` → `SRPlugin.shutdown()` (`sh/plugin/SRPlugin.java:425-428`): `adapter.shutdownCleanup()` then every runnable in `shutdownHooks` (in list order).

### 1.2 `SRBootstrapper.startPlugin` (exact order) — `sh/plugin/SRBootstrapper.java:32-79`

1. `injector = SRHelpers.createInjector()` (`:42`).
2. Register every platform class (`:44`).
3. Register `SRLogger(isrLogger, loggerColor)` (`:46`).
4. `adapter = injector.getSingleton(adapterClass)`; register as `SRPlatformAdapter`; additionally as `SRServerAdapter` if it implements it, else as `SRProxyAdapter` if it implements that (`:48-54`). Constructing `SRBukkitAdapter` selects the scheduler (§9) and registers `SchedulerProvider` (`bk/SRBukkitAdapter.java:72-83`).
5. `srPlugin = new SRPlugin(injector, dataFolder)` (registers itself as `SRPlugin`) (`:56`, `SRPlugin.java:96-103`).
6. `injector.getSingleton(srPlatformClass)` — instantiates `SRServerPlugin` (or `SRProxyPlugin`) (`:57`).
7. Hand `srPlugin::shutdown` to the platform (`:60`).
8. `srPlugin.startup(initClass)` (`:62`).
9. Any `Throwable` in 1–8 → log `SEVERE` `"An unexpected error occurred while starting the plugin. Please check the console for more details."` with the throwable (`:64`); in unit tests rethrow as `AssertionError` (`:66-68`).
10. Afterwards, if `srPlugin != null && !srPlugin.isUpdaterInitialized()`: log `WARNING` `"Updater was not initialized, a error occurred while starting the plugin. Forcing updater to initialize."` and call `srPlugin.initUpdateCheck(UpdateCheckInit.InitCause.ERROR)`; a throwable there logs `SEVERE` `"An unexpected error occurred while initializing the updater. Please check the console for more details."` (`:71-78`). So the updater always runs, in "Error Mode" if startup failed.

Note: the plugin is **not** disabled on startup failure; it stays loaded with whatever was initialised.

### 1.3 `SRPlugin.startup(initClass)` (exact order) — `sh/plugin/SRPlugin.java:328-387`

1. If JVM system property `sr.jvm.loaded` is `true` → `logger.severe("SkinsRestorer was already loaded in this JVM. You must've used a plugin like PlugMan to reload it. This is not supported and will cause issues with the plugin! Please restart your server to reload the plugin properly.")`; else set it to `"true"` (`:329-333`).
2. Look up optional `SRServerPlugin` / `SRProxyPlugin` (`:335-336`).
3. `loadConfig()` (`:339`; §1.4).
4. Unless unit test: `registerMetrics(adapter.createMetricsInstance())` (`:341-343`; §1.7).
5. Instantiate `EventBusImpl` singleton (`:345`).
6. If server platform: `serverPlugin.checkProxyMode()` (`:347-350`; §1.5).
7. `moveOldFiles()` (`:352`): rename data-folder `Archive` → `archive` (warning `"Failed to rename Archive folder to lowercase."` on IOException, `:202-206`); then move each of `messages.yml`, `command-messages.properties`, `command.properties`, `languages` (if it exists) to `archive/<name>_<epochSecond>` with info `"Moving old file %s to archive folder."` / warning `"Failed to move old file %s to archive folder."` (`:208-229`).
8. `loadLocales()` → `MessageLoader.loadMessages()` (`:353`, `:197-199`).
9. Register API singletons: `MineSkinAPI←MineSkinAPIImpl`, `MojangAPI←MojangAPIImpl`, `CacheStorage←CacheStorageImpl`, `SkinStorage←SkinStorageImpl`, `PlayerStorage←PlayerStorageImpl` (`:356-361`).
10. `platformInit = injector.newInstance(initClass)` (`:363`).
11. `platformInit.checkPluginSupport()` (`:364`; Bukkit: §1.6.1).
12. `platformInit.initSkinApplier()` (`:366`; Bukkit: §3.1).
13. `platformInit.prePlatformInit()` (`:368`; default no-op, Bukkit does not override).
14. `serverPlugin.startupPlatform(init)` or `proxyPlugin.startupPlatform(init)`; neither → `IllegalStateException("No platform class available!")` (`:370-376`).
15. `RecommendationsState.scheduleRecommendations()` (`:378`; owned by the storage/API spec; logs `"Fetching recommended skins is disabled."` when disabled, `sh/connections/RecommendationsState.java:55-59`).
16. `runJavaCheck()` (`:380`; §1.10).
17. `initUpdateCheck(InitCause.STARTUP)` (`:382`; §1.8).
18. If not a server-in-proxy-mode: `adapter.runAsync(this::runServiceCheck)` (`:384-386`). `runServiceCheck` (`:411-419`) calls `ServiceCheckerService.checkServices()`; if `minOneServiceUnavailable()` it logs (info, verbatim):
    - `"§c[§4Critical§c] ------------------[§2SkinsRestorer §cis §c§l§nOFFLINE§r§c] -------------------------"`
    - `"§c[§4Critical§c] §cPlugin currently can't fetch new skins due to blocked connection!"`
    - `"§c[§4Critical§c] §cSee https://skinsrestorer.net/firewall for steps to resolve your issue!"`
    - `"§c[§4Critical§c] ----------------------------------------------------------------------"`

`getUserAgent()` = `"SkinsRestorer/%s (%s)".formatted(BuildData.VERSION, adapter.getPlatform())` — the platform is the enum name, e.g. `BUKKIT` (`:421-423`).

### 1.4 `loadConfig()` / `revertSettings()` — `sh/plugin/SRPlugin.java:132-195`

- First call builds a ConfigMe `SettingsManager` on `<data>/config.yml` with holders in order `CommentsConfig, MessageConfig, DatabaseConfig, CommandConfig, GUIConfig, StorageConfig, ProxyConfig, ServerConfig, LoginConfig, APIConfig, AdvancedConfig, DevConfig` and `ConfigMigratorService`; later calls `settings.reload()` (`:133-156`).
- `logger.setDebug(dev.debug || unitTest)` (`:158`).
- `revertSettings` (in-memory overrides, `:163-195`):
  1. `storage.defaultSkins.enabled` true but list empty → warn `"[Config] No DefaultSkins configured! Disabling DefaultSkins."`, set false.
  2. `DISABLED_SKINS_ENABLED` true but list empty → warn `"[Config] No DisabledSkins configured! Disabling DisabledSkins."`, set false.
  3. `RESTRICT_SKIN_URLS_ENABLED` true but list empty → warn `"[Config] No RestrictSkinUrls configured! Disabling RestrictSkinUrls."`, set false.
  4. `FORCE_DEFAULT_PERMISSIONS` true: if `adapter.supportsDefaultPermissions()` (Bukkit: always `true`, `bk/SRBukkitAdapter.java:202-204`) → debug `"Disabling enforcing default permissions"` and set false; else info `"Enforcing default permissions plugin-side due to platform limitations."`.
  5. `PER_SKIN_PERMISSIONS` true and consent string ≠ `CommandConfig.CONSENT_MESSAGE` (case-insensitive) → warn `"You must agree to the rules at '%s' in the config to use per skin permissions."` with the consent property path.
  6. `server.dismountPlayerOnSkinUpdate == false` → force `server.remountPlayerOnSkinUpdate = false`.

### 1.5 Server vs proxy mode detection — `sh/plugin/SRServerPlugin.java:45-86`, `bk/SRBukkitAdapter.java:160-182`

`checkProxyMode()`:
1. `proxyMode = checkProxy()`.
2. Delete `<data>/(README) Use proxy config for settings! (README).txt` if present (IOException → severe `"Failed to create proxy warning file"`).
3. If `proxyMode`, log info lines (verbatim, in order):
   `"-------------------------/Warning\\-------------------------"` (renders `/Warning\`),
   `"This plugin is running in PROXY mode!"`,
   `"You have to put the same config.yml on all servers and on the proxy."`,
   `"(<proxy>/plugins/SkinsRestorer/)"`,
   `"-------------------------\\Warning/-------------------------"` (renders `\Warning/`).

`checkProxy()` switches on `server.proxyMode.detection`:
- `ENABLED` → true; `DISABLED` → false;
- `AUTO` → if `<data>/enableProxyMode.txt` exists: warn `"Proxy mode files are deprecated, please use the config file instead."`, true; else if `<data>/disableProxyMode.txt` exists: same warning, false; else `serverAdapter.determineProxy()`.

Bukkit `determineProxy()` (first true wins):
1. `server.spigot().getConfig()` (live Spigot config) `settings.bungeecord` is true;
2. Spigot classes present (`org.spigotmc.SpigotConfig`) and file `spigot.yml` (relative to the CWD) exists and has `settings.bungeecord: true`;
3. `server.spigot().getPaperConfig()` has `settings.velocity-support.enabled` or `proxies.velocity.enabled` true;
4. Paper classes present and `paper.yml` (CWD) has `settings.velocity-support.enabled: true`.

Proxy-mode impact (`SRServerPlugin.startupPlatform`, `:88-138`), exact order:
1. `init.initMetricsJoinListener()` (Bukkit: default no-op).
2. `init.initPermissions()` (§8.3).
3. `init.initGUIListener()` — registers `InventoryListener` (GUI spec).
4. `init.initAdminInfoListener()` — registers `AdminInfoListener` (§2.6).
5. If **proxy mode**:
   - if `<data>/enableSkinStorageAPI.txt` exists → warn `"Proxy mode API files are deprecated, please use the config file instead."`;
   - if (that file exists **or** `server.proxyMode.api`) then: if database type ≠ `FILE` → `loadStorage()`, `registerAPI()`, `registerFloodgate()`; else warn `"Proxy mode API is enabled (server.proxyMode.api), but database storage is not set up. Configure MySQL or PostgreSQL on all servers and on the proxy and use the same settings."`;
   - `plugin.initProxyCommands()` — registers only `SRProxyCommand` (comment: "proxy-safe commands (dump and status)");
   - `init.initMessageChannel()` (§4).
6. Else (**standalone**): `loadStorage()`; `registerAPI()`; `registerFloodgate()`; `initCommands()` (registers `SRCommand`, then `SkinCommand` unless `DISABLE_SKIN_COMMAND`, `SkullCommand` unless `DISABLE_SKULL_COMMAND`, `GUICommand` unless `DISABLE_GUI_COMMAND`, `SRPlugin.java:109-125`); `init.initLoginProfileListener()` (§2).
7. `init.placeholderSetupHook()` (§5).

So: in proxy mode the backend registers **no login listener**, no `/skin` command, and listens on `sr:messagechannel`. In standalone it never registers the plugin-message channel.

`loadStorage()` (`SRPlugin.java:231-274`): choose `FileAdapter` / `PostgreSQLProvider.initPool()+PostgreSQLAdapter.init()` (info `"Connected to PostgreSQL!"`) / `MySQLProvider.initPool()+MySQLAdapter.init()` (info `"Connected to MySQL!"`); set into `AdapterReference`; then `adapter.runAsync(skinStorage::preloadDefaultSkins)`. On `SQLException | RuntimeException` → severe `"§cCan't connect to %s! Disabling SkinsRestorer."` with `file storage`/`MySQL`/`PostgreSQL` and throw `InitializeException` (aborts startup; the plugin is *not* actually disabled despite the message, see §1.2 step 9).

`registerAPI()` (`:290-294`): `SkinsRestorerProvider.setApi(SharedSkinsRestorer)` and register as `SkinsRestorer`.

Proxy platforms (`sh/plugin/SRProxyPlugin.java:29-47`) order: `loadStorage()`, `registerFloodgate()`, `registerAPI()`, `initLoginProfileListener()`, `initAdminInfoListener()`, `initCommands()`, `initMessageChannel()`, `placeholderSetupHook()`.

### 1.6 Bukkit platform init — `bk/SRBukkitInit.java`

#### 1.6.1 `checkPluginSupport()` (`:191-195`)
- `checkViaVersion()` (`:197-213`): only if **both** plugins `ViaVersion` and `ViaBackwards` are installed (`getPluginInfo` is case-insensitive on id) and either version is older than `5.0.0` → schedule async repeat (initial delay 2 s, every 60 s) logging severe `"Outdated ViaVersion/ViaBackwards found! Please update to at least ViaVersion/ViaBackwards 5.0.0 for SkinsRestorer to work again!"`.
- `checkMundoSK()` (`:215-239`): if plugin `MundoSK` present, read `<plugins>/MundoSK/config.yml`; if `enable_custom_skin_and_tablist` true → six warning lines (built from `SRChatColor`): `DARK_RED+"----------------------------------------------"`, `DARK_RED+"             [CRITICAL WARNING]"`, `RED+"We have detected MundoSK on your server with "+YELLOW+"'enable_custom_skin_and_tablist: "+DARK_RED+UNDERLINE+"true"+YELLOW+"' "+RED+"."`, `RED+"That setting is located in §e/plugins/MundoSK/config.yml"`, `RED+"You have to disable ('false') it to get SkinsRestorer to work!"`, `DARK_RED+"----------------------------------------------"`. Read failures → warn `"Could not read MundoSK config.yml to check for 'enable_custom_skin_and_tablist'!"`.

#### 1.6.2 `initSkinApplier()` (`:80-92`)
1. Register `SkinApplyBukkitAdapter ← BukkitPropertyApplier` (§3.4).
2. Register `SkinRefresher ← detectRefresh()` (§3.5).
3. `plugin.registerSkinApplier(SkinApplierBukkit, Player.class, wrapper)` → creates `SharedSkinApplier` and registers it as `SharedSkinApplier` and `SkinApplier` (`SRPlugin.java:296-301`).
4. Info `GREEN+"Running on Minecraft "+YELLOW+<SERVER_VERSION>+GREEN+"."`; `SERVER_VERSION` = `Bukkit.getBukkitVersion()` up to the first `-`, parsed as `SemanticVersion` (`bk/utils/BukkitReflection.java:51-56`).
5. If server version older than 1.8.0 → warn `YELLOW+"Although SkinsRestorer allows using this ancient version, we will not provide full support for it. This version of Minecraft does not allow using all of SkinsRestorers features due to client side restrictions. Please be aware things WILL BREAK and not work!"`.

### 1.7 bStats metrics — `sh/plugin/SRPlugin.java:303-326`, `sh/utils/MetricsCounter.java`

`createMetricsInstance()` returns a bStats `Metrics` (Bukkit id **1669**). `registerMetrics` reflects the private field `metricsBase` (failure → warn `"Failed to register metrics"`, return) and adds:

| Chart type | Chart id | Value |
|---|---|---|
| `SimplePie` | `uses_mysql` | `String.valueOf(databaseType == MYSQL)` → `"true"`/`"false"` (`MetricsCounter.java:41-44`) |
| `SimplePie` | `proxy_mode` | `String.valueOf(serverPlugin.isProxyMode())`; `null` (chart skipped) on proxies (`:46-54`) |
| `DrilldownPie` | `plugin_config` | map section → (property path → `1` if value ≠ default else `0`) for sections `Advanced, Api, Command, Database, Dev, GUI, Login, Message, Proxy, Storage, Server` (`:56-91`) |
| `AdvancedPie` | `skin_command` | for each `CommandType` (`SKIN_ROOT_HELP, SKIN_HELP, SKIN_SET, SKIN_CLEAR, SKIN_RANDOM, SKIN_SEARCH, SKIN_EDIT, SKIN_UPDATE, SKIN_URL, SKIN_UNDO, SKIN_HISTORY, SKIN_FAVOURITE, SKIN_FAVOURITES, SKIN_GUI`): key = `name().toLowerCase().replace("skin_", "")` (e.g. `root_help`, `set`, `gui`), value = counter **get-and-reset to 0** (`:93-128`) |
| `SingleLineChart` ×7 | `mineskin_calls`, `mojang_uuid`, `mojang_profile`, `elyby_uuid`, `eclipse_uuid`, `eclipse_profile`, `elyby_profile` | `collect(service)` = get-and-reset (`:130-150`) |

Counters are incremented by the API/command layers (e.g. `GUICommand.java:53` increments `SKIN_GUI`; `MojangAPIImpl`/`MineSkinAPIImpl`/`MojangBatchAPI` increment services).

**Port note:** bStats has no Pumpkin equivalent; this can be a no-op but the counters are cheap to keep.

### 1.8 Update checker

#### 1.8.1 Init — `sh/update/UpdateCheckInit.java:41-67`, `sh/plugin/SRPlugin.java:276-284`
- `initUpdateCheck(cause)` runs at most once (`updaterInitialized` flag).
- `getDownloader()`: `downloaderDisabled` = `<data>/noautoupdate.txt` **or** legacy `<data>/noupdate.txt` exists; if disabled logs info `"Auto updater was manually disabled. This is not recommended, as it will prevent the plugin from updating automatically. See why at: https://skinsrestorer.net/docs/configuration/auto-update"`. Returns empty if no `DownloaderClassProvider` is registered or disabled, else the `UpdateDownloaderGithub` singleton.
- `run(cause)`: `checkUpdate(cause.toUpdateCause(), checker, downloader, isSync=true)` (STARTUP→`STARTUP`, ERROR→`ERROR`); then `delay = 60 + random.nextInt(181)` → uniformly 60..240 **minutes** inclusive; `runRepeatAsync(checkUpdate(SCHEDULED, ..., isSync=false), delay, delay, MINUTES)`.

#### 1.8.2 Executor — `sh/update/UpdateCheckExecutor.java:32-44`
1. If `advanced.noConnections` → `printUpToDate(NETWORK_DISABLED)` and return (this happens on **every** scheduled run too, so the banner reprints every 1–4 h).
2. `isSync == true` → `adapter.runAsync(check)`; `false` → run inline (the scheduled task is already async). (The flag name is inverted relative to what it does.)

#### 1.8.3 Check — `sh/update/UpdateCheckerGitHub.java:66-116`
1. `GET` the releases-latest URL via SR `HttpClient` (`HttpType.JSON`, user agent §1.3, no extra headers, timeout `90_000` ms).
2. Status ≠ 200 → `DataRequestExceptionShared("GitHub error: %d")`.
3. Parse `GitHubReleaseInfo { tag_name, name, assets[] }`, asset `{ url, id, name, browser_download_url, digest? }` (`sh/update/model/*.java`). Null/empty assets → `"No release info found"`; no asset named exactly `SkinsRestorer.jar` → `"No jar asset found in release"`.
4. If `isVersionNewer(current, tag_name)`:
   - `plugin.setOutdated()`;
   - if an update was already downloaded this session → return silently;
   - `printUpdateAvailable(cause, tag, downloader != null)`;
   - if downloader and `downloadUpdate(asset)` returns true → `updateDownloaded = true`.
5. Else: if cause is `SCHEDULED` → return silently; otherwise `printUpToDate(cause)`.
6. `IOException | DataRequestException` → warn `"Failed to get release info from api.github.com. \n If this message is repeated a lot, please see https://skinsrestorer.net/firewall"` + debug(e).

Version comparison (`:179-181`, `api/semver/SemanticVersion.java:48-90`): `SemanticVersion.fromString` keeps characters from the start while they are digits or `.`, stops at the first other char (so `15.10.0-SNAPSHOT` → `15.10.0`), splits on `.`, `Integer.parseInt` each part, pads to ≥3 parts with zeros. `a.isNewerThan(b)` compares element-wise; returns true at the first larger component, false at the first smaller; if `a` is longer than `b` and all of `b`'s components matched → true; all equal → false. A tag starting with a non-digit (e.g. `v15.0.0`) yields an empty string → `NumberFormatException`, which is **not** caught by the checker (escapes into the scheduler).

In unit tests the current version may be overridden via system property `sr.check.version` (`:57-64`).

Banners (all `logger.info`, verbatim, `§` codes are converted to ANSI by the logger):

Header (`:151-171`):
```
§a----------------------------------------------
§a    +===================+
§a    |   SkinsRestorer   |
§a    |-------------------|
<mode line>
§a    +===================+
§a----------------------------------------------
```
`<mode line>`: cause `ERROR` → `§a    |    §cError Mode§a    |`; else, only on server platforms: proxy mode → `§a    |     §eProxy Mode§a    |`, standalone → `§a    |  §9§n§lStandalone Mode§r§a  |`; on proxies no mode line.

Footer (`:173-177`): `§a----------------------------------------------`, `§9Do you have issues? Read our troubleshooting guide: §ehttps://skinsrestorer.net/docs/troubleshooting`, `§9Want to support SkinsRestorer or receive priority support? Become a supporter: §ehttps://skinsrestorer.net/pricing`.

`printUpToDate(cause)` (`:118-131`): header; `§b    Version: §a<VERSION>`; `§b    Commit: §a<COMMIT_SHORT>`; then one of: cause `NETWORK_DISABLED` → `§c    Network connections are disabled in the SkinsRestorer config (advanced.noConnections), we will not check for updates.`; `noautoupdate.txt`/`noupdate.txt` present → `§e    The updater is disabled using noautoupdate.txt`; else `§a    This is the latest version!`; footer.

`printUpdateAvailable(cause, newVersion, hasDownloader)` (`:133-149`): first time → header; `§b    Version: §c<VERSION>`; `§b    Commit: §c<COMMIT_SHORT>`; with downloader `§b    A new version (§a<new>§b) is available! Downloading update...`; without downloader `§b    A new version (§a<new>§b) is available!` + `§e    https://modrinth.com/plugin/skinsrestorer/version/<new>`; footer. Subsequent times (flag `hasPrintedUpdateAvailableBanner`) only: `§bA new version of SkinsRestorer (§a<new>§b) is available: §ahttps://modrinth.com/plugin/skinsrestorer/version/<new>`.

#### 1.8.4 Download — `bk/update/UpdateDownloaderGithub.java:49-112`
1. `pluginFile = PluginJarProvider.get()`; `updateFolder = server.getUpdateFolderFile()` (created); target `updateFolder/<pluginFile name>`.
2. Info `"[GitHubUpdate] Downloading update..."`.
3. `HttpsURLConnection` to `browser_download_url` with header `User-Agent: <userAgent>`; status ≠ 200 → `UpdateException("Download returned status code %d")`.
4. Read all bytes. SHA-256: digest from asset `digest` only if it starts with `sha256:` (rest, stripped); if present and ≠ hex SHA-256 of the bytes → `UpdateException("Downloaded file is corrupted. SHA256 hash does not match.")`; if absent → warn `"[GitHubUpdate] SHA256 hash not found, cannot verify integrity"`; if matched → debug `"[GitHubUpdate] SHA256 hash successfully verified"`.
5. Write file. IOException → `UpdateException("Download failed", e)`.
6. Success → info `"[GitHubUpdate] Downloaded update in %dms"`, `"[GitHubUpdate] Update saved as %s"`, `"[GitHubUpdate] The update will be loaded on the next server restart"`; return true. Failure → warn `"[GitHubUpdate] Could not download update"` with exception; return false.

**Port note:** a WASM plugin cannot replace its own module; the porter will likely keep the check + banner + admin message and drop/replace the downloader (then `getDownloader()` is empty, which enables the in-game `OUTDATED` admin message, §2.6).

### 1.9 Floodgate / Bedrock — `sh/floodgate/*`, `sh/plugin/SRPlugin.java:389-393`

- `registerFloodgate()`: only if class `org.geysermc.floodgate.api.FloodgateApi` exists → `FloodgateUtil.registerListener`.
- `registerListener` (`FloodgateUtil.java:37-46`): subscribe `FloodgateListener` to Floodgate's `SkinApplyEvent` on Floodgate's event bus; info `"Floodgate skin listener registered"`; any throwable → severe `"Failed to register Floodgate skin listener (Is floodgate and SkinsRestorer up to date?)"`.
- `FloodgateListener.accept(event)` (`FloodgateListener.java:38-50`): debug `"Handling Floodgate skin apply for %s (%s)"` (`getCorrectUsername`, `getCorrectUniqueId`); `playerStorage.getSkinForPlayer(correctUuid, correctUsername, true)` (isOnlineMode = **true**, so only an explicitly set skin, or default/premium when `login.alwaysApplyPremium`); if present `event.newSkin(SkinData(value, signature))`. `DataRequestException` → warn `"Failed to get skin for %s (%s)"`.
- `FloodgateUtil.isFloodgateBedrockPlayer(uuid)` = `FloodgateApi.getInstance().isFloodgateId(uuid)`, any throwable → false (`:28-35`). Used by: offline-mode warning (§1.11) and `PlayerStorageImpl.getSkinForPlayerResult` (a Bedrock player with no set skin gets **no** skin — debug `"Player %s is a Floodgate player, not searching for java skin."`, `sh/storage/PlayerStorageImpl.java:243-246`).

**Port note:** no Floodgate on Pumpkin today; Pumpkin's own Bedrock support may later need the same "is bedrock" predicate.

### 1.10 Java version checks

`runJavaCheck()` (`sh/plugin/SRPlugin.java:395-409`): `SRHelpers.getJavaVersion()`; `<17` → three warnings (prefixed `SRChatColor.YELLOW`): `"You are running an outdated Java version, please update it to at least Java 21 (your version is %d)."`, `"SkinsRestorer no longer officially supports this version of Java, you are currently using an unsupported compatibility build."`, `"You can still use the plugin, but you may encounter issues that are not present in newer versions of Java."`; `<21` → `"Please update your Java runtime to at least Java 21 (your version is %d)."`, `"At some point in the future, SkinsRestorer will no longer be compatible with this version of Java."`; exception → warn `"Failed to parse Java version."`. **Port note:** not applicable to WASM; drop.

### 1.11 Offline-mode warning service — `sh/listeners/OfflineModeWarningService.java`

State: concurrent set `pendingWarnings: Set<UUID>`.
- `recordLogin(uuid, hasOnlineProperties)` (`:45-52`): if `hasOnlineProperties` **or** Floodgate Bedrock id → remove uuid; else add uuid. Called from `LoginProfileListenerAdapter.handleLogin` only when the login event is **not** cancelled (`LoginProfileListenerAdapter.java:45-47`), and **before** the `disableOnJoinSkins` short-circuit (so it runs even when on-join skins are disabled).
- `handleConnect(player)` (`:54-72`), steps in order:
  1. If `pendingWarnings.remove(uuid)` returned false → return.
  2. If running in proxy mode (platform type `PROXY`, or server plugin with `proxyMode`) → return.
  3. If `login.offlineModeWarning.enabled` false → return.
  4. If `playerStorage.isOfflineModeWarningDismissed(uuid)` → return (per-player flag stored in player data; set by `/skin notification ignore-cracked-client`, see 06-commands).
  5. `player.sendMessage(Message.OFFLINE_MODE_SKIN_WARNING)`.

English text (`res/locales/locale.json:143`, key `skinsrestorer.offline_mode_skin_warning`):
`<yellow>⚠</yellow> <gold>Some third-party launchers override SkinsRestorer skins.</gold> <yellow>This includes TLauncher and SKLauncher.</yellow> <gray>If you use one of these launchers, read the fix: <aqua><underlined><hover:show_text:'<gray>Click to open'><click:open_url:'https://skinsrestorer.net/docs/troubleshooting/launcher-issues'>https://skinsrestorer.net/docs/troubleshooting/launcher-issues</click></hover></underlined></aqua> <dark_gray>[<yellow><hover:show_text:'<gray>Do not show this again'><click:run_command:/skin notification ignore-cracked-client>hide</click></hover></yellow><dark_gray>]`

---

## 2. Login / join flow

### 2.1 Shared adapter — `sh/listeners/LoginProfileListenerAdapter.java:43-74`

Platform-agnostic event interface `SRLoginProfileEvent<R>` (`sh/listeners/event/SRLoginProfileEvent.java:24-36`): `hasOnlineProperties()`, `getPlayerUniqueId()`, `getPlayerName()`, `isCancelled()`, `setResultProperty(SkinProperty)`, `R runAsync(Runnable)`.

`handleLogin(event)` exact order:
1. debug `"Handling login for %s (%s)"` (name, uuid).
2. If not cancelled → `offlineModeWarningService.recordLogin(uuid, event.hasOnlineProperties())`.
3. `handleSync`: if `advanced.disableOnJoinSkins` **or** (`login.noSkinIfLoginCanceled` **and** `event.isCancelled()`) → return `null` (no skin work).
4. Return `event.runAsync(() -> { handleAsync(event).ifPresent(event::setResultProperty) })`; a `DataRequestException` is swallowed with `logger.debug(e)` (debug-level, so silent by default).

`handleAsync` (`:66-74`):
1. `adapterReference.get().migrateLegacyPlayer(name, uuid)`; `StorageAdapter.StorageException` → severe `"There was a bug while migrating a legacy player to the new format, contact us on Discord and provide this error message:"` (continues).
2. Return `playerStorage.getSkinForPlayer(uuid, name, event.hasOnlineProperties())`.

### 2.2 Skin resolution `PlayerStorageImpl.getSkinForPlayer(uuid, name, isOnlineMode)` — `sh/storage/PlayerStorageImpl.java:228-298`

(Owned by the storage spec; reproduced because the login semantics depend on it.) Steps:
1. Stored skin id for `uuid` present → resolve it via `skinStorage.getSkinDataByIdentifier`; return that property (or empty if the data is missing). **Ends here** even if resolution is empty.
2. Floodgate Bedrock uuid → empty (debug line §1.9).
3. `isOnlineMode && !login.alwaysApplyPremium` → empty (keep the Mojang skin the player already has).
4. `defaultSkins.enabled && defaultSkins.applyForPremium` → `getDefaultSkin()`.
5. `skinStorage.getPlayerSkin(name, false)` — premium skin **by the player's own name** (Mojang lookup / cache); present → return it.
6. `defaultSkins.enabled` → `getDefaultSkin()`.
7. Empty.

`getDefaultSkin()`: list empty → empty; pick the only entry or a random entry; `"<random>"` (case-insensitive) → random recommendation `SkinStorageImpl.RECOMMENDATION_PREFIX + skinId`, or warn `"No recommendations available for default skin, please ensure SkinsRestorer can reach the internet."` and empty; then `skinStorage.findOrCreateSkinData(selected)`; `DataRequestException | MineSkinException` → warn `"Failed to get default skin data for %s"`, empty.

The login flow therefore **never applies `EMPTY_SKIN`**; "no skin" means "leave the profile untouched".

### 2.3 Bukkit: which listener is registered — `bk/SRBukkitInit.java:172-183`

Only in standalone mode (§1.5):
- If `PaperPlayerJoinEvent.isAvailable()` (= `AsyncPlayerPreLoginEvent.class.getMethod("getPlayerProfile")` exists, `mv/pp/paper/PaperPlayerJoinEvent.java:36-44`) **and** `advanced.enablePaperJoinListener` → info `"Using paper join listener!"`; register `PaperPlayerJoinEvent` (and **nothing else** — the resource-pack listener is not registered on this path).
- Else register `PlayerJoinListener`; additionally, if class `org.bukkit.event.player.PlayerResourcePackStatusEvent` exists, register `PlayerResourcePackStatusListener`.

### 2.4 Paper path (pre-spawn injection) — `mv/pp/paper/PaperPlayerJoinEvent.java:46-84`

Event: `AsyncPlayerPreLoginEvent`, default priority (NORMAL), already on an async thread before the player entity exists.
- `hasOnlineProperties()` = `!event.getPlayerProfile().getProperties().isEmpty()` (any property, not only textures).
- `getPlayerUniqueId()` = `event.getUniqueId()`; `getPlayerName()` = `event.getName()`.
- `isCancelled()` = `event.getLoginResult() != ALLOWED`.
- `runAsync(r)` = `r.run()` inline (blocking the pre-login thread until storage/Mojang/MineSkin return).
- `setResultProperty(p)` = `event.getPlayerProfile().setProperty(new ProfileProperty("textures", p.value, p.signature))` — replaces any existing `textures` property in the profile that will be used to build the player.

Result: the skin is in the GameProfile before Login Success / spawn; no refresh packets, no event, no sound.

### 2.5 Spigot / non-Paper path (post-join apply) — `bk/listener/PlayerJoinListener.java:37-45`, `bk/utils/EventWrapper.java:36-69`

Event: `PlayerJoinEvent`, default priority (NORMAL), main thread, the player already exists.
- `hasOnlineProperties()` = `applyAdapter.getSkinProperty(player).isPresent()` — i.e. the profile currently contains a parseable non-empty `textures` property (`BukkitPropertyApplier.getSkinProperty`, §3.4).
- uuid/name from `event.getPlayer()`; `isCancelled()` = `false` always.
- `runAsync(r)` = `adapter.runAsync(r)`; returns null.
- `setResultProperty(p)` = `SkinApplierBukkit.applySkin(player, p)` — the **platform** applier directly, *not* `SharedSkinApplier` ⇒ fires `SkinApplyEvent` and refreshes (§3.2) but plays **no sound**.

`PlayerResourcePackStatusListener` (`bk/listener/PlayerResourcePackStatusListener.java:37-43`): on `PlayerResourcePackStatusEvent` with status `SUCCESSFULLY_LOADED` **and** `server.resourcePackFix == false` → `adapter.handleLogin(eventWrapper.wrap(event))` (full login flow again, including `recordLogin`). Note the inverted condition vs. the config comment (§Quirks Q3). A commented-out TODO in `PlayerJoinListener.java:39-43` mentions the resource-pack-before-join race; it is inactive.

### 2.6 Admin info on join — `sh/listeners/AdminInfoListenerAdapter.java:40-55`, `bk/listener/AdminInfoListener.java:36-43`

Registered in both modes. Bukkit: `PlayerJoinEvent` at priority `MONITOR` (runs after `PlayerJoinListener`). Body runs in `adapter.runAsync`:
1. If `plugin.isOutdated()` **and** `updateCheckInit.getDownloader().isEmpty()` **and** player has permission `PermissionRegistry.SR` → send `Message.OUTDATED` with placeholder `platform` = `adapter.getPlatform().getPlatformDescription()` (e.g. `Bukkit Server`). English (`res/locales/locale.json:145`): `<dark_red>Your <platform> uses an outdated version of SkinsRestorer.<newline><red>Download the latest version from Modrinth:<newline><yellow><hover:show_text:'<dark_green>Click to open'><click:open_url:'https://modrinth.com/plugin/skinsrestorer'>https://modrinth.com/plugin/skinsrestorer</click></hover>`. (Calling `getDownloader()` here re-logs the "Auto updater was manually disabled…" line on every such join.)
2. If Java version `<17` and permission `SR` → `Message.UNSUPPORTED_JAVA` with `version` and `platform` (`locale.json:146`). **Port note:** drop.
3. `offlineModeWarningService.handleConnect(player)` (§1.11).

Proxies: Bungee `ServerConnectedEvent` priority HIGH, Velocity `ServerConnectedEvent` `PostOrder.LAST` (`bun/listeners/AdminInfoListener.java:36-37`, `vel/listener/AdminInfoListener.java:35-36`).

### 2.7 Proxy login (for completeness)

- Velocity `GameProfileRequestEvent` (`vel/listener/GameProfileRequest.java:38-74`): `hasOnlineProperties = event.isOnlineMode()`, `isCancelled = false`, `runAsync = EventTask.async(r)` (event waits), `setResultProperty` = replace `textures` in the profile via `updateProfileSkin` (`vel/SkinApplierVelocity.java:63-74`).
- Bungee `LoginEvent` priority HIGH (`bun/listeners/LoginListener.java:40-83`): `hasOnlineProperties = connection.isOnlineMode()`, `isCancelled = event.isCancelled()`, `runAsync` uses `registerIntent`/`completeIntent`; `setResultProperty` → `SkinApplierBungee.applySkin(property, connection)` which fires `SkinApplyEvent` (player = `null`) and writes the `LoginResult.properties` array via reflection (replacing **all** properties with a single `textures`, `bun/SkinApplierBungee.java:47-91`). No plugin message is sent at login on either proxy.

**Port note (Pumpkin):** the Paper path (inject into the profile before spawn) is the one to copy if Pumpkin offers a pre-spawn hook on the GameProfile; otherwise use the Spigot path (apply after join + refresh, §3).

---

## 3. Skin applier

### 3.1 Layers

1. `SharedSkinApplier<P>` (`sh/api/SharedSkinApplier.java:35-66`) — the API/command-facing applier (`SkinApplier` API):
   - `applySkin(player)` → `playerStorage.getSkinForPlayer(uuid, name)` (two-arg overload = `isOnlineMode=false`, `api/storage/PlayerStorage.java:96-98`) and apply the result **or `EMPTY_SKIN`** (`:48-52`).
   - `applySkin(player, SkinIdentifier)` → `skinStorage.getSkinDataByIdentifier(id).ifPresent(applySkin)` (nothing if missing) (`:55-57`).
   - `applySkin(player, property)` → `access.applySkin(player, property)` (platform), then `soundProvider.playSound(wrapper.player(player))` (§7) (`:60-65`). Sound is played on the caller's thread immediately, before the async/sync refresh has run.
2. `SkinApplierBukkit` (`bk/SkinApplierBukkit.java`) — platform `SkinApplierAccess<Player>`.
3. `SkinRefresher` implementation chosen at startup (§3.5).

`SkinApplyEvent` (`api/event/SkinApplyEvent.java`, impl `sh/api/event/SkinApplyEventImpl.java:29-49`): `getPlayer(Class)`, `getProperty()`, `setProperty(non-null)`, `isCancelled()`, `setCancelled()`. `EventBusImpl.callEvent` (`sh/api/event/EventBusImpl.java:44-55`) first purges subscriptions whose plugin or listener weak-ref is gone, then calls every subscription (filtered by event class inside `EventSubscription`), catching throwables per listener with severe `"Error while calling event %s"` (simple class name). `subscribe(plugin, class, listener)` calls `platformAdapter.extendLifeTime(plugin, listener)` (Bukkit: registers a `ForceAliveListener(listener)` under the *subscriber's* plugin so the strong ref lives as long as that plugin's listeners, `bk/SRBukkitAdapter.java:197-199`, `bk/listener/ForceAliveListener.java:26-35` — handler on `ServerLoadEvent` MONITOR that does nothing).

### 3.2 `SkinApplierBukkit.applySkin(player, property)` — exact algorithm (`bk/SkinApplierBukkit.java:51-95`)

```
applySkin(player, property):                               // any thread
  if !player.isOnline(): return
  runAsync {                                               // async pool
    ev = SkinApplyEventImpl(player, property)
    eventBus.callEvent(ev)
    if ev.isCancelled(): return
    runSyncToPlayer(player) {                              // main thread (Folia: player's entity scheduler); comment: "delay 1 server tick so we override online-mode"
      applySkinSync(player, ev.getProperty())
    }
  }

applySkinSync(player, property):                           // main/entity thread
  if !player.isOnline(): return
  if SpigotPassengerUtil.isAvailable():                    // Entity#getPassengers exists (1.11.2+)
    passengerUtil.ejectPassengers(player)                  // §3.7
  if refresh.needsManualPropertyApply():
    applyAdapter.applyProperty(player, property)           // §3.4 (mutate GameProfile in place)
  if refresh.needsManualOtherRefresh():
    if advanced.teleportRefresh: teleportOtherRefresh(player)   // §3.6.2
    else:                        normalOtherRefresh(player)     // §3.6.1
  refresh.refresh(player, property)                        // own view, §3.5
```

`runSyncToPlayer` on plain Bukkit = `scheduler.runTask(plugin, r)` (next tick), on Folia = `player.getScheduler().run(plugin, r, null)` (`bk/SRBukkitAdapter.java:155-157`, §9).

Ordering consequence (non-Paper refreshers): others receive remove/add *before* the player gets its own respawn.

### 3.3 Proxy-mode backend path (`sh/listeners/SRServerMessageAdapter.java:44-83`)

A received `SkinUpdateV2`/`SkinUpdateV3` calls `SharedSkinApplier.applySkin(player, property)` from the async message-handler thread ⇒ same §3.2 pipeline **plus the configured sound on the backend**.

### 3.4 Property application on Bukkit — `bk/utils/BukkitPropertyApplier.java`

Static init (`:39-88`): resolve `com.mojang.authlib.GameProfile` (fallback `net.minecraft.util.com.mojang.authlib.GameProfile`), method `getProperties()` (fallback record accessor `properties()`), constructor `Property(String,String,String)` (same two packages). Failure → `ExceptionInInitializerError` (`"Failed to find GameProfile class"`, `"Failed to find getProperties method"`, `"Failed to find Property class"`).

`getGameProfile(player)` (`mv/bs/utils/SkinApplyBukkitAdapter.java:42-66`): `CraftPlayer.getHandle()`, then `getGameProfile()`, else `getProfile()`, else first non-static field of type simple-name `GameProfile` (walking superclasses); otherwise `IllegalStateException("Failed to get GameProfile from player")`.

`applyProperty(player, property)` (`:94-115`):
1. `properties` = the profile's `Multimap<String, Property>`.
2. Build a new `ImmutableMultimap` = every entry whose key ≠ `"textures"` (insertion order kept), then `("textures", new Property("textures", value, signature))` appended last.
3. Reflectively overwrite the multimap's **internal** field named `properties` (searching superclasses) with the new immutable multimap — i.e. the existing PropertyMap object is kept, its backing map swapped (required since 1.21.9+ where PropertyMap is immutable).
4. `ReflectiveOperationException` → severe `"Failed to apply skin property to player %s"`.

`getSkinProperty(player)` (`:119-134`): first value in the property multimap for which `SkinProperty.tryParse(name, value, signature)` succeeds — requires `name == "textures"`, value and signature non-null **and non-empty** (`api/property/SkinProperty.java:40-46`). Errors → severe `"Failed to get skin property from player %s"`, empty. Consequence: after applying `EMPTY_SKIN` the player reports "no skin".

Applying `EMPTY_SKIN` (`""`,`""`) writes a `textures` property with empty value and signature; the client then falls back to its default skin for that UUID.

### 3.5 Refresher selection (`bk/SRBukkitInit.java:94-169`)

```
detectRefresh():
  if unit test: return SkinRefresher.NO_OP                      // needsManual* = true, no-op refresh
  if isPaper():                                                  // Paper classes ("com.destroystokyo.paper.PaperConfig" or
                                                                 //  "io.papermc.paper.configuration.Configuration") AND
                                                                 //  server version > 1.11.2 AND CraftPlayer#refreshPlayer() declared
                                                                 //  (else debug-warn "Paper detected, but the methods are missing. Disabling Paper Refresher.")
    if plugin "ViaBackwards" or "ProtocolSupport" installed:
      debug(WARNING) "Unsupported plugin (ViaBackwards or ProtocolSupport) detected, forcing SpigotSkinRefresher"
      return selectSpigotRefresher()
    try:
      if class "com.destroystokyo.paper.profile.PlayerProfile" exists and Player#setPlayerProfile(PlayerProfile) exists:
        debug "Using ModernPaperSkinRefresher";  return ModernPaperSkinRefresher
      else: debug "Using LegacyPaperSkinRefresher"; return LegacyPaperSkinRefresher
    catch Exception e:
      severe "PaperSkinRefresher failed! (Are you using hybrid software?) Only limited support can be provided. Falling back to SpigotSkinRefresher."
  return selectSpigotRefresher()

selectSpigotRefresher():
  if plugin "ViaBackwards" installed and ViaWorkaround.shouldApplyWorkaround():
    debug "Activating ViaBackwards workaround."
    register ViaRefreshProvider = d -> try ViaWorkaround.sendCustomPacketVia(d.get())
                                       catch e -> severe "Error while refreshing skin via ViaBackwards"; false
  else register ViaRefreshProvider.NO_OP                        // always "send respawn normally"
  if server version > 1.17.1: debug "Using MappingSkinRefresher";      return MappingSkinRefresher
  else:                       debug "Using LegacySpigotSkinRefresher"; return LegacySpigotSkinRefresher
```

Refresher capability matrix:

| Refresher | `needsManualPropertyApply` | `needsManualOtherRefresh` | `refresh()` | `resendInfoPackets()` |
|---|---|---|---|---|
| `ModernPaperSkinRefresher` (`bk/refresher/ModernPaperSkinRefresher.java:30-49`) | false | false | `PaperSkinApplier.applySkin` | throws `UnsupportedOperationException("Not implemented")` (never called) |
| `LegacyPaperSkinRefresher` (`bk/refresher/LegacyPaperSkinRefresher.java:36-77`) | true | true | reflect `CraftPlayer.refreshPlayer()` then `ServerPlayer.triggerHealthUpdate()` (fallback `player.resetMaxHealth()`) | throws (would break `teleportRefresh`) |
| `MappingSkinRefresher` (`bk/refresher/MappingSkinRefresher.java`) | true | true | `mapping.accept(player, viaProvider)` | `mapping.resendInfoPackets` |
| `LegacySpigotSkinRefresher` | true | true | reflective packets (§3.5.4) | reflective remove/add |
| `NO_OP` | true | true | nothing | nothing |

#### 3.5.1 Modern Paper (`mv/pp/paper/PaperSkinApplier.java:38-51`) — the main path on Paper 1.21.x

1. `profile = player.getPlayerProfile()`; remove every property named `textures`; add `ProfileProperty("textures", value, signature)`.
2. `player.setPlayerProfile(profile)`.
3. `player.sendHealthUpdate()` (ignored if `NoSuchMethodError`) → [Paper] `ClientboundSetHealthPacket(scaledHealth, foodLevel, saturation)`.

What `CraftPlayer.setPlayerProfile` does on Paper 1.21.11 [Paper, bytecode of `CraftPlayer.setPlayerProfile`/`refreshPlayer`/`unregisterEntity`/`trackAndShowEntity`]:
1. If the player has not yet been sent the list packet (`ServerPlayer.sentListPacket == false`) → just replace `gameProfile` and return (no packets).
2. For every online player `other` with `other.canSee(this)` (includes `this` itself — `canSee` returns true for self): `other.unregisterEntity(this)` → removes `this` from `other`'s entity tracker (client gets `ClientboundRemoveEntities`) and, if both have `sentListPacket`, sends `ClientboundPlayerInfoRemovePacket([uuid])` to `other`.
3. Replace `ServerPlayer.gameProfile` with the new profile.
4. For every online `other` with `other.canSee(this)`: `trackAndShowEntity(this, newProfile.id)` → sends `ClientboundPlayerInfoUpdatePacket.createPlayerInitializing([this])` to `other`, then if `other` is not already in the tracker's `seenBy`, `TrackedEntity.updatePlayer(other)` (spawn packets: `AddEntity`, entity data, equipment, attributes, passengers…), fires `PlayerShowEntityEvent`.
5. `refreshPlayer()` on self: (a) `ClientboundRespawnPacket(createCommonSpawnInfo(level), dataToKeep=3 /*KEEP_ALL_DATA*/)`; (b) `onUpdateAbilities()` → `ClientboundPlayerAbilitiesPacket` (+ invisibility status update); (c) `connection.internalTeleport(PositionMoveRotation.of(player), emptySet)` → `ClientboundPlayerPositionPacket` with a new teleport id, no `PlayerTeleportEvent`; (d) `playerList.sendPlayerPermissionLevel(player, false)` → `ClientboundEntityEventPacket(player, 24+opLevel)` + command tree (`ClientboundCommandsPacket`); (e) `playerList.sendLevelInfo(player, level)`; (f) `playerList.sendAllPlayerInfo(player)`; (g) `ClientboundSetExperiencePacket(experienceProgress, totalExperience, experienceLevel)`; (h) for each active effect `ClientboundUpdateMobEffectPacket(entityId, effect, blend=false)`.

#### 3.5.2 Mapping refresher, newest family (1.20.2 → 26.x) — `map/mc-26-1-paper/PaperMapping26_1.java:34-78`

`accept(player, viaFunction)` (identical body in `Mapping1_20_2` … `PaperMapping26_1`, except the teleport call):
1. `serverPlayer = CraftPlayer.getHandle()`, `serverLevel = serverPlayer.level()` (`serverLevel()` before 1.21.6, `getLevel()` before 1.20).
2. `spawnInfo = serverPlayer.createCommonSpawnInfo(serverLevel)` — [NMS 1.21.11 `ServerPlayer.java:2126-2139`] fields: dimension type holder, dimension key, `BiomeManager.obfuscateSeed(level.getSeed())`, current game mode, previous game mode, `isDebug`, `isFlat`, last death location, portal cooldown, sea level.
3. `respawn = new ClientboundRespawnPacket(spawnInfo, KEEP_ALL_DATA)` (`KEEP_ATTRIBUTE_MODIFIERS=1 | KEEP_ENTITY_DATA=2 = 3`, [NMS `ClientboundRespawnPacket.java:12-14`]).
4. `resendInfoPackets(player, player)` — **to the player itself**:
   - `ClientboundPlayerInfoRemovePacket([player.uuid])`
   - `ClientboundPlayerInfoUpdatePacket.createPlayerInitializing([serverPlayer])` — actions `ADD_PLAYER, INITIALIZE_CHAT, UPDATE_GAME_MODE, UPDATE_LISTED, UPDATE_LATENCY, UPDATE_DISPLAY_NAME, UPDATE_HAT, UPDATE_LIST_ORDER` [NMS `ClientboundPlayerInfoUpdatePacket.java:43-55`]; `ADD_PLAYER` carries the profile name **and properties** (the new `textures`).
5. If `viaFunction.test(() -> ViaPacketData(uuid, world.getEnvironment().getId(), spawnInfo.seed(), spawnInfo.gameType().getId(), spawnInfo.isFlat()))` → `connection.send(respawn)`. (`NO_OP` always true.)
6. `serverPlayer.onUpdateAbilities()` → `ClientboundPlayerAbilitiesPacket` [NMS `ServerPlayer.java:1702-1707`].
7. Teleport to current location: Paper mappings (`PaperMapping1_21_10`, `PaperMapping1_21_11`, `PaperMapping26_1`) call `connection.internalTeleport(player.getLocation())`; all Spigot/older mappings call `connection.teleport(player.getLocation())` (CraftBukkit overload; the Javadoc comment in `PaperMapping1_21_10` says that is the version "paper changed to #internalTeleport"). Effect: `ClientboundPlayerPositionPacket` with incremented `awaitingTeleport` id, absolute position/rotation, zero delta [NMS `ServerGamePacketListenerImpl.java:1212-1221`]; the server then waits for the client's teleport-confirm.
8. `serverPlayer.resetSentInfo()` — [Paper bytecode] `lastSentHealth = -1.0E8f; lastSentExp = -1` (vanilla 1.21.11 only resets health) ⇒ on the next player tick the server sends `ClientboundSetHealthPacket(health, food, saturation)` and `ClientboundSetExperiencePacket` [NMS `ServerPlayer.java:669-705`]. Comment in source: "Send health, food, experience (food is sent together with health)".
9. `playerList = serverLevel.getServer().getPlayerList()`:
   - `sendPlayerPermissionLevel(serverPlayer)` → `ClientboundEntityEventPacket(player, PERMISSION_LEVEL_*)` (entity event byte 24..28 for op levels 0..4) + `server.getCommands().sendCommands(player)` (`ClientboundCommandsPacket`) [NMS `PlayerList.java:470-579`].
   - `sendLevelInfo(serverPlayer, serverLevel)` → in order: `ClientboundInitializeBorderPacket(worldBorder)`, `ClientboundSetTimePacket(gameTime, dayTime, advanceTime gamerule)`, `ClientboundSetDefaultSpawnPositionPacket(level.getRespawnData())`, if raining: `ClientboundGameEventPacket(START_RAINING, 0)`, `(RAIN_LEVEL_CHANGE, rainLevel)`, `(THUNDER_LEVEL_CHANGE, thunderLevel)`; then `ClientboundGameEventPacket(LEVEL_CHUNKS_LOAD_START, 0)`; then `tickRateManager().updateJoiningPlayer(player)` (tick rate / tick step state packets) [NMS `PlayerList.java:643-656`].
   - `sendAllPlayerInfo(serverPlayer)` → `inventoryMenu.sendAllDataToRemote()` (`ClientboundContainerSetContentPacket` for the player inventory menu incl. carried item and data slots), `resetSentInfo()` again, `ClientboundSetHeldSlotPacket(selectedSlot)` [NMS `PlayerList.java:658-662`, `AbstractContainerMenu.java:157-178`].
10. For each active effect: `ClientboundUpdateMobEffectPacket(entityId, effect, false)` (the `blend` flag `false` exists since 1.20.5; earlier two-arg ctor).

`resendInfoPackets(toResend, toSendTo)` (`:72-78`): to `toSendTo` send `ClientboundPlayerInfoRemovePacket([toResend.uuid])` then `createPlayerInitializing([toResend])`. Used for self (step 4) and by `teleportRefresh` for others.

Mapping selection (`bk/utils/MappingManager.java:31-80`): candidates (in this order) `Mapping1_18, 1_18_2, 1_19, 1_19_1, 1_19_2, 1_19_3, 1_19_4, 1_20, 1_20_2, 1_20_4, 1_20_5, 1_21, 1_21_2, 1_21_4, 1_21_5, 1_21_6, 1_21_9, PaperMapping1_21_10, PaperMapping1_21_11, SpigotMapping1_21_11, PaperMapping26_1, SpigotMapping26_1`. Inputs: Spigot API version (`org.bukkit.craftbukkit.util.ApiVersion.CURRENT.getVersionString()`), Spigot mappings hash (`server.getUnsafe().getMappingsVersion()`, absent on Paper ≥ 1.21.6), Paper `ServerBuildInfo.buildInfo().minecraftVersionId()`. All absent → no mapping. First mapping matching *any* of the three wins (API version first — "mapping for 26.1 & 26.2 is the same"). No match → severe `"Your Minecraft version (%s) is not supported by this version of SkinsRestorer! Is there a newer version available? %s If not, join our Discord server!"` (version = mapping hash, else Paper id, else `"unknown version"`; `%s` = DOWNLOAD_URL); then if system property `sr.throw-if-mapping-unsupported` → throw `IllegalStateException("Unsupported Minecraft version")`, else use `UnsupportedMapping` whose `accept` sends the player `Message.ERROR_PLAYER_REFRESH_NO_MAPPING` (`"SkinsRestorer does not support this Minecraft version. Ask the server administrator to update SkinsRestorer."`, `locale.json:79`) and does nothing else; `resendInfoPackets` no-op.

Version selector grammar (`mv/bs/mappings/MinecraftVersionSelector.java:29-159`): trimmed; empty → `IllegalArgumentException("Invalid Minecraft version selector: "+selector)`; `X+` → version has prefix X (equal length allowed); `X.*` → version has prefix X and is strictly longer; starts with `>`,`<`,`=` → whitespace-separated tokens `(<=|>=|<|>|=)(\d+(\.\d+)*)`, all must hold, missing components compare as 0; otherwise exact string equality. Non-numeric version id → no match.

Version ids per mapping (verbatim):

| Mapping | Spigot mappings hash | Paper id selector | Spigot API selector |
|---|---|---|---|
| 1_18 | `9e9fe6961a80f3e586c25601590b51ec` (1.18), `20b026e774dbf715e40a0b2afe114792` (1.18.1) | | |
| 1_18_2 | `eaeedbff51b16ead3170906872fda334` | | |
| 1_19 | `7b9de0da1357e5b251eddde9aa762916` | | |
| 1_19_1 | `4cc0cc97cac491651bff3af8b124a214` | | |
| 1_19_2 | `69c84c88aeb92ce9fa9525438b93f4fe` | | |
| 1_19_3 | `1afe2ffe8a9d7fc510442a168b3d4338` | | |
| 1_19_4 | `3009edc0fff87fa34680686663bd59df` | | |
| 1_20 | `34f399b4f2033891290b7f0700e9e47b` (1.20), `bcf3dcb22ad42792794079f9443df2c0` (1.20.1) | | |
| 1_20_2 | `3478a65bfd04b15b431fe107b3617dfc` | | |
| 1_20_4 | `60a2bb6bf2684dc61c56b90d7c41bddc` (1.20.3/1.20.4) | | |
| 1_20_5 | `ad1a88fd7eaf2277f2507bf34d7b994c` (1.20.5), `ee13f98a43b9c5abffdcc0bb24154460` (1.20.6) | | |
| 1_21 | `229d7afc75b70a6c388337687ac4da1f` (1.21), `7092ff1ff9352ad7e2260dc150e6a3ec` (1.21.1) | | |
| 1_21_2 | `ec8b033a89c54252f1dfcb809eab710a` (1.21.2), `61a218cda78417b6039da56e08194083` (1.21.3) | | |
| 1_21_4 | `60ac387ca8007aa018e6aeb394a6988c` | | |
| 1_21_5 | `7ecad754373a5fbc43d381d7450c53a5` | | |
| 1_21_6 | `164f8e872cb3dff744982fca079642b2` (1.21.6), `98b42190c84edaa346fd96106ee35d6f` (1.21.7) | `>=1.21.6 <1.21.9` | |
| 1_21_9 | `614efe5192cd0510bc2ddc5feefa155d` (1.21.9/1.21.10) | `1.21.9` | |
| PaperMapping1_21_10 | | `1.21.10` | |
| PaperMapping1_21_11 | | `1.21.11` | |
| SpigotMapping1_21_11 | `e3cd927e07e6ff434793a0474c51b2b9` | | |
| PaperMapping26_1 | | `26.1+`, `26.2+`, `26.3+` | |
| SpigotMapping26_1 | `e8ece90188c951d866bd2fffc52c803e` (26.1) | | `26.2+`, `26.3+` |

(Sources: each `map/<module>/*.java`, `getSpigotMappingVersions`/`getPaperMinecraftVersionIds`/`getSpigotApiVersions`.)

#### 3.5.3 What changed per version family (mapping diffs)

| Family | Respawn packet construction | Player info packets | Teleport | Effects ctor |
|---|---|---|---|---|
| 1.18 (`Mapping1_18.java:37-88`) | `new ClientboundRespawnPacket(level.dimensionType(), level.dimension(), BiomeManager.obfuscateSeed(level.getSeed()), gameMode, previousGameMode, isDebug, isFlat, true /*keep all player data*/)`; Via data from `respawn.getSeed()`, `getPlayerGameType().getId()`, `isFlat()` | `ClientboundPlayerInfoPacket(REMOVE_PLAYER, [sp])` + `(ADD_PLAYER, [sp])` | `connection.teleport(location)` | `(id, effect)` |
| 1.18.2 | `dimensionTypeRegistration()` instead of `dimensionType()` | same | same | same |
| 1.19 | `dimensionTypeId()`; extra trailing arg `serverPlayer.getLastDeathLocation()` | same | same | same |
| 1.19.1 | same as 1.19 | packets built inline (same content) | sends raw `ClientboundPlayerPositionPacket(x, y, z, yaw, pitch, emptySet, 0, false)` (teleport id **0**, no pending-teleport bookkeeping) | same |
| 1.19.2 | same | back to `resendInfoPackets` | back to `connection.teleport` | same |
| 1.19.3 / 1.19.4 | `ClientboundRespawnPacket.KEEP_ALL_DATA` replaces `true` | `ClientboundPlayerInfoRemovePacket([uuid])` + `ClientboundPlayerInfoUpdatePacket.createPlayerInitializing([sp])` | same | same |
| 1.20 / 1.20.1 | `serverLevel()`; extra trailing arg `getPortalCooldown()` | same | same | same |
| 1.20.2 … 1.21.5 | `new ClientboundRespawnPacket(createCommonSpawnInfo(level), KEEP_ALL_DATA)`; Via data from `spawnInfo` | same | same | 1.20.5+: `(id, effect, false)` |
| 1.21.6 / 1.21.9 | `serverPlayer.level()` | same | same | same |
| Paper 1.21.10 / 1.21.11 / 26.x | same | same | `connection.internalTeleport(location)` | same |
| Spigot 1.21.11 / 26.x | same | same | `connection.teleport(location)` | same |

All mapping families use the same step order: build respawn → resend info (self) → (Via-gated) respawn → abilities → teleport → `resetSentInfo` → permission level → level info → all player info → effects. None send anything to *other* players (that is §3.6). None re-send XP explicitly (relies on `resetSentInfo`), none OP-toggle.

#### 3.5.4 Legacy Spigot refresher (≤ 1.17.1) — `bk/refresher/LegacySpigotSkinRefresher.java:116-249`

Reflection-based; summary of order: compute respawn packet (per-version constructor cascade 1.8 → 1.16.2, using `SRHelpers.hashSha256ToLong(String.valueOf(world.getSeed()))` as the hashed seed for 1.15+, previous gamemode = first `EnumGamemode` field of `PlayerInteractManager` that is not the current one, `true` as keep-data flag); position packet (1.17+: `(x,y,z,yaw,pitch,emptySet,0,false)`, 1.9–1.16.5: `(…,emptySet,0)`, 1.8: `(…,emptySet)`, 1.7: `(…,false)`); held-slot packet with `getHeldItemSlot()`; then: `resendInfoPackets(player, player)` (remove + add via `PacketPlayOutPlayerInfo` enum actions; 1.7 fallback by tab-list name with ping 9999/real); Via-gated respawn; `updateAbilities()`; send position; send held slot; `CraftPlayer.updateScaledHealth()`; `player.updateInventory()`; `triggerHealthUpdate()`; **`OPRefreshUtil.refreshOP(player, adapter)`** (§3.8). TODO comments: "Resend potion effects", "Send proper permission level instead of this workaround". Any `ReflectiveOperationException` → severe `"Failed to refresh skin for player %s because of %s (more info in debug)"` (exception simple name) + debug(e).

### 3.6 How *other* players see the new skin

Only when `refresh.needsManualOtherRefresh()` (all refreshers except Modern Paper; Modern Paper does it inside `setPlayerProfile`, §3.5.1).

`getSeenByPlayers(player)` (`bk/SkinApplierBukkit.java:104-111`): all online players (MultiPaper: `MultiLib.getAllOnlinePlayers()` across instances; any throwable → `server.getOnlinePlayers()`), excluding the player itself (by UUID), keeping only `other.canSee(player)`.

#### 3.6.1 Normal (`advanced.teleportRefresh=false`, default) — `:97-128`
For each `other`: `other.hidePlayer(plugin, player)` then `other.showPlayer(plugin, player)` (fallback to the deprecated plugin-less overloads on `NoSuchMethodError`). On CraftBukkit this sends to `other`: entity removal + `PlayerInfoRemove`, then `PlayerInfoUpdate(createPlayerInitializing)` + re-tracking (spawn) — i.e. full despawn/respawn of the player entity on other clients. Fires `PlayerHideEntityEvent`/`PlayerShowEntityEvent` on Paper.

#### 3.6.2 Teleport refresh (`advanced.teleportRefresh=true`) — `:130-148`
1. For each `other`: `refresh.resendInfoPackets(player, other)` (remove + add info only, no despawn).
2. `location = player.getLocation()`; teleport the player to `(0,0,0)` in the **first world that is not the player's world** (or the same world if only one world) — triggers vanilla dimension change / chunk unload, which makes other clients re-spawn the entity.
3. Teleport back to `location`.
(Comment: workaround for "broken vanish support", "Arclight is one platform that can require this workaround".) With Legacy/Modern Paper refreshers `resendInfoPackets` throws `UnsupportedOperationException`.

### 3.7 Vehicle / passenger handling — `mv/pp/spigot/SpigotPassengerUtil.java:43-67`

Runs at the start of `applySkinSync`, before any packet:
1. `vehicle = player.getVehicle()`; if `server.dismountPlayerOnSkinUpdate` and vehicle ≠ null → `vehicle.removePassenger(player)`; and if `server.remountPlayerOnSkinUpdate` → `runSyncToEntityDelayed(player, 1 tick) { if vehicle.isValid(): vehicle.addPassenger(player) }` (comment: "delayed to next tick to allow the accepter to propagate if necessary (IE: Paper's health update)").
2. If `server.dismountPassengersOnSkinUpdate` and the player has passengers → `player.removePassenger(p)` for each (not remounted).

`isAvailable()` = `Entity.class.getMethod("getPassengers")` exists.

### 3.8 OP refresh — `bk/utils/OPRefreshUtil.java:39-48`

Only used by `LegacySpigotSkinRefresher`. If `player.isOp()` → `runSyncToPlayer { player.setOp(false); player.setOp(true); }` (forces CraftBukkit to resend the permission-level entity event + command tree; comment: fixes command blocks no longer working after a skin change; "NOT A OP EXPLOIT"). Mapping and Paper refreshers instead call `sendPlayerPermissionLevel` directly.

### 3.9 ViaVersion / ViaBackwards workaround — `mv/via/ViaWorkaround.java:32-58`

Active only on the Spigot-refresher path when ViaBackwards is installed **and** `Via.getManager().getProtocolManager().getServerProtocolVersion().lowestSupportedProtocolVersion() >= 1.16`.
`sendCustomPacketVia(data)`:
1. `conn = Via connection for data.playerId`; if null or client protocol ≥ 1.16 → return **true** (caller sends the normal respawn).
2. Otherwise (pre-1.16 client): build a 1.15 `RESPAWN` packet directly into Via's pipeline: `INT dimensionId` (Bukkit environment id: NORMAL 0, NETHER −1, THE_END 1), `LONG seed` (from spawnInfo, i.e. obfuscated seed), `UNSIGNED_BYTE gamemodeId`, `STRING levelType` = `"flat"` if flat else `"default"`; `packet.send(Protocol1_16To1_15_2.class)`; return **false** (caller must not send the normal respawn). Comment: "ViaBackwards double-sends the respawn packet when its dimension ID matches the current world's." Exceptions → `RuntimeException` → caught in `SRBukkitInit` → severe `"Error while refreshing skin via ViaBackwards"`, returns false (respawn skipped).

**Port note:** irrelevant for Pumpkin (no Via); keep the hook point if Pumpkin ever proxies old protocols.

### 3.10 Resource-pack listener / force-alive listener

- Resource pack: §2.5 (only on the non-Paper join path; only `SUCCESSFULLY_LOADED`; only when `server.resourcePackFix` is **false**).
- ForceAlive: §3.1 (lifetime pinning for API event subscribers; no behaviour).

### 3.11 `getSkinProperty(SRPlayer)` (`bk/SRBukkitAdapter.java:243-245`)

= `BukkitPropertyApplier.getSkinProperty(player)` (§3.4). Used by placeholders, MiniPlaceholders, `/skin` info commands (06-commands), proxy-mode checks.

---

## 4. Proxy mode messaging (`sr:messagechannel`)

### 4.1 Transport and encoding

- One bidirectional channel `sr:messagechannel`.
  - Backend: `registerOutgoingPluginChannel` + `registerIncomingPluginChannel(..., ServerMessageListener)` only in proxy mode (`bk/SRBukkitInit.java:287-291`). Backend → proxy send: `player.sendPluginMessage(plugin, "sr:messagechannel", bytes)` (`bk/wrapper/WrapperPlayer.java:71-73`), i.e. a serverbound-from-backend custom payload on that player's connection.
  - Velocity: `getChannelRegistrar().register(MinecraftChannelIdentifier.from("sr:messagechannel"))`; proxy → backend send: `player.getCurrentServer().sendPluginMessage(channel, bytes)`, dropped if the player is inactive or has no server (`vel/SRVelocityInit.java:71-74`, `vel/wrapper/WrapperPlayer.java:62-73`).
  - Bungee: `proxy.registerChannel(...)`; send `player.getServer().sendData(channel, bytes)`, dropped if disconnected/no server (`bun/SRBungeeInit.java:65-68`, `bun/wrapper/WrapperPlayer.java:54-65`).
- Byte encoding = `java.io.DataOutputStream` (big-endian) (`sh/codec/SROutputWriter.java`, `sh/utils/ByteBufWriter.java:27-34`):
  - `String` = `writeUTF`: u16 big-endian byte length + **Java modified UTF-8** (NUL encoded as `C0 80`, supplementary chars as surrogate pairs, 3 bytes each); max 65535 encoded bytes.
  - `int` = i32 BE; `long` = i64 BE; `boolean` = 1 byte (0/1, reader treats any non-zero as true).
  - `UUID` = msb i64 + lsb i64.
  - `Optional<T>` = boolean present + T if present.
  - `List<T>` = i32 count + elements.
  - `Map<K,V>` = i32 count + (K,V)* (read into insertion-ordered map).
  - "Network id" enums/types = String id; unknown id on read → the designated default/unknown variant (`sh/codec/NetworkCodec.java:184-206`).
  - `compressed()` = GZIP stream wrapping a nested DataOutputStream; it consumes the rest of the outer stream on read (`:276-295`).
- Message frame: `String channelType` + type-specific payload (`SRServerPluginMessage.java:30-36`, `SRProxyPluginMessage.java:29-35`).

### 4.2 Proxy → backend (`SRServerPluginMessage`)

| Type id (verbatim) | Payload fields in order | Backend handling (`sh/listeners/SRServerMessageAdapter.java:52-81`) |
|---|---|---|
| `openGUI` | `SRInventory` **gzip-compressed**: `int rows`, `String titleJson`, `Map<int slot, Item>`; `Item` = `String materialType` (`dirt`/`skull`/`arrow`/`barrier`/`bookshelf`/`ender_eye`/`enchanting_table`, default `dirt`), `String displayNameJson`, `List<String loreJson>`, `Optional<String textureHash>`, `boolean enchantmentGlow`, `Map<String clickType (left/right/shift_left/other, default other), ClickEventAction>`; `ClickEventAction` = `List<GUIAction>` (see 4.3) + `boolean closeInventory` (`sh/gui/SRInventory.java:32-100`) | `serverAdapter.openGUI(player, inventory)` (GUI spec 08) |
| `SkinUpdateV2` | `String value`, `String signature` | once per JVM (static `RunOnce`) warn `"The proxy is running an outdated version of SkinsRestorer. Please update the proxy to the latest version. https://modrinth.com/plugin/skinsrestorer"`; then `SharedSkinApplier.applySkin(player, property)` |
| `skinUpdateV3` | `String value`, `String signature`, `Optional<AckPayload>`; `AckPayload` = `UUID ackId`, `String proxySrVersion` | `SharedSkinApplier.applySkin(player, property)`; then if ack present: if `BuildData.VERSION.equalsIgnoreCase(proxySrVersion)` debug `"Proxy version %s matches server version %s."` else warn `"The proxy is running a different version of SkinsRestorer (%s) than this server (%s). Make sure both proxy and server run the latest version of SkinsRestorer. %s"`; **always** reply `ack` (4.3) with the same `ackId` and the backend version |
| `giveSkull` | `String displayNameJson`, `String textureHash` | `serverAdapter.giveSkullItem(player, payload)` (§6) |
| `unknown` / any unrecognised id | none | warn `"Received unknown channel payload from proxy (Make sure the server and proxy are running the same version of SkinsRestorer) https://modrinth.com/plugin/skinsrestorer"` |

Backend receive path: `ServerMessageListener.onPluginMessageReceived(channel, player, bytes)` → `SRServerMessageAdapter.handlePluginMessage` (`bk/listener/ServerMessageListener.java:36-58`): ignore if channel ≠ `sr:messagechannel`; otherwise decode and dispatch **inside `runAsync`** (decode errors are therefore uncaught exceptions on the async pool). No sender validation on the backend (any client could forge a payload on this channel if the proxy forwards it — the proxy side blocks that, see 4.4).

When the proxy sends: `skinUpdateV3` from the proxy `SkinApplier.applySkin(player, property)` (commands, API, GUI actions) — **not** at login (`vel/SkinApplierVelocity.java:45-61`, `bun/SkinApplierBungee.java:137-149`). `openGUI` from `SRProxyAdapter.openGUI` and `giveSkull` from `SRProxyAdapter.giveSkullItem` (`sh/plugin/SRProxyAdapter.java:26-36`). `SkinUpdateV2` is no longer sent by this version (decode-only).

### 4.3 Backend → proxy (`SRProxyPluginMessage`)

| Type id | Payload | Proxy handling (`sh/listeners/SRProxyMessageAdapter.java:52-63`) |
|---|---|---|
| `guiActionList` | `List<GUIAction>`; `GUIAction` = `String actionType` + body: `openPage` → `int page`, `String pageType` (`select`/`main`/`history`/`favourites`, default `select`); `clearSkin` → none; `setSkin` / `addFavourite` / `removeFavourite` → `SkinIdentifier` = `String identifier`, `Optional<String variant>` (`classic`/`slim`, unknown → `classic`), `String skinType` (`player`/`url`/`custom`, unknown → `custom`); `unknownAction` → none (`sh/codec/SRProxyPluginMessage.java:68-233`, `sh/codec/BuiltInCodecs.java:49-66`, `sh/gui/PageType.java:30-42`) | `GUIActionListener.handle(player, actions)` per action (`sh/listeners/GUIActionListener.java:44-62`): `openPage` → `adapter.openGUI(player, sharedGUI.createGUIPage(player, guiStorage.getGUIPage(player, page, type)))`; `clearSkin` → `commandManager.execute(player, "skin clear")`; `setSkin` → `commandManager.execute(player, "skin set \"<identifier>\"")`; `addFavourite` → `playerStorage.addFavourite(uuid, FavouriteData.of(epochSecond, id))`; `removeFavourite` → `playerStorage.removeFavourite(uuid, id)`; unknown → warn `"Received unknown action payload from server (Make sure the server and proxy are running the same version of SkinsRestorer) https://modrinth.com/plugin/skinsrestorer"` |
| `ack` | `UUID ackId`, `String serverSrVersion` | `ProxyAckTracker.receivedAck` |
| `unknownChannel` / unrecognised | none | warn `"Received unknown channel payload from server (Make sure the server and proxy are running the same version of SkinsRestorer) https://modrinth.com/plugin/skinsrestorer"` |

The backend sends `guiActionList` from its GUI click handler in proxy mode (GUI spec 08) and `ack` as above.

### 4.4 Proxy-side filtering and ACK tracking

`SRProxyMessageAdapter.handlePluginMessage` (`:38-64`): ignore if already cancelled or channel ≠ `sr:messagechannel`; if the sender is **not** a backend server connection or the receiver is not a proxy player → cancel (Velocity: `ForwardResult.handled()`) and stop (prevents clients injecting messages); otherwise process async. Note the message is **not** cancelled in the valid case, so it is also forwarded to the client by the proxy.

`ProxyAckTracker` (`sh/utils/ProxyAckTracker.java:40-96`), per backend *server name*:
- `shouldAckPayload(player)`: no current server → empty; server in `verifiedServers` → debug `"Backend server '%s' already verified. Skipping ACK payload."`, empty; else new random `ackId`, debug `"Sending ACK payload to player '%s' with ACK id %s to backend server '%s'"`, schedule `handleProxyServerState(server)` after **30 s**, return `AckPayload(ackId, proxyVersion)`.
- `handleProxyServerState(server)`: verified → debug; already broken → debug; else increment NACK count; when it reaches **3** → warn `"Backend server '%s' does likely not have SkinsRestorer installed or is not responding to ACK messages. Please make sure that the server has SkinsRestorer installed and is running the latest version. https://modrinth.com/plugin/skinsrestorer"`, mark broken, reset count; else debug `"Backend server '%s' did not respond to ACK message in time. This may indicate that the server is not running SkinsRestorer or is not responding to ACK messages."`.
- `receivedAck(player, ackId, version)`: debug `"Received ACK from player '%s' with ACK id %s"`; resolves the server from the player's **current** server (ackId is not matched against pending ids); first ack marks the server verified and compares versions: equal (ignore case) → debug `"Backend server '%s' is verified with SkinsRestorer version %s."`, else warn `"Backend server '%s' is running a different version of SkinsRestorer (%s) than this proxy (%s). Make sure both server and proxy run the latest version of SkinsRestorer. %s"`.

Note the NACK check counts every 30-s timeout of an unverified server even if the ack arrived for a *different* ackId; once verified it never re-checks.

Other proxy-side warning: `SRProxyPluginSupportChecker` (`sh/plugin/SRProxyPluginSupportChecker.java:32-38`) warns if plugin `ViaVersion` is installed on the proxy: `"ViaVersion is installed on the proxy. You should not run ViaVersion or other Via* plugins on your proxy, because this can cause issues with skin refreshing. Install Via* plugins only on all backend servers, never on the proxy."`.

**Port note:** Pumpkin as a backend behind Velocity/Bungee needs: channel `sr:messagechannel`, a Java-modified-UTF-8 `readUTF`/`writeUTF` codec, GZIP for `openGUI`, and must reply `ack`.

---

## 5. Placeholder expansions

### 5.1 PlaceholderAPI (`bk/hooks/SRPlaceholderAPIExpansion.java`)

Registered in `placeholderSetupHook` (both modes) if plugin `PlaceholderAPI` is present; info `"PlaceholderAPI expansion registered!"`; throwable → severe `"Failed to load PlaceholderAPI expansion! Please check if both SkinsRestorer and PlaceholderAPI are up-to-date."` (`bk/SRBukkitInit.java:295-306`).

Identifier `skinsrestorer` (placeholders are `%skinsrestorer_<params>%`), author = `String.join(", ", authors)`, version = plugin.yml version, `persist() = true`. `onRequest(offlinePlayer, params)` (`:67-153`), `params` lower-cased (`Locale.ROOT`) first; `ERROR_MESSAGE = "Error"`:

| `params` prefix | Behaviour |
|---|---|
| `skin_name*` | null player → `Error`. `SkinsRestorerProvider.get().getPlayerStorage().getSkinIdOfPlayer(uuid)` present → its identifier string (for any `skin_name…`). Else suffix after `skin_name_`: `or_empty` → `""`; `or_player_name` → `offlinePlayer.getName()`; anything else (incl. bare `skin_name`) → `Error`. |
| `texture_url*` | null player → `Error`. Current properties: online `Player` → `BukkitPropertyApplier.getSkinProperty(player)` (what the player is wearing now); offline → `playerStorage.getSkinForPlayer(uuid, name)` (two-arg, i.e. isOnlineMode=false ⇒ may hit Mojang). Present → `PropertyUtils.getSkinTextureUrl(property)` (decoded `textures.SKIN.url`). Else suffix after `texture_url_`: `or_empty` → `""`; `or_steve` → URL of `HardcodedSkins.STEVE`; `or_alex` → URL of `HardcodedSkins.ALEX`; else `Error`. `DataRequestException` → severe `"Failed to get skin data of player %s"` (uuid) → `Error`. |
| `texture_id*` | Same as `texture_url` but returns `PropertyUtils.getSkinTextureHash` (last path segment of the URL); suffix `texture_id_` with `or_empty`/`or_steve`/`or_alex`. |
| anything else | `null` (PAPI leaves the placeholder untouched). |

Because matching uses `startsWith`, e.g. `skin_name_foo` returns the skin id when one is set (suffix only matters on fallback).

### 5.2 MiniPlaceholders (`mv/mp/SRMiniPlaceholdersAPIExpansion.java:44-112`)

Registered on Bukkit if plugin `MiniPlaceholders` exists (Velocity: plugin id `miniplaceholders`); info `"MiniPlaceholders expansion registered!"`; throwable → severe `"Failed to load MiniPlaceholders expansion! Please check if both SkinsRestorer and MiniPlaceholders are up-to-date."`. Expansion name `skinsrestorer`, version `BuildData.VERSION`, author `"SRTeam"`. Audience placeholders (tags `<skinsrestorer_…>`), all outputs `Tag.preProcessParsed(text)` or `Tags.EMPTY_TAG`:

| Name | Output |
|---|---|
| `skin_name_or_empty` | stored skin id or empty |
| `skin_name_or_player_name` | stored skin id or player name |
| `texture_url_or_empty` / `_or_steve` / `_or_alex` | URL of `adapter.getSkinProperty(player)` (current profile, never storage) or empty / Steve URL / Alex URL |
| `texture_id_or_empty` / `_or_steve` / `_or_alex` | hash variant of the above |

There is no bare `skin_name`, `texture_url`, `texture_id` placeholder in MiniPlaceholders.

---

## 6. Skulls — `bk/utils/SkullUtil.java:34-51`, `bk/SRBukkitAdapter.java:138-148`

`giveSkullItem(player, payload{displayName: ComponentString json, textureHash})`:
1. `itemStack = XMaterial.PLAYER_HEAD.parseItem()`.
2. `SkullUtil.setSkull(itemStack, server, textureHash)`:
   - Primary: `profile = server.createPlayerProfile(UUID.nameUUIDFromBytes(hash.getBytes(UTF_8)))` (type-3 MD5 name-based UUID of the hash string, **no name**); `profile.getTextures().setSkin(new URL("https://textures.minecraft.net/texture/" + hash))`; `skullMeta.setOwnerProfile(profile)`; apply meta. (Bukkit serialises this into the `minecraft:profile` component as a `textures` property whose value is base64 JSON `{"textures":{"SKIN":{"url":"https://textures.minecraft.net/texture/<hash>"}}}` without signature.)
   - Fallback on any throwable: `XSkull.of(item).profile(Profileable.of(ProfileInputType.typeOf(hash), hash)).apply()` (`NullPointerException("Unknown input")` if the type cannot be detected).
3. Set display name = `BukkitComponentHelper.toLegacy(displayName)` (legacy §-string conversion of the JSON component).
4. `player.getInventory().addItem(itemStack)` — overflow items are silently discarded (return value ignored). Runs on the caller's thread (no scheduler hop).

The GUI uses the same `setSkull` for every item with a `textureHash` (`bk/gui/BukkitGUI.java:54`).

**Port note:** on 1.21+ build a `minecraft:player_head` with a `minecraft:profile` component: id = `UUID.nameUUIDFromBytes(hash)` (Java v3 UUID), properties `[{name:"textures", value: base64({"textures":{"SKIN":{"url":"https://textures.minecraft.net/texture/<hash>"}}})}]`.

---

## 7. Sound parsing and playback

### 7.1 `SoundParser.parse(String)` — `sh/sound/SoundParser.java:134-196`

Constants: `DEFAULT_VOLUME = 1.0F`, `DEFAULT_PITCH = 1.0F`, default category `"MASTER"`; `NAMESPACED_SOUND_PATTERN = (?<namespace>[a-z0-9._-]+):(?<key>[a-z0-9/._-]+)` is declared but unused (`:26-28`).

Algorithm:
1. `null`, `""`, or `"none"` (case-insensitive) → return `null`.
2. Remove **all** spaces, then `split(',')` with this custom splitter (`:37-65`): empty fields between consecutive separators and leading separators are dropped; a trailing separator yields one final empty field (e.g. `"a,"` → `["a",""]`, `"a,,0.5"` → `["a","0.5"]`).
3. `name = split[0]`; leading `~` → `publicSound = true`, strip it; else false.
4. `name` empty → `IllegalArgumentException("No sound name specified: " + sound)`.
5. If `name` contains `@`: `category = name[..@].toUpperCase(ENGLISH)`, `soundName = name[@+1..]`; else `soundName = name`.
6. `soundName` empty → `IllegalArgumentException("No sound name specified: " + name)`.
7. `record.withSound(soundName.toUpperCase(ENGLISH))` — `withSound` then **lower-cases** it (`:108-110`), so the stored sound is lower-case (test: `"block.note_block.pling"` stays `"block.note_block.pling"`; default `ENTITY_PLAYER_TELEPORT` becomes `entity_player_teleport`).
8. `split[1]` → volume `Float.parseFloat`, error `NumberFormatException("Invalid number '<v>' for sound volume '<sound>'")`; `split[2]` → pitch (`… for sound pitch …`); `split[3]` → seed `Long.parseLong` (`… for sound seed …`). Further fields ignored.

Examples (from `test/src/test/java/net/skinsrestorer/sound/SoundParserTest.java`): `"~records@block.note_block.pling,0.8,1.5,99"` → category `RECORDS`, sound `block.note_block.pling`, volume 0.8, pitch 1.5, seed 99; `"category@"` → IllegalArgumentException.

### 7.2 Playback — `bk/utils/SoundUtil.java:38-59`

`playSound(player)` (called by `SharedSkinApplier` after every API/command apply):
1. `server.sound.enabled` false → return.
2. Parse `server.sound.value`; `null` (empty / `none`) → warn `"Invalid sound value in config: %s"` and return. Parse **exceptions are not caught** (propagate to the caller — the command or message handler).
3. debug `"Playing sound for player: %s"`.
4. XSeries: sound = `XSound.of(recordSound).orElseThrow()` (XSeries name matching: enum-style names like `ENTITY_PLAYER_TELEPORT` or namespaced keys; unknown → `NoSuchElementException`), category = `XSound.Category.valueOf(category)` (e.g. `MASTER`, `RECORDS`), volume, pitch; `publicSound` and `seed` are **ignored**; played **only to that player** at the player's location (`soundPlayer().forPlayers(p).play()`).

Default effect: `minecraft:entity.player.teleport`, category master, volume 0.7, pitch 1.0. Proxies use `SoundProvider.NoopSoundProvider`.

**Port note:** map enum-style names to namespaced keys by lower-casing and replacing `_` with `.` only where XSeries would (XSeries has a hand-maintained table; e.g. `ENTITY_PLAYER_TELEPORT` → `entity.player.teleport`, `BLOCK_NOTE_BLOCK_PLING` → `block.note_block.pling`); accept already-namespaced keys directly.

---

## 8. Platform adapter contracts

### 8.1 `SRPlatformAdapter` (`sh/plugin/SRPlatformAdapter.java:39-110`) and the Bukkit implementation (`bk/SRBukkitAdapter.java`)

| Method | Contract | Bukkit implementation |
|---|---|---|
| `createCommandManager()` | Cloud `CommandManager<SRCommandSender>` | `LegacyPaperCommandManager` with common-pool execution coordinator, non-scheduling suggestions executor, sender mapper `wrapper::commandSender` / `wrapper::unwrap`; async completions if capable (`:96-115`) |
| `getOnlinePlayers(sender)` | wrapped online players | `server.getOnlinePlayers()` mapped via `WrapperBukkit.player` (`:248-250`) |
| `getPlayer(sender, uuid)` | | `server.getPlayer(uuid)` wrapped (`:253-255`) |
| `getResource(name)` | classpath resource stream | `SRPlatformAdapter.class.getClassLoader().getResourceAsStream` (`:91-93`) |
| `getResouceAsString(name)` (default, sic) | UTF-8 string; missing → `IllegalStateException("Could not find resource %s in resources!")` (`:48-58`) | default |
| `runAsync(r)` / `runAsyncDelayed(r, d, unit)` / `runRepeatAsync(r, d, i, unit)` | async execution | scheduler provider (§9) |
| `getPlatformVersion()` / `getPlatformName()` / `getPlatformVendor()` | info for dump | `server.getVersion()` / `server.getName()` / `server.getBukkitVersion()` |
| `getPlatform()` | `Platform` enum | `Platform.BUKKIT` (`friendlyName "Bukkit"`, type `SERVER`; description `"Bukkit Server"`, `sh/info/Platform.java:25-37`) |
| `getPlugins()` / `getPluginInfo(id)` (default, case-insensitive id) | installed plugins | `PluginInfo(enabled, name, name, version, main, {"website": website or "N/A"}, authors)` (`:227-240`) |
| `getSkinProperty(SRPlayer)` | currently-worn textures | §3.11 |
| `createMetricsInstance()` | bStats object or null | `new Metrics(plugin, 1669)` |
| `extendLifeTime(plugin, object)` | pin `object` to `plugin`'s lifetime | register `ForceAliveListener(object)` for `plugin` |
| `supportsDefaultPermissions()` | | `true` |
| `shutdownCleanup()` (default no-op) | | `schedulerProvider.unregisterTasks()` |
| `openGUI(player, SRInventory)` | | build `Inventory` via `BukkitGUI.createGUI` on the calling thread, then `runSyncToPlayer → player.openInventory(inventory)` (`:185-189`) |
| `giveSkullItem(player, payload)` | | §6 |
| `getSoundProviderClass()` | | `SoundUtil.class` |

### 8.2 `SRServerAdapter` (`sh/plugin/SRServerAdapter.java:23-28`)

| Method | Bukkit |
|---|---|
| `runSync(sender, r)` | `schedulerProvider.runSync(r)` — sender ignored (global region on Folia) |
| `runSyncToPlayer(SRPlayer, r)` | `schedulerProvider.runSyncToEntity(player, r)` |
| `determineProxy()` | §1.5 |

`SRProxyAdapter` (`sh/plugin/SRProxyAdapter.java:25-37`) defaults `openGUI`/`giveSkullItem` to sending `openGUI`/`giveSkull` messages to the backend.

### 8.3 `initPermissions()` (`bk/SRBukkitInit.java:242-279`)

For every `PermissionRegistry` value: register `Permission(permissionString, legacyDescription)` (description = default-locale message converted JSON→legacy). For every `PermissionGroup`: children = all of the group's permissions plus (recursively) its parents' permissions, all `true`; default `TRUE` for `PermissionGroup.PLAYER`, else `OP`; register both the group's base permission and its wildcard with that description/default/children. A permission already registered by name is skipped. (Permission names/groups: see 07-subjects-permissions-messages.)

### 8.4 Wrapper player (`bk/wrapper/WrapperPlayer.java:36-73`)

`getLocale()`: if `MessageConfig.PER_ISSUER_LOCALE` false → configured `MessageConfig.LOCALE`; else parse `player.getLocale()` (client locale) or fall back to configured locale. `canSee(other)` = Bukkit `canSee`. `closeInventory()`. `sendToMessageChannel(bytes)` §4.1.

---

## 9. Scheduler usage summary

Scheduler provider (`bk/SRBukkitAdapter.java:77-82`): `FoliaSchedulerProvider` if `Server.class.getMethod("getAsyncScheduler")` exists (true on Folia **and** on modern Paper), else `BukkitSchedulerProvider`.

| Provider method | Bukkit (`bk/utils/BukkitSchedulerProvider.java`) | Folia/Paper-modern (`mv/pp/folia/FoliaSchedulerProvider.java`) |
|---|---|---|
| `runAsync` | `runTaskAsynchronously` | `asyncScheduler.runNow` |
| `runAsyncDelayed(d, unit)` | `runTaskLaterAsynchronously(ms/50 ticks)` | `asyncScheduler.runDelayed(d, unit)` |
| `runSync` | `runTask` (next tick) | `globalRegionScheduler.run` |
| `runSyncDelayed(ticks)` | `runTaskLater` | `globalRegionScheduler.runDelayed` |
| `runSyncToEntity(e)` | `runTask` | `e.getScheduler().run(plugin, task, null)` (retired-entity callback null → silently dropped if the player left) |
| `runSyncToEntityDelayed(e, ticks)` | `runTaskLater` | `e.getScheduler().runDelayed(..., ticks)` |
| `runRepeatAsync(d, i, unit)` | `runTaskTimerAsynchronously(ms/50, ms/50)` | `asyncScheduler.runAtFixedRate` |
| `unregisterTasks` | `cancelTasks(plugin)` | cancel async + global-region tasks (entity tasks not cancelled) |

Folia tasks check `plugin.isEnabled()` before running; if disabled they cancel themselves.

| Work | Thread |
|---|---|
| Paper `AsyncPlayerPreLoginEvent` handling incl. storage/Mojang lookup | the pre-login async thread (inline, blocking login) |
| Spigot `PlayerJoinEvent` handler | main; lookup via `runAsync` |
| `SkinApplierBukkit.applySkin` → `SkinApplyEvent` | async |
| `applySkinSync` (passengers, property mutation, others refresh, self refresh) | `runSyncToPlayer` (main next tick / player's region) |
| Remount vehicle | `runSyncToEntityDelayed(player, 1 tick)` |
| OP toggle (legacy Spigot) | `runSyncToPlayer` (a further hop) |
| `SharedSkinApplier` sound | caller's thread, immediately (async when from proxy message or async command) |
| Admin join info + offline warning | `runAsync` from `PlayerJoinEvent` MONITOR |
| Plugin-message decode/dispatch (both directions) | `runAsync` |
| `openGUI` inventory build | caller thread; `openInventory` via `runSyncToPlayer` |
| `giveSkullItem` | caller thread (no hop) |
| Update check | first: `runAsync`; then `runRepeatAsync` every 60–240 min |
| ViaVersion outdated warning | `runRepeatAsync(2 s, 60 s)` |
| ACK timeout check (proxy) | `runAsyncDelayed(30 s)` |
| Service check, default-skin preload | `runAsync` once at startup |

---

## 10. Logging

- Levels `SEVERE`, `WARNING`, `INFO` (`sh/log/SRLogLevel.java:20-24`).
- `SRLogger` (`sh/log/SRLogger.java:24-98`): `debug(msg)` = INFO if debug enabled; `debug(msg, t)` and `debug(t)` = WARNING (`"Received error"` for the latter) if debug enabled; debug flag = `dev.debug || unitTest` (§1.4). Formatting: when `color` (always true on Bukkit) prefix `"§e[§2SkinsRestorer§e] §r"` + level colour (`""` INFO, `"§e"` WARNING, `"§c"` SEVERE) + message; always append `"§r"`; then `ANSIConverter.convertToAnsi`.
- `ANSIConverter` (`sh/log/ANSIConverter.java:25-58`): replace each `§x` (case-insensitive regex) with: `0`→`ESC[30;22m`, `1`→`ESC[34;22m`, `2`→`ESC[32;22m`, `3`→`ESC[36;22m`, `4`→`ESC[31;22m`, `5`→`ESC[35;22m`, `6`→`ESC[33;22m`, `7`→`ESC[37;22m`, `8`→`ESC[30;1m`, `9`→`ESC[34;1m`, `a`→`ESC[32;1m`, `b`→`ESC[36;1m`, `c`→`ESC[31;1m`, `d`→`ESC[35;1m`, `e`→`ESC[33;1m`, `f`→`ESC[37;1m`, `k`→`ESC[5m`, `l`→`ESC[21m`, `m`→`ESC[9m`, `n`→`ESC[4m`, `o`→`ESC[3m`, `r`→`ESC[0;39m`.
- `JavaLoggerImpl` (`sh/log/JavaLoggerImpl.java:31-46`): INFO without throwable → console sender `sendMessage` (so INFO lines are not routed through the JUL logger); WARNING/SEVERE → JUL `warning`/`severe`; with throwable all go through JUL at the matching level.
- `SRChatColor` (`sh/log/SRChatColor.java`): legacy codes `0-9a-f`, `k` MAGIC, `l` BOLD, `m` STRIKETHROUGH, `n` UNDERLINE, `o` ITALIC, `r` RESET; `toString()` = `"§" + code`.

**Port note:** Pumpkin logs through `log`/tracing; strip or convert `§` codes; keep the `[SkinsRestorer]` prefix semantics if parity of console output matters.

---

## Quirks and edge cases

- **Q1 — No sound / event on Paper pre-login.** On Paper the join skin is written into the profile in `AsyncPlayerPreLoginEvent`; `SkinApplyEvent` is **not** fired and nothing is refreshed. On Spigot the join skin goes through `SkinApplierBukkit.applySkin` (event fired, full refresh) but still **no sound** (bypasses `SharedSkinApplier`). Commands/API/proxy messages always play the sound.
- **Q2 — `hasOnlineProperties` differs by path.** Paper: "profile has any property". Spigot join: "profile has a non-empty `textures`". Velocity/Bungee: the connection's online-mode flag. It feeds both the offline warning and `getSkinForPlayer(..., isOnlineMode)`.
- **Q3 — Resource-pack fix is inverted.** `PlayerResourcePackStatusListener` re-runs login only when `server.resourcePackFix` is **false** and only for `SUCCESSFULLY_LOADED` (config comment claims it reapplies when enabled and also on failure). It is never registered on the Paper listener path. Because the skin is already applied by then, `hasOnlineProperties` is true ⇒ only explicitly-set skins (or `alwaysApplyPremium`) are reapplied; default/own-name skins are not.
- **Q4 — Async lookup vs. disconnect race.** `applySkin` checks `isOnline()` before and after the hops; on Folia the entity task is dropped if the player retired. The Spigot join lookup runs async after join, so the player is briefly visible with the original skin (one tick plus lookup latency).
- **Q5 — `getSkinForPlayer` ends at a set-but-missing skin.** If a stored identifier resolves to nothing, no fallback to default/own name happens.
- **Q6 — `EMPTY_SKIN` writes an empty `textures` property** (not removal). Clients show the UUID-default skin; `getSkinProperty` then reports empty.
- **Q7 — Self refresh ordering.** Player-info remove/add must precede the respawn, otherwise the client rebuilds the local player with the old textures. Respawn uses `KEEP_ALL_DATA` (attributes + entity data kept). The position packet uses a fresh teleport id; the 1.19.1 mapping used id 0 without bookkeeping (historical bug).
- **Q8 — Others refresh excludes hidden viewers.** Only players for whom `other.canSee(player)` are hidden/shown; vanished players are skipped (`teleportRefresh` exists for broken vanish implementations).
- **Q9 — `teleportRefresh` + Paper refreshers throws.** `resendInfoPackets` throws `UnsupportedOperationException` in Legacy Paper; Modern Paper never reaches it (`needsManualOtherRefresh=false`).
- **Q10 — Velocity sends the *original* property.** `SkinApplierVelocity.applySkin` updates the proxy profile with `applyEvent.getProperty()` but sends `property` (pre-event) to the backend (`vel/SkinApplierVelocity.java:53-58`). Bungee sends the event property.
- **Q11 — Backend message handler trusts the proxy.** No sender validation on the backend; decoding happens on an async thread and exceptions are unhandled. Java modified UTF-8 must be used for strings (a naive standard-UTF-8 codec breaks on NUL and non-BMP characters).
- **Q12 — `SkinUpdateV2` warning once per JVM** (static `RunOnce`), not per proxy/player.
- **Q13 — Update checker oddities.** `noConnections` reprints the "network disabled" banner on every scheduled run; tags that start with a non-digit throw an uncaught `NumberFormatException`; `getDownloader()` logs the "manually disabled" info each time it is called (also per admin join when outdated); admins only get the in-game OUTDATED message when no downloader is available.
- **Q14 — Offline warning bookkeeping.** `recordLogin` happens before the `disableOnJoinSkins` check; a UUID stays in `pendingWarnings` until that player's next connect (memory grows with distinct offline logins that never connect, e.g. denied after pre-login on Paper — `recordLogin` is skipped only when the pre-login result is already non-ALLOWED at SR's NORMAL priority).
- **Q15 — Remount next tick only if `vehicle.isValid()`.** Passengers riding the player are dropped and never remounted.
- **Q16 — Sound parse exceptions propagate** out of `SoundUtil.playSound` into the command/message thread; `publicSound` and `seed` are parsed but unused.
- **Q17 — `giveSkullItem` discards overflow** when the inventory is full and runs on the caller's thread (async in proxy mode — a Bukkit thread-safety violation the Java plugin tolerates).
- **Q18 — `isNewerThan` with extra components:** `15.0.0.1` vs `15.0.0` → newer; tag `15.0` vs `15.0.0` equal (padding).
- **Q19 — Proxy ACK resolution by current server**, not by ackId; a player switching servers within 30 s can verify the wrong server.
- **Q20 — `SharedSkinApplier.applySkin(player)` uses `isOnlineMode=false`** — so `/sr applyskin` style calls may fetch the player's own-name premium skin even on online-mode servers.

## Called from / calls into

| This layer | Calls into / called from | Other spec |
|---|---|---|
| `SharedSkinApplier.applySkin(player, property)` | called by `SkinCommand` (`onSkinClearOther` line 181, `onSkinUpdateOther` line 299, private `setSkin(...)` helper line 579 used by the set/url/random-style subcommands), `SRCommand` (`@Command("applyskin <selector>")`, line 342, via `SkinApplier.applySkin(player)`), API `SkinsRestorer.getSkinApplier`, `SRServerMessageAdapter` | 06-commands.md |
| `adapter.openGUI` / `GUIActionListener` | `GUICommand` (line 52), GUI click handlers, proxy `openPage` actions | 08-gui.md |
| `adapter.giveSkullItem` | `SkullCommand` (line 241) | 06-commands.md |
| `OfflineModeWarningService` / `isOfflineModeWarningDismissed` | dismissed flag set by `/skin notification ignore-cracked-client` (`SkinCommand.java:552`), also read by `SRCommandManager.java:195` | 06-commands.md, storage spec |
| `Message.OUTDATED`, `UNSUPPORTED_JAVA`, `OFFLINE_MODE_SKIN_WARNING`, `ERROR_PLAYER_REFRESH_NO_MAPPING`, `PermissionRegistry.SR`, `PermissionGroup` | message/permission definitions | 07-subjects-permissions-messages.md |
| `PlayerStorage.getSkinForPlayer(uuid, name, isOnline)`, `getSkinIdOfPlayer`, `addFavourite`, `removeFavourite`, `isOfflineModeWarningDismissed` | storage | storage/API/config spec |
| `StorageAdapter.migrateLegacyPlayer(name, uuid)` | storage | storage/API/config spec |
| `SkinStorage.getSkinDataByIdentifier`, `getPlayerSkin(name,false)`, `findOrCreateSkinData`, `preloadDefaultSkins` | storage / Mojang / MineSkin | storage/API/config spec |
| `RecommendationsState.scheduleRecommendations`, `ServiceCheckerService.checkServices`, `HttpClient` | connections | storage/API/config spec |
| `PropertyUtils.getSkinTextureUrl/Hash`, `HardcodedSkins.STEVE/ALEX` (`sh/storage/HardcodedSkins.java`, `res/hardcoded_skins.json`) | API helpers | storage/API/config spec |
| `SRCommandManager.execute(player, "skin clear" / "skin set \"…\"")` | command dispatch from proxy GUI actions | 06-commands.md |
| `MetricsCounter.increment(...)` | commands and connection layers | 06-commands.md, storage/API spec |
| `EventBusImpl.callEvent(SkinApplyEvent)` | public API event bus | storage/API spec |

## Could not determine / out of scope

- Exact packets sent by CraftBukkit's `hidePlayer`/`showPlayer` and `TrackedEntity.updatePlayer` were described at the level of their NMS calls, not byte-exact; the Paper bytecode inspected is 1.21.11 (26.x Paper not available locally; `PaperMapping26_1` code is identical to 1.21.11 apart from the version selector).
- XSeries' exact enum→key table for sound names and `ProfileInputType.typeOf` detection rules are external-library behaviour, not in this repo.
- Velocity/Bungee `SRVelocityAdapter`/`SRBungeeAdapter` were read only for metrics ids and sound provider; their schedulers and command managers are not specified here.
