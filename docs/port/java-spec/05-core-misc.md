# 05 — Core misc: plugin lifecycle, utils, codec, exceptions, info, logging, Floodgate, build data

Source: SkinsRestorer commit `162ed40` (15.12.7-SNAPSHOT). Unless stated otherwise, paths are relative to
`shared/src/main/java/net/skinsrestorer/shared/`. Line numbers refer to the original files (license header = lines 1–17).

Scope: `plugin/**`, `utils/**`, `codec/**`, `exception/**`, `info/**`, `log/**`, `floodgate/**`, and the
`build-data` module. The HTTP client wrapper lives in `connections/http/` (not `utils/`); it is summarised in §9
because every outbound request goes through it, but its use per endpoint is in `03-connections.md`.

---

## 1. Build data (`build-data` module)

### 1.1 File
`build-data/src/main/resources/skinsrestorer-build-data.properties` is a template expanded at build time
(`buildSrc/src/main/kotlin/sr.base-logic.gradle.kts:55-96`):

| key | value at build time |
|---|---|
| `version` | `project.version` (here `15.12.7-SNAPSHOT`) |
| `description` | `project.description` = `Ability to restore/change skins on servers!` (`build.gradle.kts:14`) |
| `url` | constant `https://skinsrestorer.net` (`sr.base-logic.gradle.kts:95`) |
| `commit` | git commit hash, else `unknown` |
| `branch` | git branch, else `unknown` |
| `build_time` | `SimpleDateFormat("dd MMMM yyyy HH:mm:ss").format(new Date())` |
| `ci_name` | `github-actions` if env `GITHUB_ACTIONS=="true"`; else `jenkins` if `JENKINS_URL` set; else `local` |
| `ci_build_number` | env `BUILD_NUMBER`, else `GITHUB_RUN_NUMBER`, else `local` |
| `locales` | names of the entries in `shared/src/main/resources/locales`, joined with `|` |

Example (expanded):
```properties
version=15.12.7-SNAPSHOT
description=Ability to restore/change skins on servers!
url=https://skinsrestorer.net
commit=162ed40f00...
branch=main
build_time=06 December 2026 12:00:00
ci_name=local
ci_build_number=local
locales=locale.json|locale_de.json|...
```

### 1.2 `BuildData` class (`build-data/src/main/java/net/skinsrestorer/builddata/BuildData.java`)
Static initializer (lines 39–74): loads the properties file from the classloader; missing →
`IllegalStateException("Build data properties file not found")`; IOException →
`RuntimeException("Failed to load build data properties", e)`. Exposes `VERSION, DESCRIPTION, URL, COMMIT, BRANCH,
BUILD_TIME, CI_NAME, CI_BUILD_NUMBER`, plus:
- `COMMIT_SHORT` = first 7 chars of `COMMIT` if length ≥ 7, else `COMMIT` unchanged (line 75).
- `LOCALES` = `locales.split("\\|")` (line 76).

Uses of `BuildData.VERSION` in my scope: user agent (§2.9), ACK payloads (§4.5, `ProxyAckTracker`).
Rust port: use `env!("CARGO_PKG_VERSION")` etc. at compile time.

---

## 2. Plugin lifecycle (`plugin/**`)

### 2.1 Platform entry → `SRBootstrapper.startPlugin` (`plugin/SRBootstrapper.java:32-79`)
Signature: `(shutdownHookConsumer, platformRegister, isrLogger, loggerColor, adapterClass, srPlatformClass, dataFolder, initClass)`.
Bukkit calls it from `JavaPlugin.onEnable` with `loggerColor = true`, `srPlatformClass = SRServerPlugin.class`,
`initClass = SRBukkitInit.class`, `dataFolder = plugins/SkinsRestorer` (`bukkit/.../SRBukkitBootstrap.java:43-58`);
`onDisable` runs the stored shutdown hook (line 62). Velocity passes `loggerColor=false`, mod/Bungee `true`.

Steps, in exact order:
1. `injector = SRHelpers.createInjector()` (§5.1).
2. Register every `PlatformClass(clazz, value)` into the injector (platform objects: plugin instance, server, jar path provider, downloader class provider…).
3. Register `SRLogger(isrLogger, loggerColor)` (debug initially `false`).
4. Instantiate `adapterClass` singleton; register as `SRPlatformAdapter`, and additionally as `SRServerAdapter` or `SRProxyAdapter` depending on its type.
5. `srPlugin = new SRPlugin(injector, dataFolder)` — the constructor registers itself as `SRPlugin` and fetches adapter + logger (`SRPlugin.java:96-103`).
6. `injector.getSingleton(srPlatformClass)` — creates `SRServerPlugin` or `SRProxyPlugin` (so that `getIfAvailable` later finds it).
7. `shutdownHookConsumer.accept(srPlugin::shutdown)` — platform stores the shutdown callback.
8. `srPlugin.startup(initClass)` (§2.2).
9. Any `Throwable` in 1–8 is caught: `isrLogger.log(SEVERE, "An unexpected error occurred while starting the plugin. Please check the console for more details.", t)` (raw platform logger, NOT `SRLogger`, so no prefix/colour); in unit-test mode it is re-thrown as `AssertionError`.
10. After the try: if `srPlugin != null && !srPlugin.isUpdaterInitialized()`: log WARNING `"Updater was not initialized, a error occurred while starting the plugin. Forcing updater to initialize."` and call `srPlugin.initUpdateCheck(InitCause.ERROR)`; a throwable there → SEVERE `"An unexpected error occurred while initializing the updater. Please check the console for more details."`.

Important: a failed startup does NOT disable the plugin on the platform; the plugin stays loaded in a half-initialised state (only the updater is forced on).

### 2.2 `SRPlugin.startup(initClass)` (`plugin/SRPlugin.java:328-387`)
1. JVM reload guard: if system property `sr.jvm.loaded` is `"true"` → SEVERE
   `"SkinsRestorer was already loaded in this JVM. You must've used a plugin like PlugMan to reload it. This is not supported and will cause issues with the plugin! Please restart your server to reload the plugin properly."`
   (continues anyway); else set it to `"true"`.
2. `serverPlugin = getIfAvailable(SRServerPlugin)`, `proxyPlugin = getIfAvailable(SRProxyPlugin)`.
3. `loadConfig()` (§2.3) — also sets logger debug.
4. If not unit test (`System.getProperty("sr.unit.test") != null` → unit test, line 82): `registerMetrics(adapter.createMetricsInstance())` (§2.8).
5. `injector.getSingleton(EventBusImpl.class)` — creates the API event bus (see 01).
6. If server platform: `serverPlugin.checkProxyMode()` (§2.5).
7. `moveOldFiles()` (§2.4).
8. `loadLocales()` → `MessageLoader.loadMessages()` (other agent: locales). Throws IOException → aborts startup.
9. Register API singletons: `MineSkinAPI ← MineSkinAPIImpl`, `MojangAPI ← MojangAPIImpl`, `CacheStorage ← CacheStorageImpl`, `SkinStorage ← SkinStorageImpl`, `PlayerStorage ← PlayerStorageImpl` (singletons are created here; storage adapter is not yet set).
10. `platformInit = injector.newInstance(initClass)`; then `platformInit.checkPluginSupport()` (default no-op; proxies call `SRProxyPluginSupportChecker`, §2.7), `platformInit.initSkinApplier()` (platform builds its applier and calls `SRPlugin.registerSkinApplier`, §2.6), `platformInit.prePlatformInit()` (default no-op).
11. Platform start: server → `serverPlugin.startupPlatform((SRServerPlatformInit) platformInit)` (§2.5); proxy → `proxyPlugin.startupPlatform(...)` (§2.5b); neither → `IllegalStateException("No platform class available!")`.
12. `RecommendationsState.scheduleRecommendations()` (03-connections).
13. `runJavaCheck()` (§2.9).
14. `initUpdateCheck(InitCause.STARTUP)` — runs `UpdateCheckInit.run(cause)` once (guarded by `updaterInitialized`; other agent: update checker).
15. If NOT (server platform in proxy mode): `adapter.runAsync(this::runServiceCheck)` (§2.9). I.e. it runs on proxies and on servers not in proxy mode.

### 2.3 `loadConfig()` and setting reversion (`SRPlugin.java:132-195`)
- First call: build ConfigMe `SettingsManager` with YAML file `<dataFolder>/config.yml`, configuration data classes in this exact order (= section order in the file): `CommentsConfig, MessageConfig, DatabaseConfig, CommandConfig, GUIConfig, StorageConfig, ProxyConfig, ServerConfig, LoginConfig, APIConfig, AdvancedConfig, DevConfig`; migration service `ConfigMigratorService` (see 04-config). Register it. Later calls (reload command) → `settings.reload()`.
- `logger.setDebug(dev.debug || unitTest)`.
- `revertSettings` (in memory only — `setProperty` without `save()`, so the file is not rewritten by this step):
  1. `storage.defaultSkins.enabled` true and `storage.defaultSkins.list` empty → WARN `"[Config] No DefaultSkins configured! Disabling DefaultSkins."`, set enabled=false.
  2. `commands.disabledSkins.enabled` true and list empty → WARN `"[Config] No DisabledSkins configured! Disabling DisabledSkins."`, set false.
  3. `commands.restrictSkinUrls.enabled` true and list empty → WARN `"[Config] No RestrictSkinUrls configured! Disabling RestrictSkinUrls."`, set false.
  4. `commands.forceDefaultPermissions` true: if `adapter.supportsDefaultPermissions()` → debug `"Disabling enforcing default permissions"`, set false; else INFO `"Enforcing default permissions plugin-side due to platform limitations."`.
  5. `commands.perSkinPermissions` true and `commands.perSkinPermissionsConsent` not equal (case-insensitive) to `"I will follow the rules"` → WARN `"You must agree to the rules at 'commands.perSkinPermissionsConsent' in the config to use per skin permissions."` (only warns; enforcement is elsewhere).
  6. `server.dismountPlayerOnSkinUpdate` false → force `server.remountPlayerOnSkinUpdate` = false.

### 2.4 Files moved / created at first start
`moveOldFiles()` (`SRPlugin.java:201-229`):
1. `SRHelpers.renameFile(dataFolder, "Archive", "archive")` (case-only rename via `archive_temp`, §5.3). IOException → WARN `"Failed to rename Archive folder to lowercase."`.
2. `moveToArchive` for each of `messages.yml`, `command-messages.properties`, `command.properties`, `languages` (file or dir): if exists → INFO `"Moving old file <name> to archive folder."`, create `<dataFolder>/archive/`, move to `archive/<name>_<epochSeconds>` (REPLACE_EXISTING). IOException → WARN `"Failed to move old file <name> to archive folder."`.

Proxy-mode legacy file: `SRServerPlugin.checkProxyMode` deletes `<dataFolder>/(README) Use proxy config for settings! (README).txt` if present (line 49); on IOException logs SEVERE `"Failed to create proxy warning file"` (misleading text).

Files created by other parts during startup (pointers): `config.yml` (ConfigMe, 04), locale files (MessageLoader, other agent), storage folders (FileAdapter, 02), `recommendations.json`-style state (RecommendationsState, 03), `archive/`.

### 2.5 Server platform: proxy mode (`plugin/SRServerPlugin.java`)
`checkProxyMode()` (45–61): `proxyMode = checkProxy()`; delete legacy README file (above); if proxy mode → five INFO lines verbatim:
```
-------------------------/Warning\-------------------------
This plugin is running in PROXY mode!
You have to put the same config.yml on all servers and on the proxy.
(<proxy>/plugins/SkinsRestorer/)
-------------------------\Warning/-------------------------
```
`checkProxy()` (63–86), `server.proxyMode.detection` (enum `ProxyMode`, default `AUTO`):
- `ENABLED` → true; `DISABLED` → false;
- `AUTO` → if `<dataFolder>/enableProxyMode.txt` exists → WARN `"Proxy mode files are deprecated, please use the config file instead."`, true; else if `<dataFolder>/disableProxyMode.txt` exists → same WARN, false; else `serverAdapter.determineProxy()`.

Bukkit `determineProxy()` (platform layer, `bukkit/.../SRBukkitAdapter.java:160-182`), for reference: true if live spigot config `settings.bungeecord`; else (Spigot classes present and `./spigot.yml` has `settings.bungeecord: true`); else live paper config `settings.velocity-support.enabled` or `proxies.velocity.enabled`; else (Paper classes present and `./paper.yml` `settings.velocity-support.enabled`). Pumpkin equivalent: read Pumpkin's own proxy (velocity/bungeecord) settings.

`startupPlatform(init)` (88–138), exact order:
1. `init.initMetricsJoinListener()` (default no-op), `init.initPermissions()`, `init.initGUIListener()`, `init.initAdminInfoListener()`.
2. If **proxy mode**:
   - `proxyModeApiFile = exists(<dataFolder>/enableSkinStorageAPI.txt)`; if so WARN `"Proxy mode API files are deprecated, please use the config file instead."`.
   - If `proxyModeApiFile || server.proxyMode.api` (default true): if `database.type != FILE` → `loadStorage()`, `registerAPI()`, `registerFloodgate()`; else WARN `"Proxy mode API is enabled (server.proxyMode.api), but database storage is not set up. Configure MySQL or PostgreSQL on all servers and on the proxy and use the same settings."`.
   - `plugin.initProxyCommands()` (registers `SRProxyCommand` only — "dump and status").
   - `init.initMessageChannel()` (listen on `sr:messagechannel`).
   - NOTE: no `/skin` commands, no login listener on a backend in proxy mode.
3. Else (**standalone server**): `loadStorage()`, `registerAPI()`, `registerFloodgate()`, `initCommands()`, `init.initLoginProfileListener()`.
4. `init.placeholderSetupHook()` (default no-op).

### 2.5b Proxy platform (`plugin/SRProxyPlugin.java:29-47`)
`loadStorage()` → `registerFloodgate()` → `registerAPI()` → `init.initLoginProfileListener()` → `init.initAdminInfoListener()` → `initCommands()` → `init.initMessageChannel()` → `init.placeholderSetupHook()`.
(Note: on proxies Floodgate is registered before the API; on servers after.)

### 2.6 Other `SRPlugin` operations
- `initCommands()` (109–125): register `SRCommand` (`/sr`) always; `SkinCommand` unless `commands.disableSkinCommand`; `SkullCommand` unless `commands.disableSkullCommand`; `GUICommand` unless `commands.disableGUICommand`. (Commands themselves: other agent.)
- `initProxyCommands()` (127–130): `SRProxyCommand` only.
- `loadStorage()` (231–274): reads `database.type`:
  - `FILE` → `FileAdapter` singleton;
  - `POSTGRESQL` → `PostgreSQLProvider.initPool()`, `PostgreSQLAdapter.init()`, INFO `"Connected to PostgreSQL!"`;
  - `MYSQL` → `MySQLProvider.initPool()`, `MySQLAdapter.init()`, INFO `"Connected to MySQL!"`.
  Then `AdapterReference.setAdapter(adapter)` and `adapter.runAsync(skinStorage::preloadDefaultSkins)` (02-storage).
  On `SQLException | RuntimeException`: SEVERE `"§cCan't connect to <name>! Disabling SkinsRestorer."` where name ∈ `file storage | MySQL | PostgreSQL`, then `throw new InitializeException(e)` → propagates out of `startup`, caught by bootstrapper (§2.1 step 9). Despite the text, nothing is actually disabled.
- `registerAPI()` (290–294): `SharedSkinsRestorer` singleton → `SkinsRestorerProvider.setApi(api)` and registered as `SkinsRestorer`.
- `registerSkinApplier(skinApplierAccess, playerClass, platformWrapper)` (296–301): builds `SharedSkinApplier(playerClass, access, wrapper, PlayerStorageImpl, SkinStorageImpl, soundProvider = adapter.getSoundProviderClass() singleton)`; registered as both `SharedSkinApplier` and `SkinApplier` (01).
- `registerFloodgate()` (389–393): if class `org.geysermc.floodgate.api.FloodgateApi` exists → `FloodgateUtil.registerListener` (§8).
- `initUpdateCheck(cause)` (276–284): idempotent via `updaterInitialized`.
- `setOutdated()` / `isOutdated()`: flag set by `UpdateCheckerGitHub`, read by `AdminInfoListenerAdapter:44` (other agent).
- `getUserAgent()` (421–423): `"SkinsRestorer/%s (%s)".formatted(BuildData.VERSION, adapter.getPlatform())` — `Platform` enum `toString()` = enum constant **name**, e.g. `SkinsRestorer/15.12.7-SNAPSHOT (BUKKIT)`. Used by MojangAPIImpl, DumpService, RecommendationsService, UpdateCheckerGitHub, UpdateDownloaderGithub.
- `shutdown()` (425–428): `adapter.shutdownCleanup()` (default no-op; platforms cancel schedulers) then run every `Runnable` in `shutdownHooks` in insertion order. Nothing in the codebase adds to `shutdownHooks` (grep: only declared) — DB pools are not explicitly closed by shared code.

### 2.7 `SRProxyPluginSupportChecker` (`plugin/SRProxyPluginSupportChecker.java:32-38`)
If a plugin with id `ViaVersion` (case-insensitive id match via `getPluginInfo`) is present on the proxy → WARN
`"ViaVersion is installed on the proxy. You should not run ViaVersion or other Via* plugins on your proxy, because this can cause issues with skin refreshing. Install Via* plugins only on all backend servers, never on the proxy."`. Called from Bungee/Velocity `checkPluginSupport`.

### 2.8 Metrics (bStats) (`SRPlugin.java:303-326`, `utils/MetricsCounter.java`)
- `adapter.createMetricsInstance()` returns a bStats `Metrics`; IDs: Bukkit `1669` (`SRBukkitAdapter.java:87`), Bungee `1686`, Velocity `10606`. `null` → skip.
- Gets private field `metricsBase` reflectively; failure → WARN `"Failed to register metrics"`.
- Charts:
  | chart id | type | value |
  |---|---|---|
  | `uses_mysql` | SimplePie | `String.valueOf(database.type == MYSQL)` → `"true"/"false"` (PostgreSQL reports `"false"`) |
  | `proxy_mode` | SimplePie | server: `"true"/"false"` from `SRServerPlugin.isProxyMode()`; proxy: `null` (chart skipped) |
  | `plugin_config` | DrilldownPie | `{ "Advanced"|"Api"|"Command"|"Database"|"Dev"|"GUI"|"Login"|"Message"|"Proxy"|"Storage"|"Server" : { <property path> : 1 if current value != default else 0 } }` over every `static` `Property` field of each config class (MetricsCounter.java:56-91) |
  | `skin_command` | AdvancedPie | for each `CommandType`: key = lower-cased name with `skin_` removed (`root_help, help, set, clear, random, search, edit, update, url, undo, history, favourite, favourites, gui`), value = counter, reset to 0 on read |
  | `mineskin_calls`, `mojang_uuid`, `mojang_profile`, `elyby_uuid`, `eclipse_uuid`, `eclipse_profile`, `elyby_profile` | SingleLineChart | `collect(service)` = counter getAndSet(0) |
- Counters: `increment(CommandType)` from `SkinCommand`/`GUICommand`; `increment(Service)` from `MineSkinAPIImpl`, `MojangAPIImpl`, `MojangBatchAPI` (see 03 for exactly when).
- Example `plugin_config` payload fragment: `{"Dev":{"dev.debug":1},"Database":{"database.type":0, "database.host":0, ...}}`.
- Pumpkin port: bStats has no Pumpkin platform; counters can be kept but submission is optional.

### 2.9 Java check and service check
- `runJavaCheck()` (395–409) with `SRHelpers.getJavaVersion()` (§5.3): `<17` → three WARN lines (prefixed `§e`):
  `"You are running an outdated Java version, please update it to at least Java 21 (your version is %d)."`, `"SkinsRestorer no longer officially supports this version of Java, you are currently using an unsupported compatibility build."`, `"You can still use the plugin, but you may encounter issues that are not present in newer versions of Java."`; `<21` → `"Please update your Java runtime to at least Java 21 (your version is %d)."`, `"At some point in the future, SkinsRestorer will no longer be compatible with this version of Java."`. Parse error → WARN `"Failed to parse Java version."`. Not applicable to a WASM port.
- `runServiceCheck()` (411–419): `ServiceCheckerService.checkServices()` (03); if `minOneServiceUnavailable()` → four INFO lines verbatim:
  ```
  §c[§4Critical§c] ------------------[§2SkinsRestorer §cis §c§l§nOFFLINE§r§c] -------------------------
  §c[§4Critical§c] §cPlugin currently can't fetch new skins due to blocked connection!
  §c[§4Critical§c] §cSee https://skinsrestorer.net/firewall for steps to resolve your issue!
  §c[§4Critical§c] ----------------------------------------------------------------------
  ```

### 2.10 Platform abstraction (what a port must provide)
`SRPlatformAdapter` (`plugin/SRPlatformAdapter.java:39-110`):
`createCommandManager()`, `getOnlinePlayers(sender)`, `getPlayer(sender, uuid)`, `getResource(path)` + default `getResouceAsString` (UTF-8; missing → `IllegalStateException("Could not find resource %s in resources!")`), `runAsync`, `runAsyncDelayed(r, delay, unit)`, `runRepeatAsync(r, delay, interval, unit)`, `getPlatformVersion/Name/Vendor()`, `getPlatform()`, `getPlugins()` + default `getPluginInfo(id)` (case-insensitive id), `getSkinProperty(player)` (current textures property of an online player), `createMetricsInstance()`, `extendLifeTime(plugin, object)`, `supportsDefaultPermissions()`, `shutdownCleanup()` (default no-op), `openGUI(player, inv)`, `giveSkullItem(player, payload)`, `getSoundProviderClass()`.
- `SRServerAdapter` adds `runSync(sender, r)`, `runSyncToPlayer(player, r)`, `determineProxy()`.
- `SRProxyAdapter` implements `openGUI` / `giveSkullItem` by sending `SRServerPluginMessage` (OPEN_GUI / GIVE_SKULL) to the player's backend (§4).
- `SRPlatformInit` (sealed: server/proxy): `checkPluginSupport()` (default no-op), `initSkinApplier()`, `initLoginProfileListener()`, `initAdminInfoListener()`, `prePlatformInit()` (no-op), `placeholderSetupHook()` (no-op). `SRServerPlatformInit` adds `initMetricsJoinListener()` (no-op default), `initPermissions()`, `initGUIListener()`, `initMessageChannel()`; `SRProxyPlatformInit` adds `initMessageChannel()`.

---

## 3. Logging (`log/**`)

### 3.1 Levels and platform sink
- `SRLogLevel { SEVERE, WARNING, INFO }` (`log/SRLogLevel.java`).
- `SRPlatformLogger.log(level, msg)` / `log(level, msg, throwable)`.
- `JavaLoggerImpl` (`log/JavaLoggerImpl.java:31-46`): without throwable, `INFO` → `SRConsole.sendMessage(msg)` (console sender, so colours render), `WARNING` → `logger.warning`, `SEVERE` → `logger.severe`; with throwable all three go to `logger.log(Level.X, msg, t)`.

### 3.2 `SRLogger` (`log/SRLogger.java`)
- `debug(msg)` → INFO if debug enabled; `debug(msg, t)` → **WARNING** if enabled; `debug(t)` → WARNING `"Received error"` with t. `debug(level, …)` variants. All no-ops when debug off.
- `info/warning/severe(msg[, t])` always log.
- `formatMessage(level, msg)` (90–98):
  - if `color`: `"§e[§2SkinsRestorer§e] §r" + ("" | "§e" for WARNING | "§c" for SEVERE) + msg`;
  - always append `"§r"`;
  - always run `ANSIConverter.convertToAnsi` (even when `color` is false).
- Example: `warning("x")` with colour → `§e[§2SkinsRestorer§e] §r§ex§r` → ANSI `\e[33;1m[\e[32;22mSkinsRestorer\e[33;1m] \e[0;39m\e[33;1mx\e[0;39m`.

### 3.3 `SRChatColor` / `ANSIConverter`
Codes `§0..§9 §a..§f` (BLACK, DARK_BLUE, DARK_GREEN, DARK_AQUA, DARK_RED, DARK_PURPLE, GOLD, GRAY, DARK_GRAY, BLUE, GREEN, AQUA, RED, LIGHT_PURPLE, YELLOW, WHITE), `§k` MAGIC, `§l` BOLD, `§m` STRIKETHROUGH, `§n` UNDERLINE, `§o` ITALIC, `§r` RESET; `COLOR_CHAR = '§'`; `toString()` = `"§"+code`.
ANSI map (`log/ANSIConverter.java:25-48`): `0→ESC[30;22m 1→ESC[34;22m 2→ESC[32;22m 3→ESC[36;22m 4→ESC[31;22m 5→ESC[35;22m 6→ESC[33;22m 7→ESC[37;22m 8→ESC[30;1m 9→ESC[34;1m a→ESC[32;1m b→ESC[36;1m c→ESC[31;1m d→ESC[35;1m e→ESC[33;1m f→ESC[37;1m k→ESC[5m l→ESC[21m m→ESC[9m n→ESC[4m o→ESC[3m r→ESC[0;39m` (ESC = `\u001B`). Conversion = sequential `replaceAll("(?i)§x", ansi)` per colour in enum order (case-insensitive, so `§A` also matches).

`SRConsole.sendMessage(String)` — platform console.

---

## 4. Plugin-message codec (`codec/**`) — proxy ↔ backend wire format

### 4.1 Channel
`SRHelpers.MESSAGE_CHANNEL = "sr:messagechannel"` (`utils/SRHelpers.java:56`). Only relevant if a Pumpkin backend must interoperate with a SkinsRestorer proxy (Velocity/Bungee) — i.e. proxy mode.

### 4.2 Primitives (`codec/SROutputWriter.java`, `SRInputReader.java`) — Java `DataOutput` semantics, big-endian
| codec | encoding |
|---|---|
| `BOOLEAN_CODEC` | 1 byte, `0x01` true / `0x00` false (read: any non-zero = true) |
| `INT_CODEC` | 4 bytes big-endian signed |
| long (internal) | 8 bytes big-endian |
| `STRING_CODEC` | Java `writeUTF`: u16 big-endian byte length, then **modified UTF-8** (U+0000 → `C0 80`; supplementary chars as two 3-byte surrogates). Max 65535 encoded bytes, else `UTFDataFormatException` wrapped in `RuntimeException` |
| `UUID_CODEC` | msb long + lsb long (16 bytes) |
| `SKIN_PROPERTY_CODEC` | string value, string signature → `SkinProperty.of(value, signature)` |
| `SKIN_VARIANT_CODEC` | string, lower-case enum name (`classic`/`slim`); unknown → `CLASSIC` |
| `SKIN_TYPE_CODEC` | string, lower-case enum name; unknown → `CUSTOM` |
| `SKIN_IDENTIFIER_CODEC` | string identifier, optional(variant), type → `SkinIdentifier.of(id, variant or null, type)` |

All IOExceptions are rethrown as `RuntimeException` (no checked errors).

### 4.3 Combinators (`codec/NetworkCodec.java`)
- `list(c1,g1,…,cN,gN,ctor)` (N=1..6): fields written sequentially, no header.
- `unit(instance)`: writes nothing, reads the constant.
- `ofNetworkIdDynamic(map, default)` / `ofEnumDynamic(class, mapper, default)` / `ofEnum(class, default)`: a STRING id; unknown id on read → default (never fails).
- `map(to, from)`: transform.
- `optional()`: boolean present flag, then value if present.
- `list()`: INT count, then elements.
- `mappedTo(valueCodec)`: INT count, then (key, value) pairs; read into `LinkedHashMap` (order preserved).
- `compressed()`: value written through a `GZIPOutputStream` directly into the outer stream (no length prefix); read through `GZIPInputStream` over the remaining bytes.

### 4.4 Message envelopes
Both `SRServerPluginMessage` (proxy → server) and `SRProxyPluginMessage` (server → proxy): `ChannelType` id (STRING) then the payload's codec.

**Proxy → server (`codec/SRServerPluginMessage.java`)**
| id | payload | fields |
|---|---|---|
| `openGUI` | `GUIPageChannelPayload` | `SRInventory.CODEC` (gzip-compressed, see 4.6) |
| `SkinUpdateV2` (capital S) | `SkinUpdateV2ChannelPayload` | SkinProperty |
| `skinUpdateV3` | `SkinUpdateV3ChannelPayload` | SkinProperty, optional(`AckPayload{ uuid ackId, string proxySrVersion }`) |
| `giveSkull` | `GiveSkullChannelPayload` | ComponentString displayName (= STRING JSON text component), string textureHash |
| `unknown` (also any unrecognised id) | `UnknownChannelPayload` | nothing |

**Server → proxy (`codec/SRProxyPluginMessage.java`)**
| id | payload | fields |
|---|---|---|
| `guiActionList` | `GUIActionListChannelPayload` | list(`GUIActionChannelPayload`) |
| `ack` | `AckChannelPayload` | uuid ackId, string serverSrVersion |
| `unknownChannel` (also unrecognised) | `UnknownChannelPayload` | nothing |

`GUIActionChannelPayload` = action-type STRING id + payload: `openPage` {int page, PageType (string: `select|main|history|favourites`, unknown→`select`)}, `clearSkin` {}, `setSkin` {SkinIdentifier}, `addFavourite` {SkinIdentifier}, `removeFavourite` {SkinIdentifier}, `unknownAction` {} (unknown ids → unknownAction).

### 4.5 Concrete byte examples
`skinUpdateV3` value=`"abc"`, signature=`"sig"`, no ack:
```
00 0C 73 6B 69 6E 55 70 64 61 74 65 56 33   "skinUpdateV3"
00 03 61 62 63                                value "abc"
00 03 73 69 67                                signature "sig"
00                                            ack absent
```
With ack: last byte `01`, then 16 UUID bytes, then `writeUTF(proxyVersion)`.
Server's reply `ack`: `00 03 61 63 6B` + 16 UUID bytes + `writeUTF(BuildData.VERSION)`.

### 4.6 `SRInventory.CODEC` (`gui/SRInventory.java:33-41`, GUI semantics are the other agent's)
gzip( int rows, ComponentString title, map<int slot, Item> ). `Item` = MaterialType (string `dirt|skull|arrow|barrier|bookshelf|ender_eye|enchanting_table`, unknown→`dirt`), ComponentString displayName, list(ComponentString) lore, optional(string textureHash), boolean enchantmentGlow, map<ClickEventType (`left|right|shift_left|other`, unknown→`other`), ClickEventAction{ list(GUIActionChannelPayload), boolean closeInventory }>.

### 4.7 Handling (listeners — other agent, summarised for completeness)
- Server side `listeners/SRServerMessageAdapter.java:44-83`: ignore other channels; async: decode; `openGUI` → `openGUI`; `SkinUpdateV2` → once per JVM WARN `"The proxy is running an outdated version of SkinsRestorer. Please update the proxy to the latest version. https://modrinth.com/plugin/skinsrestorer"` (via `RunOnce`) then `applySkin(player, property)`; `skinUpdateV3` → apply, then if ack present: version equal (case-insensitive) → debug, else WARN `"The proxy is running a different version of SkinsRestorer (%s) than this server (%s). Make sure both proxy and server run the latest version of SkinsRestorer. https://modrinth.com/plugin/skinsrestorer"`, and reply `ack(ackId, BuildData.VERSION)`; `giveSkull` → `giveSkullItem`; unknown → WARN `"Received unknown channel payload from proxy (Make sure the server and proxy are running the same version of SkinsRestorer) https://modrinth.com/plugin/skinsrestorer"`.
- Proxy side `listeners/SRProxyMessageAdapter.java:38-64`: cancelled → ignore; other channel → ignore; if not (sender is a server connection AND receiver is a proxy player) → cancel event and return (anti-spoof); else async decode/dispatch.

### 4.8 `ProxyAckTracker` (`utils/ProxyAckTracker.java`) — proxy side
State: `verifiedServers`, `brokenServers` (synchronized sets), `serverNackCounts` (ConcurrentHashMap).
- `shouldAckPayload(player)`: no current server → empty. Server already verified → debug `"Backend server '%s' already verified. Skipping ACK payload."`, empty. Otherwise new random UUID; debug `"Sending ACK payload to player '%s' with ACK id %s to backend server '%s'"`; schedule `handleProxyServerState(server)` in **30 s**; return `AckPayload(ackId, BuildData.VERSION)`.
- `handleProxyServerState(server)`: verified → debug skip; broken → debug skip; else increment nack count; if ≥ **3** → WARN `"Backend server '%s' does likely not have SkinsRestorer installed or is not responding to ACK messages. Please make sure that the server has SkinsRestorer installed and is running the latest version. https://modrinth.com/plugin/skinsrestorer"`, mark broken, clear count; else debug `"Backend server '%s' did not respond to ACK message in time. This may indicate that the server is not running SkinsRestorer or is not responding to ACK messages."`.
- `receivedAck(player, ackId, version)`: debug `"Received ACK from player '%s' with ACK id %s"`; no server → return; first verification of this server → version compare (case-insensitive): equal → debug, else WARN `"Backend server '%s' is running a different version of SkinsRestorer (%s) than this proxy (%s). Make sure both server and proxy run the latest version of SkinsRestorer. https://modrinth.com/plugin/skinsrestorer"`. The ackId is never matched against what was sent.
Used by `SkinApplierBungee/Velocity` and `SRProxyMessageAdapter`. A Pumpkin backend only needs to answer acks (§4.7).

---

## 5. Utilities (`utils/**`)

### 5.1 `SRHelpers` (`utils/SRHelpers.java`)
Constants: `MESSAGE_CHANNEL = "sr:messagechannel"`, `NAMEMC_IMG_URL = "https://s.namemc.com/i/%s.png"`, `DOWNLOAD_URL = "https://modrinth.com/plugin/skinsrestorer"`.
- `getRootCause(t)`: follow `getCause()` to the deepest.
- `hashSHA256ToBytes(bytes)`; `hashSha256ToLong(bytes|str)` = first 8 bytes of SHA-256 as **big-endian signed** long (strings UTF-8); `hashSha256ToHex(bytes|str)` = lowercase hex, 2 chars per byte. Used by `FileAdapter` (file-name hashing, see 02), `LegacySpigotSkinRefresher`, `UpdateDownloaderGithub`.
  Example: `hashSha256ToHex("abc")` = `ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad`; `hashSha256ToLong("abc")` = `0xba7816bf8f01cfea` as i64 = `-5010229573455851542`.
- `getEpochSecond()` = `currentTimeMillis / 1000` (floor).
- `renameFile(parent, old, new)` (112–129): list directory names (exact-case); if `old` present AND `new_temp` absent AND `new` absent → move `old`→`<new>_temp`→`new` (REPLACE_EXISTING). Handles case-only renames on case-insensitive FS. Used by `SRPlugin.moveOldFiles` and `FileAdapter` (02).
- `getRandomEntry(List)` / `(Collection)`: uniform `ThreadLocalRandom.nextInt(size)` (empty → `IllegalArgumentException` from nextInt). Used by `PlayerStorageImpl:279` (random default skin; note it is only called when size != 1), `PlayerSelector`, `RecommendationsState`, `ServiceCheckerService`.
- `getJavaVersion()`: property `java.specification.version` split on `.`: 1 part → that; 2 parts with first `"1"` → second (`1.8`→8); otherwise `IllegalArgumentException("Invalid Java version: %s")`.
- `parseURL(str)`: `URI.create(str).toURL()`; any exception → empty. (Requires an absolute URI with a known protocol handler — e.g. `http`, `https`, `file`, `jar`, `ftp`; a bare name → empty.)
- `sanitizeImageURL(url)` (174–201): parse; if host is `namemc.com` or ends with `.namemc.com` and path starts with `/skin/` → `https://s.namemc.com/i/<rest-of-path>.png`; else unchanged. Used by `MineSkinAPIImpl` before generating a URL skin. Example: `https://namemc.com/skin/7a3f1c2b` → `https://s.namemc.com/i/7a3f1c2b.png`.
- `sanitizeSkinInput(input)` (203–232): parse; if namemc host and path starts with `/profile/` → take the remainder, cut at the first `.` (namemc profile URLs look like `/profile/Notch.1`); if `ValidationUtil.validSkinUrl(remainder)` return remainder, else return the input unchanged. **Bug**: a bare username is never a valid URL, so this effectively always returns the original input (see Quirks). Used by `SkinStorageImpl` (02).
- `formatEpochSeconds/Millis(settings, t, locale)`: `new SimpleDateFormat(messages.dateFormat (default "dd MMMM yyyy"), locale).format(...)` in JVM default time zone. Used by GUIStorage, GUIUtils, SkinCommand, SRCommand.
- `suppliedMap(enumClass, fn)`: EnumMap of fn over all constants.
- `durationFormat(locale, sender, duration)` (252–285): non-positive or zero-second → 1 s; parts days/hours/minutes/seconds (`toXxxPart`); append `"<n><unit> "` for each non-zero part, unit from locale keys `DURATION_DAY|DURATION_DAYS`, `DURATION_HOUR|_HOURS`, `DURATION_MINUTE|_MINUTES`, `DURATION_SECOND|_SECONDS` (singular iff n==1) converted JSON→plain; seconds always appended if nothing else was; trim trailing space. Note there is no space between number and unit unless the locale text contains one. Example (`en`; `locale.json` has `"skinsrestorer.duration_day": " day"` etc., leading space included): 90061 s → `1 day 1 hour 1 minute 1 second`. Used by `SRCommandManager` (cooldown message, other agent).
- `encodeHashToTexturesValue(hash)`: Base64 of `{"textures":{"SKIN":{"url":"https://textures.minecraft.net/texture/<hash>"}}}` (exact, no spaces). Used by mod GUI/adapter (skull items).
- `createDirectoriesSafe(path)`: if not already a directory (follows symlinks) → `createDirectories`; IOException → `IllegalStateException("Failed to create directories: <path>")`.
- `writeIfNeeded(path, content)`: if file exists and content differs → overwrite; if absent → create parent dirs and write; identical → untouched (UTF-8). Used by ConfigMigratorService, FileAdapter, MessageLoader, RecommendationsState.
- `mustSupply(Supplier<Runnable>)`: runs `supplier.get().run()` (helper for exhaustive switch expressions).
- `createInjector()`: jalu injector with `SavedAnnotationsHandler, ProviderHandler, FactoryDependencyHandler, SingletonStoreDependencyHandler, CyclicDependenciesDetector, DefaultInjectionProvider("net.skinsrestorer")` (no @PostConstruct). Not portable; Rust uses explicit construction.

### 5.2 `ValidationUtil` (`utils/ValidationUtil.java`)
- `AXOLOTL_PREFIX = "skinsrestorer-axolotl://"`.
- `invalidMinecraftUsername(str)`: true if `length > 16` or any char outside `[a-zA-Z0-9_-]`. Empty string and 1–2 char names are **valid** (no minimum). Regex equivalent of "valid": `^[A-Za-z0-9_-]{0,16}$`. Used by CacheStorageImpl, MojangAPIImpl, MojangBatchAPI, SkinStorageImpl.
- `validSkinUrl(str)`: true if starts with `skinsrestorer-axolotl://`; else `parseURL` succeeds and protocol is exactly `http` or `https` (lower-case comparison of `URL.getProtocol()`, which Java lower-cases). Used by SkinCommand, SkinPermissionManager, SkinStorageImpl, SkullCommand, SRCommand.

### 5.3 `UUIDUtils` (`utils/UUIDUtils.java`)
- `tryParseUniqueId(str)`: `UUID.fromString` (Java's lenient parser: 5 dash-separated hex groups, each group up to its width, e.g. `1-1-1-1-1` is accepted); on failure, if length == 32 → insert dashes at 8,12,16,20 and parse; else empty.
- `parseUniqueIdNullable(str)`: `UUID.fromString` or null.
- `convertToDashed(32hex)`; `convertToNoDashes(uuid)` = lower-case 32 hex.

### 5.4 `LocaleParser`, `TranslationReader`
- `parseLocale(s)`: null → empty; split on `_`: 1 part → `Locale(lang)`, 2 parts → `Locale(lang, country)`, else empty. `parseLocaleStrict` same but throws `IllegalArgumentException("Invalid locale: %s")`. Used by MessageLoader, LocaleProperty, WrapperPlayer.
- `readJsonTranslation(str)`: parse JSON object, return `LinkedHashMap<key, value.getAsString()>` (insertion order; non-primitive values throw). Used by MessageLoader.

### 5.5 Small helpers
- `ExpiringSet<E>(duration, unit)` (`utils/ExpiringSet.java`): HashMap item→expiry epoch-second (`now + lifetime_seconds`); `add`/`contains` first purge entries with `expiry < now`. Used only by `SRCommand:92` (`quotesHelpCache`, 5 minutes).
- `RateLimitBackoff` (`utils/RateLimitBackoff.java`): per-endpoint-key map `untilMillis`. `isRateLimited(key)`: absent → false; `now >= until` → remove, false; else true. `getRemainingMs`. `markRateLimited(key, response)`: backoff = `Retry-After` header (tries key `Retry-After` then `retry-after`, first value, trimmed, parsed as integer **seconds**, used only if > 0) else default **60 000 ms**; `markRateLimited(key)` = default. HTTP-date Retry-After values fall back to 60 s. Used by MojangAPIImpl, MojangBatchAPI (03).
- `RunOnce`: AtomicBoolean CAS; runs the runnable at most once per instance.
- `ProviderSelector<P>`: first `add(check, provider)` whose check is true wins (later adds ignored, provider evaluated lazily only on win); `get()` → value or NPE `"No provider available"`. Used by `SRBukkitAdapter`.
- `Tristate { FALSE, TRUE, UNDEFINED }`, `fromBoolean`, `asBoolean()` (= `this == TRUE`). Used by permission checks (other agent).
- `ByteBufWriter`: `Consumer<SROutputWriter>` with `toByteArray()` (DataOutputStream into byte array).
- `SRFunction.Function1..6`: functional interfaces for codecs.
- `CodeComment`: runtime annotation carrying comment strings (documentation only).
- `AuthLibHelper.getPropertyName/Value/Signature(obj)`: reflectively read fields `name`, `value`, `signature` from a GameProfile `Property` (Bukkit/Bungee appliers; not relevant to Pumpkin).
- `ReflectionUtil`: `classExists(name…)` (any of), `getEnum(class, name)` (case-insensitive) / `(class, ordinal)` / `(class, subclassName, name)`, `getField`, `getObject`, `getFieldByType(List)` (by simple type name, case-insensitive, walking superclasses), `invokeConstructor`, `invokeObjectMethod`, `invokeStaticMethod`, `ParameterPair`. Errors: `"Enum constant not found %s"`, `"Sub class %s of %s not found!"`, `"Could not find field of type %s in %s"`, `"Could not find constructor with args %s in %s"`. Not portable / not needed.

### 5.6 `MetricsCounter`
See §2.8. Enums verbatim: `CommandType { SKIN_ROOT_HELP, SKIN_HELP, SKIN_SET, SKIN_CLEAR, SKIN_RANDOM, SKIN_SEARCH, SKIN_EDIT, SKIN_UPDATE, SKIN_URL, SKIN_UNDO, SKIN_HISTORY, SKIN_FAVOURITE, SKIN_FAVOURITES, SKIN_GUI }`; `Service { MINESKIN_CALLS, MOJANG_UUID, MOJANG_PROFILE, ELYBY_UUID, ECLIPSE_UUID, ECLIPSE_PROFILE, ELYBY_PROFILE }`.

---

## 6. Exceptions (`exception/**`)
| class | extends | constructors / behaviour |
|---|---|---|
| `InitializeException` | `Exception` | `(Exception e)`; thrown by `loadStorage`, aborts startup |
| `DataRequestExceptionShared` | API `DataRequestException` (01) | `(String message)`, `(Throwable cause)`. Thrown by CacheStorageImpl, HttpResponse JSON parse failure (`JsonSyntaxException` wrapped), MineSkinAPIImpl, MojangAPIImpl, MojangBatchAPI, UpdateCheckerGitHub |
| `MineSkinExceptionShared` | API `MineSkinException` + `TranslatableException` | `(Message key, TagResolver... args)` — `getMessage()` = `key.toString()` (enum name); `(MineSkinException cause)` **casts** cause to `MineSkinExceptionShared` (ClassCastException otherwise); `(MineSkinExceptionShared cause)` copies key+args and sets cause. `getMessageOptional(foreign, locale)` = `locale.getMessageOptional(foreign, key, args)`. Thrown by MineSkinAPIImpl (03) |
| `TranslatableException` | interface | `Optional<ComponentString> getMessageOptional(SRForeign, SkinsRestorerLocale)` — commands render the localised message (other agent) |
| `UpdateException` | `Exception` | `(msg)`, `(msg, cause)`; UpdateDownloaderGithub |

Port: a Rust error enum with variants `DataRequest(String)`, `MineSkin { key: MessageKey, args }`, `Initialize`, `Update`; user-facing rendering uses the locale key.

---

## 7. Environment info (`info/**`)
- `Platform` enum (friendlyName, PlatformType): `BUKKIT("Bukkit", SERVER)`, `FABRIC("Fabric", SERVER)`, `NEO_FORGE("NeoForge", SERVER)`, `BUNGEE_CORD("BungeeCord", PROXY)`, `VELOCITY("Velocity", PROXY)`; `getPlatformDescription()` = `"<friendlyName> <Server|Proxy>"`, e.g. `Bukkit Server`. No Pumpkin entry — a port picks its own (e.g. `PUMPKIN("Pumpkin", SERVER)`) and the user agent becomes `SkinsRestorer/<ver> (PUMPKIN)` (or a port-specific UA).
- `PlatformType { SERVER("Server"), PROXY("Proxy") }`.
- `ClassInfo` singleton: class-presence flags — spigot `org.spigotmc.SpigotConfig`; paper `com.destroystokyo.paper.PaperConfig` or `io.papermc.paper.configuration.Configuration`; craftBukkit `org.bukkit.Bukkit`; folia `io.papermc.paper.threadedregions.RegionizedServerInitEvent`; bungeecord `net.md_5.bungee.BungeeCord`; velocity `com.velocitypowered.proxy.Velocity`.
- `EnvironmentInfo(hybrid, platform, platformType, classInfo)`; `hybrid` = (BungeeCord platform with Velocity classes) or (Velocity platform with BungeeCord classes). Used by DumpService/DumpInfo (03).
- `PlatformInfo(platformName, platformVendor, platformVersion, plugins)`; `PluginInfo(enabled, id, name, version, entryPoint, links, authors)` with `parsedVersion()` = `SemanticVersion.fromString(version)`. Used in dumps and plugin lookups.

---

## 8. Floodgate (`floodgate/**`)
- `FloodgateUtil.isFloodgateBedrockPlayer(uuid)`: `FloodgateApi.getInstance().isFloodgateId(uuid)`; any `Throwable` (incl. class missing) → false. Called from `PlayerStorageImpl:243` — Bedrock players get **no Java fallback skin** (after an explicitly set skin is checked, before premium/default lookup; debug `"Player %s is a Floodgate player, not searching for java skin."`), and from `OfflineModeWarningService`.
- `FloodgateUtil.registerListener(injector)`: subscribe `FloodgateListener` to Floodgate `SkinApplyEvent`; INFO `"Floodgate skin listener registered"`; any Throwable → SEVERE `"Failed to register Floodgate skin listener (Is floodgate and SkinsRestorer up to date?)"`.
- `FloodgateListener.accept(event)`: debug `"Handling Floodgate skin apply for %s (%s)"` (correct username, correct uuid); `playerStorage.getSkinForPlayer(correctUuid, correctUsername, true)` (third arg = online-mode flag `true`; see 02 for resolution); if present → `event.newSkin(SkinData(value, signature))`; `DataRequestException` → WARN `"Failed to get skin for %s (%s)"` with exception.
Pumpkin has no Floodgate; Geyser support would be a future, optional hook.

---

## 9. HTTP client wrapper (`connections/http/HttpClient.java`, `HttpResponse.java`) — brief
`execute(uri, requestBody?, accepts, userAgent, method, headers, timeoutMs)` (lines 74–127):
1. `advanced.noConnections` true → `IOException("Connections are disabled.")`.
2. Protocol must be `https` → else `IOException("Only HTTPS is supported.")`.
3. debug `"Sending %s request to %s with body: %s"` (body record toString or `null`).
4. `HttpsURLConnection`: method; connect AND read timeout = `timeout` ms; no caches; headers `Accept: <accepts content type>` (only `application/json` exists), `User-Agent: <userAgent>`, then caller headers (may override).
5. If body: `Content-Type: application/json`, fixed-length UTF-8 body.
6. Response: input stream, or on IOException (4xx/5xx) the error stream (debug `"Failed to get input stream, falling back to error stream."`); both null → `IOException("Both input stream and error stream are null.")`. Body read fully as UTF-8.
7. debug `"Response body: <body with \n and \r removed>"`, `"Response code: %d"`, `"Request took %dms."`.
`HttpResponse(statusCode, body, headers)`; `getBodyAs(class|type)` = Gson; `JsonSyntaxException` → `DataRequestExceptionShared`. No proxy support beyond JVM system properties, no retries, redirects follow JVM defaults (HttpsURLConnection follows same-protocol redirects). Methods: `GET, POST, PUT, DELETE`. Per-endpoint timeouts/headers: 03-connections.

---

## 10. Quirks and edge cases
1. **Startup failure is non-fatal**: any exception during `startup` is only logged; the plugin remains enabled without storage/commands/listeners. The `"Disabling SkinsRestorer."` text in `loadStorage` is false. Only the update checker is forced on (`SRBootstrapper.java:71-78`).
2. **revertSettings changes are in-memory**; `config.yml` still shows the original value. A `/sr reload` re-applies them because `loadConfig` reruns.
3. `remountPlayerOnSkinUpdate` is silently forced false when dismount is false (no log).
4. `perSkinPermissionsConsent` check only warns at startup.
5. Floodgate is registered *before* `registerAPI` on proxies and *after* on servers; on servers in proxy mode it is registered only when the proxy API (DB storage) is active.
6. `getUserAgent()` uses the enum **name** (`BUKKIT`), not the friendly name.
7. `SRLogger` always runs the ANSI converter and appends `§r` even when `color == false` (Velocity), so ANSI reset codes are always emitted. `BOLD` maps to `ESC[21m`, which many terminals interpret as "double underline"/"bold off".
8. `SRLogger.debug(msg, throwable)` logs at WARNING, not INFO.
9. `SRServerPlugin.checkProxyMode` logs `"Failed to create proxy warning file"` when it actually fails to **delete** the legacy README file.
10. `ProxyAckTracker`: nack count increments per *unacknowledged send* (each skin update to an unverified server schedules a 30 s check), so three updates within 30 s to a server whose ack is merely slow can mark it broken; once broken it is never re-checked but still verified later if an ack arrives (verified set is independent). The ack UUID is never matched.
11. `MetricsCounter` uses `EnumMap.computeIfAbsent` from multiple threads (not thread-safe); `ExpiringSet` uses a plain `HashMap` (not thread-safe).
12. `uses_mysql` reports `false` for PostgreSQL.
13. `sanitizeSkinInput` namemc profile branch is effectively dead: it checks `validSkinUrl(username)`, which is false for a plain username, so the original URL is returned. A 1:1 port should replicate (input unchanged) unless deliberately fixing; note it in the port docs.
14. `sanitizeImageURL` keeps any query string out (uses `getPath`) but keeps any further path segments: `/skin/abc/def` → `https://s.namemc.com/i/abc/def.png`.
15. `invalidMinecraftUsername` accepts the empty string and `-`; there is no minimum length.
16. `UUID.fromString` leniency: `tryParseUniqueId("1-2-3-4-5")` succeeds (→ `00000001-0002-0003-0004-000000000005`). A strict Rust `Uuid::parse_str` rejects it; to be 1:1 implement Java's lenient parse (5 groups split by `-`, each parsed as hex, group widths ≤ 8/4/4/4/12, total length ≤ 36).
17. `hashSha256ToLong` is a signed big-endian i64 — the sign matters if used in file names (see 02).
18. Codec strings are Java **modified** UTF-8, not standard UTF-8 (NUL and astral chars differ) and limited to 65535 bytes; GUI pages are gzip-wrapped with no length prefix (must be last field).
19. Unknown channel/action/enum ids never fail decoding — they map to defaults (`unknown`, `unknownAction`, `CLASSIC`, `CUSTOM`, `dirt`, `other`, `select`).
20. `MineSkinExceptionShared(MineSkinException)` performs an unchecked cast.
21. `writeIfNeeded` compares full contents; it never touches identical files (preserves mtime).
22. `getRandomEntry` on an empty collection throws.
23. JVM reload guard uses a system property that survives plugin reloads; in WASM the analogous "already loaded" state would not exist.
24. `shutdownHooks` is never populated by shared code; storage pools/executors are not closed in `shutdown()` (platform `shutdownCleanup` only).
25. `RateLimitBackoff` ignores HTTP-date `Retry-After` and zero/negative values (→ 60 s).

---

## 11. Called from / calls into

**Called from other agent's areas**
| my item | called from |
|---|---|
| `SRPlugin.initCommands/initProxyCommands` | registers `SRCommand`, `SkinCommand`, `SkullCommand`, `GUICommand`, `SRProxyCommand` (commands) |
| `SRPlugin.loadConfig/loadLocales` | `/sr reload` (SRCommand) re-invokes config + locales |
| `SRPlugin.setOutdated/isOutdated`, `initUpdateCheck` | UpdateCheckerGitHub, AdminInfoListenerAdapter, UpdateCheckInit |
| `SRPlatformInit.*` | implemented by platform inits (`SRBukkitInit` etc.): listeners, permissions, GUI listener, message channel |
| `SRServerPlugin.isProxyMode` | MetricsCounter, listeners/commands deciding proxy behaviour |
| `MetricsCounter.increment(CommandType)` | SkinCommand, GUICommand |
| `ExpiringSet` | SRCommand (`quotesHelpCache`) |
| `durationFormat` | SRCommandManager (cooldowns) |
| `formatEpochSeconds/Millis` | GUIStorage, GUIUtils, SkinCommand, SRCommand |
| `ValidationUtil.validSkinUrl` | SkinCommand, SkullCommand, SRCommand, SkinPermissionManager |
| `UUIDUtils.tryParseUniqueId` | PlayerSelectorArgumentParser, SRCommand |
| `LocaleParser`, `TranslationReader`, `writeIfNeeded` | MessageLoader, LocaleProperty, WrapperPlayer |
| `Tristate` | Permission, WrapperCommandSender |
| codecs, `MESSAGE_CHANNEL`, `ProxyAckTracker`, `RunOnce` | SRServerMessageAdapter, SRProxyMessageAdapter, SkinApplierBungee/Velocity, platform inits, WrapperPlayer, GUI (SRInventory) |
| `TranslatableException` | command error rendering |
| `SRPlatformAdapter.openGUI/giveSkullItem` | GUICommand / SkullCommand |

**Calls into sibling specs**
- 01 (API/model): `SkinsRestorerProvider.setApi`, `SharedSkinsRestorer`, `SharedSkinApplier`, `EventBusImpl`, `SkinProperty`, `SkinIdentifier`, `DataRequestException`, `MineSkinException`.
- 02 (storage): `FileAdapter`, `MySQLAdapter/Provider`, `PostgreSQLAdapter/Provider`, `AdapterReference`, `SkinStorageImpl.preloadDefaultSkins`, `PlayerStorageImpl.getSkinForPlayer` (Floodgate), `hashSha256*`/`renameFile` in FileAdapter.
- 03 (connections): `MojangAPIImpl`, `MineSkinAPIImpl`, `ServiceCheckerService`, `RecommendationsState`, `DumpService`, `HttpClient`, `RateLimitBackoff`, `MetricsCounter.Service` increments, user agent.
- 04 (config): every property referenced above (`dev.debug`, `database.type`, `server.proxyMode.detection`, `server.proxyMode.api`, `storage.defaultSkins.*`, `commands.*`, `server.dismount/remountPlayerOnSkinUpdate`, `messages.dateFormat`, `advanced.noConnections`), `ConfigMigratorService`.
