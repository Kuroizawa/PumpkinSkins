# 04 — Configuration (`shared/config/**`)

Source: SkinsRestorer commit `162ed40` (15.12.7-SNAPSHOT), read-only copy at
`.reference/skinsrestorer`. Unless stated otherwise, paths are relative to
`shared/src/main/java/net/skinsrestorer/shared/`. `X.java:N` means line N of that file.

Scope: every config key in `config/*.java`, the config migration service, the
post-load corrections ("revertSettings"), the custom property types, and, for each key,
every place in `shared/`, `api/` and the platform modules where it is read and what it
changes. The locale texts behind `Message.*` keys are catalogued by the other agent.

---

## 1. Overview

### 1.1 Library and file

- Config library: **ConfigMe**, a SkinsRestorer fork: `com.github.SkinsRestorer:ConfigMe`, version
  `beefdbdf7e` (`gradle/libs.versions.toml:31,84`). No ConfigMe source is vendored in the repo.
  The library behaviour described in §1.3 is standard ConfigMe 1.x behaviour, not code in this
  repo. It is marked *(ConfigMe)*.
- File: `<dataFolder>/config.yml`. On Bukkit the data folder is `plugins/SkinsRestorer/`
  (`plugin/SRPlugin.java:136`).
- Built once in `SRPlugin.loadConfig()` (`plugin/SRPlugin.java:132-160`):

```java
SettingsManagerBuilder.withYamlFile(dataFolder.resolve("config.yml"))
    .configurationData(CommentsConfig, MessageConfig, DatabaseConfig, CommandConfig,
                       GUIConfig, StorageConfig, ProxyConfig, ServerConfig, LoginConfig,
                       APIConfig, AdvancedConfig, DevConfig)
    .migrationService(ConfigMigratorService)
    .create();
```

  This order sets the order of sections in the written YAML file *(ConfigMe)*:
  header comment → `messages` → `database` → `commands` → `gui` → `storage` → `proxy` →
  `server` → `login` → `api` → `advanced` → `dev` → footer comment. Inside a section, keys are
  written in field declaration order.

### 1.2 Load / reload sequence (`plugin/SRPlugin.java:132-195`)

`loadConfig()` runs at startup, as the first real step of `SRPlugin.startup()`
(`plugin/SRPlugin.java:338-339`, "Load config (Also configures logger)"), and on `/sr reload`
(`commands/SRCommand.java:134`).

1. If no `SettingsManager` is registered yet, build it as in §1.1 and register it in the injector.
   Otherwise call `settings.reload()` (`SRPlugin.java:133-155`).
2. `logger.setDebug(settings.getProperty(DevConfig.DEBUG) || unitTest)` (`SRPlugin.java:158`).
3. `revertSettings(settings)` (§9.1) changes a few values **in memory**. Nothing in the code
   ever calls `settings.save()` (a grep for `.save()` finds nothing), so these changes are never
   written to disk. ConfigMe itself only saves during load/reload when the migration service
   returns `MIGRATION_REQUIRED`.

`/sr reload` (`commands/SRCommand.java:133-148`) runs, in this order: `plugin.loadConfig()`,
`plugin.loadLocales()` (an IOException is logged as `"Failed to load locales"`),
`plugin.loadStorage()` (an InitializeException is logged as `"Failed to load storage"`), then
sends `Message.SUCCESS_ADMIN_RELOAD`. `loadStorage()` reconnects the database and runs
`skinStorage.preloadDefaultSkins()` again (`SRPlugin.java:233-264`).

Values read only at startup, which reload does **not** apply: the `commands.disable*Command`
keys (commands are registered once, `SRPlugin.java:109-125`), `server.proxyMode.*`
(`SRServerPlugin.checkProxyMode`, startup only), `advanced.enablePaperJoinListener` (listener
registration, `bukkit/.../SRBukkitInit.java:172-183`) and `api.fetchRecommendedSkins` (the
schedule is created at startup, `SRPlugin.java:378`). Every other key is read on each use
through `settings.getProperty(...)`, so a reload applies it immediately.

### 1.3 Generic value handling *(ConfigMe + `ConfigHelpers`)*

- **Missing file:** created with all defaults and comments.
- **Missing key / wrong type:** the default is used. The property is then "not valid in
  resource", so `checkAndMigrate` returns `MIGRATION_REQUIRED` (`ConfigMigratorService.java:30-36`)
  and ConfigMe rewrites the whole file with the current values. This is how keys added in new
  versions appear in old files.
- **Unknown/old keys** that no property declares are dropped whenever the file is rewritten
  *(ConfigMe exports only declared properties)*.
- **`newCappedProperty(path, default, min, max)`** (`ConfigHelpers.java:22-34`): a `TypeBasedProperty<Integer>`
  whose converter is `object instanceof Number num ? Math.clamp(num.intValue(), min, max) : null`.
  - Any YAML number is accepted. Floats are truncated toward zero by `intValue()` (`2.9`→`2`).
  - A number out of range is **clamped silently**. No error is recorded, so it counts as valid
    and the file keeps the out-of-range literal. Only the in-memory value is clamped.
  - A non-number, including a quoted string `"30"`, converts to `null` → default, and the file
    is rewritten.
- **Enums** (`database.type`, `server.proxyMode.detection`): `newProperty(Class<E>, path, default)`
  uses ConfigMe's enum type. The value matches the constant name. Whether the match ignores case is
  ConfigMe-version dependent and could not be verified in-repo (see §17). An invalid value falls
  back to the default and causes a rewrite.
- **Locale properties** use `LocaleProperty` (§1.4).
- **`storage.defaultSkins.list`** uses a custom element type (§6, `StorageConfig.java:38-48`).

### 1.4 `LocaleProperty` (`config/LocaleProperty.java`, `utils/LocaleParser.java`)

- `convert(object)` = `LocaleParser.parseLocale(object == null ? null : object.toString()).orElse(null)`
  (`LocaleProperty.java:36-39`).
- `parseLocale(s)` (`utils/LocaleParser.java`):
  1. `null` → `Optional.empty()`.
  2. `split = s.split("_")`.
  3. One part → `Locale.of(split[0])`. Two parts → `Locale.of(split[0], split[1])`.
     Anything else (`"a_b_c"`) → empty, which gives the default plus a rewrite.
- Export: `value.toString()` (`LocaleProperty.java:42-44`), for example `en`, `en_US`, `de_DE`.
- `Locale.of` lowercases the language and uppercases the country, so `EN_us` becomes `en_US`.
- `"en-US"` has no underscore. It parses as a one-part locale whose language is `"en-us"`
  (Java normalises it to lower case), which matches no translation (see §14).

---

## 2. Header/footer comments (`config/CommentsConfig.java`)

A `SettingsHolder` with no properties. It only registers the root comment `""` and the footer.
In ConfigMe comments, a line `"\n"` is an empty line, and a line that starts with `"\n"` is
written after a line break **without** the `# ` prefix *(ConfigMe)*. That is why the section
banners spell out `# ... #` themselves. Every other line is written as `# <text>`.

Header (`CommentsConfig.java:28-55`), verbatim list of comment lines:

```
"\n##################################"
"\n#      SkinsRestorer config      #"
"\n##################################"
"\n"
"Thank you for using SkinsRestorer."
"\n"
"Read the installation guide before you request support:"
"https://skinsrestorer.net/docs/installation"
"\n"
"Configuration guides:"
"General configuration: https://skinsrestorer.net/docs/configuration"
"Commands and permissions: https://skinsrestorer.net/docs/configuration/commands-permissions"
"Translations and messages: https://skinsrestorer.net/docs/configuration/locale-translations"
"\n"
"If you have a problem, read the troubleshooting guide:"
"https://skinsrestorer.net/docs/troubleshooting"
"For more support, join the Discord server: https://skinsrestorer.net/discord"
"\n"
"Installation guide: https://skinsrestorer.net/docs/installation"
"\n"
"WARNING: Proxy networks require SkinsRestorer on the proxy and every backend server."
"Configure every backend server to accept connections from the proxy."
"Use the same SkinsRestorer configuration on each proxy and backend server."
"Proxy installation guide: https://skinsrestorer.net/docs/installation"
```

Footer (`CommentsConfig.java:56-76`):

```
"\n"
"\n# End #"
"\n"
"Useful tools:"
""
"SkinFile Generator:"
"Upload a custom skin and download a .skin file for the SkinsRestorer skins folder."
"https://generator.skinsrestorer.net"
""
"SkinSystem:"
"Host a website that connects to AuthMe and lets players upload custom skins."
"https://github.com/SkinsRestorer/SkinSystem"
""
"\n# Useful Links #"
"Website: https://skinsrestorer.net"
"Docs: https://skinsrestorer.net/docs"
"Spigot: https://skinsrestorer.net/spigot"
"GitHub: https://github.com/SkinsRestorer/SkinsRestorer"
"Discord: https://skinsrestorer.net/discord"
```

---

## 3. `messages.*` (`config/MessageConfig.java`)

Section comment (`MessageConfig.java:56-66`): `"\n"`, `"\n##########"`, `"\n# Locale #"`,
`"\n##########"`, `"\n"`, `"Controls message languages and formatting."`,
`"Translation guide: https://skinsrestorer.net/docs/configuration/locale-translations"`.

| Path | Type | Default | Constraint | Line |
|---|---|---|---|---|
| `messages.locale` | Locale | `Locale.ENGLISH` (exported `en`) | §1.4 | `MessageConfig.java:35` |
| `messages.consoleLocale` | Locale | `Locale.ENGLISH` (`en`) | §1.4 | `:42` |
| `messages.disablePrefix` | boolean | `false` | — | `:44` |
| `messages.perIssuerLocale` | boolean | `true` | — | `:49` |
| `messages.dateFormat` | string | `"dd MMMM yyyy"` | — | `:54` |

Comments, verbatim:
- `locale`: "The default locale code for player messages and commands." / "Use an underscore between the language and country codes. Example: en_US"
- `consoleLocale`: "The locale code for console messages and commands." / "This value can differ from the player locale." / "Support is primarily available in English, so the default value is recommended." / "Use an underscore between the language and country codes. Example: en_US"
- `disablePrefix`: "Removes the SkinsRestorer prefix from messages."
- `perIssuerLocale`: "Uses each player's client locale when a translation is available." / "When disabled, all players use messages.locale."
- `dateFormat`: "The date format for plugin messages. Format reference:" / "https://docs.oracle.com/en/java/javase/17/docs/api/java.base/java/time/format/DateTimeFormatter.html"

Behaviour:
- **`messages.locale`**
  - It is the `defaultForeign` of `SkinsRestorerLocale`, the locale used when there is no
    message target (`subjects/messages/SkinsRestorerLocale.java:43`).
  - It is the player locale when `perIssuerLocale` is false, or when the client locale cannot
    be parsed or is unavailable (`bukkit/.../wrapper/WrapperPlayer.java:37-48`; same pattern in
    bungee `WrapperPlayer.java:40-45`, velocity `:43-48` and mod `:48-56`).
- **`messages.consoleLocale`**: locale of every non-player sender
  (`subjects/AbstractSRCommandSender.java:37-40`).
- **`messages.perIssuerLocale`**: the player-locale algorithm (Bukkit, `WrapperPlayer.java:37-48`):
  1. If `!perIssuerLocale`, return `messages.locale`.
  2. Otherwise return `LocaleParser.parseLocale(player.getLocale())` (the client's locale string,
     e.g. `en_us`). If that is empty, or the platform throws `NoSuchMethodError`, return
     `messages.locale`.
  3. The fallback from a parsed but untranslated locale to a known language is handled in the
     locale manager (other agent).
- **`messages.disablePrefix`**: a message with a parent wraps itself into that parent as the
  `<message>` placeholder. When the parent is `Message.PREFIX_FORMAT` and `disablePrefix` is true,
  the wrapping stops and the message is shown without prefix
  (`SkinsRestorerLocale.java:83-91`). Other parents still apply.
- **`messages.dateFormat`**:
  - The value is a `java.text.SimpleDateFormat` pattern, not a `DateTimeFormatter` pattern, even
    though the comment links to `DateTimeFormatter`. It is created per call with the
    sender/player locale: `new SimpleDateFormat(pattern, locale).format(new Date(epochMillis))`
    (`utils/SRHelpers.java:234-241`).
  - It is used for `/sr info` timestamps and expiry (`commands/SRCommand.java:323-325`) and for
    the GUI "favourite since" lore (`gui/GUIUtils.java:91-92`).
  - The default renders `06 December 2026` in English.
  - An invalid pattern throws `IllegalArgumentException` at format time, not at load time.

---

## 4. `database.*` (`config/DatabaseConfig.java`)

Section comment (`DatabaseConfig.java:33-46`): `"\n"`, `"\n############"`, `"\n# Database #"`,
`"\n############"`, `"\n"`,
"Database storage is useful for large networks that share many skins.",
"Set database.type to FILE, MYSQL, or POSTGRESQL.",
"Make sure that the database user has the required permissions.",
"If you use certificate or SSL authentication, set database.connectionOptions.",
"If you do not use SSL, change sslMode=trust to sslMode=disable."

| Path | Type | Default | Constraint | Comment | Line |
|---|---|---|---|---|---|
| `database.type` | enum `DatabaseType {FILE, MYSQL, POSTGRESQL}` | `FILE` | enum | "Selects the storage type. Valid values are FILE, MYSQL, and POSTGRESQL." | `DatabaseConfig.java:23` |
| `database.host` | string | `"localhost"` | — | — | `:24` |
| `database.port` | int | `3306` | clamp [1, 65535] | — | `:25` |
| `database.database` | string | `"db"` | — | — | `:26` |
| `database.username` | string | `"root"` | — | — | `:27` |
| `database.password` | string | `"pass"` | — | — | `:28` |
| `database.maxPoolSize` | int | `10` | clamp [1, 1000] | — | `:29` |
| `database.tablePrefix` | string | `"sr_"` | — | — | `:30` |
| `database.connectionOptions` | string | `"sslMode=trust&serverTimezone=UTC"` | — | — | `:31` |

Behaviour (the storage spec `02-storage.md` has the schemas):
- **`database.type`**
  - Selects the `StorageAdapter` in `SRPlugin.loadStorage()`
    (`plugin/SRPlugin.java:233-259`): `FILE` → `FileAdapter`; `POSTGRESQL` →
    `PostgreSQLProvider.initPool()`, `PostgreSQLAdapter.init()`, log `"Connected to PostgreSQL!"`;
    `MYSQL` → `MySQLProvider.initPool()`, `MySQLAdapter.init()`, log `"Connected to MySQL!"`.
  - On a SQLException or RuntimeException, the error names `"file storage"`, `"MySQL"` or
    `"PostgreSQL"` (`SRPlugin.java:265-270`).
  - In proxy mode with `server.proxyMode.api` enabled, `FILE` disables storage on the backend
    (§8.3, `plugin/SRServerPlugin.java:104-114`).
  - Also used for the metrics `usesMySQL()` value, which is `"true"` only for MYSQL
    (`utils/MetricsCounter.java:41-44`), and for the dump storage type
    (`connections/DumpService.java:118-128`).
- **MySQL/MariaDB connection** (`storage/adapter/mysql/MySQLProvider.java:42-54`):
  - JDBC URL: `"jdbc:mariadb://%s:%d/%s?maxPoolSize=%d&%s".formatted(host, port, database, maxPoolSize, options)`
    with the MariaDB driver pool `Pools.retrievePool(configuration.clone(username, password))`.
  - The `&` is always present, so empty options produce a trailing `&`.
- **PostgreSQL connection** (`storage/adapter/postgresql/PostgreSQLProvider.java:43-76`):
  - URL: `"jdbc:postgresql://" + host + ":" + port + "/" + database`, plus `"?" + options` only
    if `options != null && !options.isBlank()`.
  - HikariCP with driver `org.postgresql.Driver`, `maximumPoolSize = maxPoolSize`, pool name
    `"SkinsRestorer-PostgreSQL"`. Any previous data source is closed first.
  - The default port is still 3306. PostgreSQL users must set 5432 themselves.
- **`database.tablePrefix`**: prepended to every table name, with no escaping.
  - MySQL (`MySQLAdapter.java:873-913`): `custom_skins`, `url_skins`, `url_index`,
    `player_skins`, `players`, `player_history`, `player_favourites`, `cooldowns`, `cache`,
    `legacy_players`, `legacy_skins`.
  - PostgreSQL (`PostgreSQLAdapter.java:715-747`): the first nine only (no legacy tables).
- Dump: every key under `database.` is excluded from `/sr dump` (`connections/DumpService.java:97-100`).

---

## 5. `commands.*` (`config/CommandConfig.java`)

Section comments (`CommandConfig.java:105-124`):
- `commands`: `"\n"`, `"\n############"`, `"\n# Commands #"`, `"\n############"`, `"\n"`, "Controls command behavior.", "Command and permission guide: https://skinsrestorer.net/docs/configuration/commands-permissions"
- `commands.disabledSkins`: "Players cannot use skins in this list." / "The 'skinsrestorer.bypassdisabled' permission bypasses this restriction."
- `commands.restrictSkinUrls`: "When enabled, /skin url accepts URLs only from domains in this list." / "Use this option to restrict skins to trusted image hosts."

Constant: `CONSENT_MESSAGE = "I will follow the rules"` (`CommandConfig.java:39`).
`SharedGUI.HEAD_COUNT_PER_PAGE = 9 * 4 = 36` (`gui/SharedGUI.java:36`).

| Path | Type | Default | Constraint | Line |
|---|---|---|---|---|
| `commands.forceDefaultPermissions` | boolean | `true` | — | `CommandConfig.java:27` |
| `commands.skinChangeCooldown` | int (s) | `30` | clamp [0, MAX_INT] | `:34` |
| `commands.skullGetCooldown` | int (s) | `30` | clamp [0, MAX_INT] | `:41` |
| `commands.skinErrorCooldown` | int (s) | `5` | clamp [0, MAX_INT] | `:43` |
| `commands.skullErrorCooldown` | int (s) | `5` | clamp [0, MAX_INT] | `:44` |
| `commands.restrictSkinUrls.enabled` | boolean | `false` | — | `:45` |
| `commands.restrictSkinUrls.list` | list<string> | the 8 URL prefixes below | — | `:47-56` |
| `commands.disabledSkins.enabled` | boolean | `false` | — | `:57` |
| `commands.disabledSkins.list` | list<string> | `["steve", "owner"]` | — | `:58` |
| `commands.perSkinPermissionsConsent` | string | `""` | — | `:67` |
| `commands.perSkinPermissions` | boolean | `false` | — | `:75` |
| `commands.maxHistoryLength` | int | `36` (`HEAD_COUNT_PER_PAGE`) | clamp [0, MAX_INT] | `:81` |
| `commands.maxFavouriteLength` | int | `180` (`HEAD_COUNT_PER_PAGE * 5`) | clamp [0, MAX_INT] | `:87` |
| `commands.customHelp.enabled` | boolean | `false` | — | `:93` |
| `commands.customHelp.message` | list<string> (MiniMessage) | 3 lines below | — | `:97-101` |
| `commands.disableSkinCommand` | boolean | `false` | — | `:108` |
| `commands.disableSkullCommand` | boolean | `false` | — | `:115` |
| `commands.disableGUICommand` | boolean | `false` | — | `:122` |

Default `restrictSkinUrls.list`, in order: `https://i.imgur.com`, `http://i.imgur.com`,
`https://storage.googleapis.com`, `http://storage.googleapis.com`, `https://cdn.discordapp.com`,
`http://cdn.discordapp.com`, `https://textures.minecraft.net`, `http://textures.minecraft.net`.

Default `customHelp.message`: `"<yellow>Skin plugin Help"`, `"<gray>---------------------"`,
`"<gray>/skin set <skin> - <yellow>Set your skin"`.

Comments, verbatim (keys without a row here have no comment):
- `forceDefaultPermissions`: "The 'skinsrestorer.player' permission grants access to player commands." / "When enabled, SkinsRestorer grants this permission to all players." / "When disabled, grant the permission through your permission plugin." / "SkinsRestorer ignores this option on platforms that support default permissions."
- `skinChangeCooldown`: "The cooldown, in seconds, between skin changes." / "A value of 0 disables the cooldown." / "Skin errors use commands.skinErrorCooldown instead." / "The 'skinsrestorer.bypasscooldown' permission bypasses this cooldown."
- `skullGetCooldown`: "The cooldown, in seconds, between skull requests." / "A value of 0 disables the cooldown." / "Skull errors use commands.skullErrorCooldown instead." / "The 'skinsrestorer.bypasscooldown' permission bypasses this cooldown."
- `perSkinPermissionsConsent`: "To enable per-skin permissions, you must accept these rules:" / "- Players must not pay to use their own skin." / "- Do not replace player skins with Steve to require payment." / "- You can charge for custom skins that you provide." / "If you accept these rules, set this value to: 'I will follow the rules'"
- `perSkinPermissions`: "Enables permissions for individual skins." / "Examples: skinsrestorer.skin.xknat and skinsrestorer.skin.Pistonmaster" / "The 'skinsrestorer.ownskin' permission lets players use /skin set <their own name>." / "Configure the required permissions before you enable this option." / "You must also accept the rules in commands.perSkinPermissionsConsent."
- `maxHistoryLength`: "The maximum number of skins in each player's history." / "The /skin undo command uses this history." / "A value of 0 disables skin history."
- `maxFavouriteLength`: "The maximum number of favourite skins for each player." / "The /skin favourite command uses this limit." / "A value of 0 disables favourites."
- `customHelp.enabled`: "Replaces the translated /skin help message with a custom message." / "This option changes only the message for /skin without arguments." / "It does not change error messages or subcommand help."
- `customHelp.message`: "The custom message for /skin without arguments."
- `disableSkinCommand`: "WARNING:" / "This option prevents SkinsRestorer from registering the /skin command." / "Enable it only when another plugin provides /skin or when you do not want this command." / "Restart the server after you change this option."
- `disableSkullCommand`: same four lines with `/skull` and "...provides /skull or when you do not want this command."
- `disableGUICommand`: "WARNING:" / "This option prevents SkinsRestorer from registering the /skins command." / "Enable it only when another plugin provides /skins or when you do not want the GUI command." / "Restart the server after you change this option."

Behaviour:
- **`forceDefaultPermissions`**
  - Startup and reload (`SRPlugin.java:179-186`): if the value is true and
    `adapter.supportsDefaultPermissions()`, it is set to false in memory and the debug line
    `"Disabling enforcing default permissions"` is logged. Otherwise the info line
    `"Enforcing default permissions plugin-side due to platform limitations."` is logged.
  - BungeeCord is the only reader (`bungee/.../wrapper/WrapperCommandSender.java:44-53`). When
    the sender lacks a permission, the result is `UNDEFINED` (so the permission's default
    applies) if the flag is true, and `FALSE` otherwise. The permission model is the other
    agent's area.
- **Cooldowns**
  - `setCoolDown(sender, prop)` sets
    `commandManager.setCooldown(player, COOLDOWN_GROUP, Duration.of(value, SECONDS))`, for
    players only. Console senders never get a cooldown (`commands/SkinCommand.java:600-604`,
    `commands/SkullCommand.java:260-264`).
  - `skinChangeCooldown` is set after a successful skin change (`SkinCommand.java:192`, `:308`,
    `:581`). `skinErrorCooldown` is set on failures (`SkinCommand.java:196`, `:311`, `:596`).
  - `skullGetCooldown` is set after a skull is given (`SkullCommand.java:246`).
    `skullErrorCooldown` is set on a skull failure (`SkullCommand.java:256`).
  - The bypass permission and enforcement are in `CustomCooldownProcessor` (other agent).
- **`restrictSkinUrls`** (`subjects/permissions/SkinPermissionManager.java:75-80`):
  - URL allowed = `!enabled || list.stream().anyMatch(url::startsWith)`. The check is a
    case-sensitive raw string prefix test, not a domain check: `https://i.imgur.com.evil.tld/x.png`
    passes.
  - It is checked only when the input is a valid skin URL (`ValidationUtil.validSkinUrl`). The
    `skinsrestorer.command.set.url` permission (`PermissionRegistry.SKIN_SET_URL`) is checked
    first. Failure → `Message.ERROR_SKINURL_DISALLOWED` (`SkinPermissionManager.java:49-57`).
- **`disabledSkins`**:
  - `isDisabledSkin(name) = enabled && list.anyMatch(name::equalsIgnoreCase)`
    (`SkinPermissionManager.java:70-73`).
  - If it matches and the sender lacks `BYPASS_DISABLED`, the result is
    `Message.ERROR_SKIN_DISABLED` (`:45-47`).
  - The comparison uses the raw input string, so a URL can be disabled too.
- **`perSkinPermissions` + consent** (`SkinPermissionManager.java:62-68`): per-skin permissions
  are active only if `perSkinPermissions && "I will follow the rules".equalsIgnoreCase(consent)`.
  When active, `canSetSkin` denies with `Message.PLAYER_HAS_NO_PERMISSION_SKIN` if all of these
  hold (`:37-43`):
  - the sender lacks `skinsrestorer.skin.<input lowercased ROOT>` (`PermissionRegistry.forSkin`);
  - **and** the own-skin exception does not apply: the sender lacks `OWN_SKIN`, or is not a
    player, or the input is not equal (ignoring case) to the player's name.

  If the flag is on without consent, startup and reload log
  `"You must agree to the rules at 'commands.perSkinPermissionsConsent' in the config to use per skin permissions."`
  (`SRPlugin.java:188-190`), and the feature stays inactive.
- **`maxHistoryLength`** (`storage/PlayerStorageImpl.java:77-133`), with `max` = this value:
  - `getTopOfHistory(uuid, skip)`: empty if `skip >= max`. Otherwise adapter
    `getPlayerHistory(uuid, skip, 1)`.
  - `getHistoryCount`: `min(adapterCount, max)`.
  - `getHistoryEntries(uuid, skip, limit)`: empty if `skip >= max`. Otherwise limit =
    `min(limit, max - skip)`.
  - `pushToHistory`:
    1. Return if `max <= 0`.
    2. Return if the top entry has the same `SkinIdentifier`.
    3. `addPlayerHistory`, then `trimPlayerHistory(uuid, max)`.
- **`maxFavouriteLength`** (`PlayerStorageImpl.java:140-194`): same pattern.
  - `getFavouriteData` searches only the first `max` favourites.
  - `addFavourite`:
    1. Return if `max <= 0`.
    2. Return if the skin is already a favourite.
    3. Add, then `trimPlayerFavourites(uuid, max)`.
- **`customHelp`** (`SkinCommand.java:103-133`): when enabled, `/skin` with no argument **and**
  `/skin help [query]` send each list line through `ComponentHelper.parseMiniMessageToJsonString`
  and return without the normal help. The comment says only `/skin` without arguments is
  affected (see §14).
- **`disable*Command`** (`SRPlugin.java:109-125`):
  - `SRCommand` (`/sr`) is always registered.
  - `SkinCommand`, `SkullCommand` and `GUICommand` are registered only when their disable flag
    is false. This happens at `initCommands` time, so a change needs a restart.

---

## 6. `storage.*` (`config/StorageConfig.java`)

Section comment (`StorageConfig.java:68-84`): `"\n"`, `"\n###########"`, `"\n# Storage #"`,
`"\n###########"`, `"\n"`, "Controls stored skins and cache durations.", `"\n"`, "Default skins:",
"When applyForPremium is false, default skins apply only to players without a custom skin.",
"If the list contains multiple skins, SkinsRestorer selects one at random.",
"Use \"<random>\" to select a random recommended skin.",
"Skins from image URLs are cached and do not update automatically."

| Path | Type | Default | Constraint | Line |
|---|---|---|---|---|
| `storage.defaultSkins.enabled` | boolean | `false` | — | `StorageConfig.java:36` |
| `storage.defaultSkins.applyForPremium` | boolean | `false` | — | `:37` |
| `storage.defaultSkins.list` | list<string> | `["xknat", "pistonmaster", "<random>"]` | each element `toString().replace(".skin", "")` | `:38-48` |
| `storage.disallowAutoUpdateSkin` | boolean | `false` | — | `:54` |
| `storage.skinExpiresAfter` | int (minutes) | `15` | clamp [0, MAX_INT] | `:60` |
| `storage.uuidExpiresAfter` | int ("minutes", see §14) | `60` | clamp [0, MAX_INT] | `:66` |

Comments, verbatim:
- `disallowAutoUpdateSkin`: "WARNING:" / "When enabled, stored skins do not update automatically." / "Players must run /skin update to get a newer skin."
- `skinExpiresAfter`: "The skin cache duration, in minutes." / "A value of 0 requests the skin from Mojang every time." / "Lower values increase API requests and can cause rate limits on large servers."
- `uuidExpiresAfter`: "The player UUID cache duration, in minutes." / "A value of 0 requests the UUID from Mojang every time." / "Lower values increase API requests and can cause rate limits on large servers."
- The three `defaultSkins` keys have no own comment. They are explained by the section comment.

Element converter of `defaultSkins.list`:
- `object == null ? null : object.toString().replace(".skin", "")`. Export is the identity.
- `replace` removes **every** occurrence of `.skin`, not just a suffix.
- Numbers become strings, e.g. `123` → `"123"`.

Behaviour:
- **Default-skin sanity check at load** (`SRPlugin.java:164-167`): if enabled and the list is
  empty, log the warning `"[Config] No DefaultSkins configured! Disabling DefaultSkins."` and set
  enabled=false in memory.
- **`preloadDefaultSkins()`** (`storage/SkinStorageImpl.java:65-94`) runs async after every
  `loadStorage()` (`SRPlugin.java:264`):
  1. If `!defaultSkins.enabled`, return.
  2. Copy the list. For each entry, skip `"<random>"` (case-insensitive), then call
     `findOrCreateSkinData(skin)`. On `DataRequestException | MineSkinException`, log at debug
     `"DefaultSkin '%s' could not be found or requested! Removing from list.."` and mark the
     entry for removal.
  3. If any entry was marked, remove those entries and `settings.setProperty(DEFAULT_SKINS, remaining)`.
     This is in memory only, and only until the next reload.
  4. If the remaining list is empty, log the warning
     `"[WARNING] No more working DefaultSkin left... disabling feature"` and set enabled=false in
     memory.
- **Skin-for-player chain** (`storage/PlayerStorageImpl.java:232-298`; full chain in `02-storage.md`):
  1. If the player has an explicitly set skin, return it.
  2. If the player is a Floodgate Bedrock player, return empty.
  3. If `isOnlineMode && !login.alwaysApplyPremium`, return empty.
  4. If `defaultSkins.enabled && defaultSkins.applyForPremium`, return `getDefaultSkin()`,
     **without** trying the player's own premium skin.
  5. Look up the premium skin by player name (`skinStorage.getPlayerSkin(playerName, false)`).
     If found, return it.
  6. If `defaultSkins.enabled`, return `getDefaultSkin()`.
  7. Return empty.
- **`getDefaultSkin()`** (`PlayerStorageImpl.java:270-298`):
  1. Read the list. If it is empty, return empty.
  2. Pick an entry: the only one if size==1, else `SRHelpers.getRandomEntry` (uniform).
  3. If the pick equals `"<random>"` (ignoring case):
     - If a random recommendation exists (`RecommendationsState.getRandomRecommendation()`),
       which ignores `gui.recommendations.onlyShowList`, the name becomes
       `"sr-recommendation-" + skinId`.
     - Otherwise log the warning
       `"No recommendations available for default skin, please ensure SkinsRestorer can reach the internet."`
       and return empty.
  4. Return `skinStorage.findOrCreateSkinData(name)`. On error, log the warning
     `"Failed to get default skin data for %s"` and return empty.
- **`disallowAutoUpdateSkin` / `skinExpiresAfter`**:
  - `isPlayerSkinExpired(timestamp)` (`SkinStorageImpl.java:413-421`):
    1. If `timestamp == -1` or `disallowAutoUpdateSkin`, return false.
    2. Return `timestamp + skinExpiresAfter*60 <= nowEpochSeconds`.
  - With 0, a stored skin is always expired, so it is refetched every time.
  - `/sr info` shows `expires` as `timestamp + skinExpiresAfter*60`, formatted with
    `messages.dateFormat` (`commands/SRCommand.java:324-325`), even when auto-update is disabled.
- **`uuidExpiresAfter`** (`storage/CacheStorageImpl.java:84-97`):
  - A cached name→UUID entry is used if `allowExpired || isValid(ts)`, where
    `isValid(ts) = expiresAfter <= 0 || now - ts <= expiresAfter`.
  - **The unit is seconds in code** (there is no `*60`), although the comment says minutes. The
    default 60 therefore means 60 seconds.
  - **A value of 0 means "never expires"**, the opposite of the comment. See §14.

---

## 7. `gui.*` (`config/GUIConfig.java`)

Section comments (`GUIConfig.java:63-78`): `gui`: `"\n"`, "Controls the skins that appear in the /skins GUI.";
`gui.custom`: "Controls custom skins in the /skins GUI."; `gui.players`: "Controls player skins in
the /skins GUI."; `gui.recommendations`: "Controls recommended skins in the /skins GUI."

| Path | Type | Default | Constraint | Comment | Line |
|---|---|---|---|---|---|
| `gui.notUnlockedSkin` | string (texture hash) | `"c10591e6909e6a281b371836e462d67a2c78fa0952e910f32b41a26c48c1757c"` | — | "The placeholder skin for locked entries in the /skins GUI." / "Enter the final part of the skin texture URL." / "Use /sr info skin <skinName> to get the texture URL." | `GUIConfig.java:37` |
| `gui.custom.enabled` | boolean | `true` | — | "Shows custom skins in the /skins GUI." | `:39` |
| `gui.custom.index` | int | `0` | clamp [0, MAX_INT] | "Sets the position of custom skins relative to other skin types." | `:41` |
| `gui.custom.onlyShowList` | boolean | `false` | — | "Shows only the custom skins in gui.custom.list." | `:43` |
| `gui.custom.list` | list<string> | `["xknat", "pistonmaster"]` | — | "The custom skins to show when gui.custom.onlyShowList is enabled." | `:45` |
| `gui.players.enabled` | boolean | `false` | — | "Shows player skins in the /skins GUI." | `:47` |
| `gui.players.index` | int | `1` | clamp [0, MAX_INT] | "Sets the position of player skins relative to other skin types." | `:49` |
| `gui.players.onlyShowList` | boolean | `false` | — | "Shows only the player skins in gui.players.list." | `:51` |
| `gui.players.list` | list<string> (UUIDs) | `["7dcfc130-344a-4719-9fbe-3176bc2075c6", "b1ae0778-4817-436c-96a3-a72c67cda060"]` | — | "The player skins to show when gui.players.onlyShowList is enabled." | `:53` |
| `gui.recommendations.enabled` | boolean | `true` | — | "Shows recommended skins in the /skins GUI." | `:55` |
| `gui.recommendations.index` | int | `2` | clamp [0, MAX_INT] | "Sets the position of recommended skins relative to other skin types." | `:57` |
| `gui.recommendations.onlyShowList` | boolean | `false` | — | "Shows only the recommended skins in gui.recommendations.list." | `:59` |
| `gui.recommendations.list` | list<string> (skin ids) | `["vampire", "space-suit"]` | — | "The recommended skins to show when gui.recommendations.onlyShowList is enabled." | `:61` |

Behaviour:
- **Source order and enablement**: `GUIStorage.getGUIPage` defines three data sources: custom,
  players and recommendations (`storage/GUIStorage.java:54-125`). `GUIUtils.getGUIPage`
  (`gui/GUIUtils.java:42-58`):
  1. Keep only sources where `isEnabled()` is true.
  2. Sort them by `getIndex()` with a stable `Comparator.comparingInt`. On equal indexes the
     declaration order wins: custom, players, recommendations.
  3. Concatenate them into pages of 36 heads.
- **`gui.notUnlockedSkin`**: if `permissionManager.canSetSkin(player, id)` fails, the head uses
  this texture hash instead of the real one and gets the lore `Message.SKINSMENU_NO_PERMISSION`
  (`gui/GUIUtils.java:75-98`).
- **Custom-skin filter**:
  - File adapter (`FileAdapter.java:662-690`):
    1. Walk the skins folder at depth 1, sorted by file name.
    2. Keep `*.customskin` whose name does not start with `sr-recommendation-`.
    3. If `onlyShowList`, the lowercased name must be in `{ list entries lowercased (ROOT) }`.
  - MySQL (`MySQLAdapter.java:700-724`; PostgreSQL `:543-...`): the query adds
    `` AND `name` IN ('a', 'b') `` with the lowercased entries **concatenated without escaping**,
    and only when the list is non-empty. An empty list with `onlyShowList=true` shows all custom
    skins on SQL. On files it shows none, because the set is empty (see §14).
- **Player filter**: `onlyShowList` restricts to UUID strings in the list, lowercased.
  - File adapter: matched against the player-skin file names (`FileAdapter.java:743-...`).
  - SQL: `` WHERE `uuid` IN (...) ``, unescaped (`MySQLAdapter.java:765-789`).
- **Recommendation filter** (`connections/RecommendationsState.java:105-117`): when
  `onlyShowList`, keep `list.contains(skinInfo.getSkinId())`. This match is **case-sensitive**,
  unlike the other two. The count uses the same filter.

---

## 8. `proxy.*` and `server.*`

### 8.1 `proxy.*` (`config/ProxyConfig.java`)

Section comments (`ProxyConfig.java:43-57`): `proxy`: `"\n"`, `"\n#########"`, `"\n# Proxy #"`,
`"\n#########"`, `"\n"`, "Controls behavior for proxy networks.";
`proxy.notAllowedCommandServers`: "Restricts SkinsRestorer commands on selected backend servers." /
"These options apply only to proxy networks such as BungeeCord and Velocity."

| Path | Type | Default | Comment | Line |
|---|---|---|---|---|
| `proxy.notAllowedCommandServers.enabled` | boolean | `true` | "Enables command restrictions for backend servers." | `ProxyConfig.java:32` |
| `proxy.notAllowedCommandServers.ifNoServerBlockCommand` | boolean | `true` | "Blocks SkinsRestorer commands until the player joins a backend server." | `:34` |
| `proxy.notAllowedCommandServers.allowList` | boolean | `false` | "When false, commands are blocked on servers in the list." / "When true, commands are allowed only on servers in the list." | `:39` |
| `proxy.notAllowedCommandServers.list` | list<string> | `["auth"]` | "The backend servers controlled by proxy.notAllowedCommandServers.allowList." | `:41` |

Behaviour: a command post-processor runs only for `SRProxyPlayer` senders
(`commands/library/SRCommandManager.java:150-177`):
1. If `!enabled`, allow the command.
2. If the player is on no server:
   - If `!ifNoServerBlockCommand`, log at debug
     `"Player %s is not connected to any server, so the command will be blocked."`, send
     `Message.NOT_CONNECTED_TO_SERVER`, and interrupt the command.
   - Return either way.

   **This is inverted relative to the key name and comment** (§14).
3. `inList = list.contains(currentServer)` (case-sensitive). `shouldBlock = allowList != inList`.
4. If `shouldBlock`, send `Message.COMMAND_SERVER_NOT_ALLOWED_MESSAGE` with `<server>` (unparsed)
   and interrupt.

This is irrelevant for a Pumpkin backend plugin, but should be kept if a proxy variant is ever
needed.

### 8.2 `server.*` (`config/ServerConfig.java`)

Section comments (`ServerConfig.java:70-83`): `server`: `"\n"`, `"\n##########"`, `"\n# Server #"`,
`"\n##########"`, `"\n"`, "Controls server behavior."; `server.proxyMode`: "Controls how
SkinsRestorer works with proxies."

| Path | Type | Default | Line |
|---|---|---|---|
| `server.resourcePackFix` | boolean | `true` | `ServerConfig.java:33` |
| `server.dismountPlayerOnSkinUpdate` | boolean | `true` | `:38` |
| `server.remountPlayerOnSkinUpdate` | boolean | `true` | `:44` |
| `server.dismountPassengersOnSkinUpdate` | boolean | `false` | `:49` |
| `server.sound.enabled` | boolean | `true` | `:53` |
| `server.sound.value` | string | `"ENTITY_PLAYER_TELEPORT, 0.7"` | `:59` |
| `server.proxyMode.detection` | enum `ProxyMode {ENABLED, DISABLED, AUTO}` | `AUTO` | `:64` |
| `server.proxyMode.api` | boolean | `true` | `:69` |

Comments, verbatim:
- `resourcePackFix`: "Reapplies a player's skin after a server resource pack loads or fails." / "Resource-pack changes can reset player skins. Disable this option only if another plugin handles the reset."
- `dismountPlayerOnSkinUpdate`: "Dismounts a mounted or seated player before a skin update." / "This action prevents synchronization problems."
- `remountPlayerOnSkinUpdate`: "Remounts a player after the skin update." / "This option requires server.dismountPlayerOnSkinUpdate." / "Disable it only if a ride or sit plugin manages the player's mount."
- `dismountPassengersOnSkinUpdate`: "Dismounts all passengers from a player before a skin update." / "This action prevents synchronization problems in ride plugins."
- `sound.enabled`: "Plays a sound when /skin changes a player's skin."
- `sound.value`: "The sound that plays after /skin changes a player's skin." / "Sound format and values:" / "https://javadoc.io/static/com.github.cryptomorin/XSeries/11.0.0/com/cryptomorin/xseries/XSound.html#parse(java.lang.String)"
- `proxyMode.detection`: "Controls proxy mode. Valid values are ENABLED, DISABLED, and AUTO." / "AUTO detects proxy mode from the server configuration."
- `proxyMode.api`: "Enables server-side calls to the SkinsRestorer API in proxy mode." / "This option requires database storage. It does not work with file storage."

Behaviour:
- **`resourcePackFix`**:
  - Read only on Bukkit, in `PlayerResourcePackStatusListener` (`bukkit/.../listener/PlayerResourcePackStatusListener.java:37-43`):
    the skin is re-applied through `LoginProfileListenerAdapter.handleLogin` when the status is
    `SUCCESSFULLY_LOADED` **and `!resourcePackFix`**. This is the reverse of the comment (§14).
  - That listener is registered only when the Paper join listener is not used
    (`SRBukkitInit.java:176-181`).
  - A reference in `PlayerJoinListener.java:40` is commented out.
- **Dismount/remount/passengers** (platform skin applier; Bukkit:
  `multiver/bukkit/paper/.../SpigotPassengerUtil.java:47-62`; mod: `mod/common/.../SkinApplierMod.java:143-161`):
  1. If `dismountPlayer` and the player has a vehicle: stop riding. If `remountPlayer` too,
     schedule `startRiding(vehicle)` on the next sync tick.
  2. If `dismountPassengers` and the player has passengers: eject them.
  3. At load (`SRPlugin.java:192-194`), if `!dismountPlayer`, then `remountPlayer` is set to
     false in memory.
- **`sound.enabled` / `sound.value`** (`bukkit/.../utils/SoundUtil.java:38-59`, mod `SoundUtil.java:44-...`):
  - If disabled, return.
  - Otherwise parse with `shared/sound/SoundParser.parse` (`sound/SoundParser.java:134-196`):
    1. `null`, `""` or `"none"` (ignoring case) → `null`. The platform logs the warning
       `"Invalid sound value in config: %s"` and plays nothing.
    2. Remove all spaces, then split on `,`. Empty tokens are skipped by the custom `split`.
    3. Token 0: a leading `~` means public sound. `CATEGORY@NAME` sets the category, uppercased;
       the default category is `"MASTER"`. The name is uppercased, then stored lowercased by
       `withSound`. An empty name throws `IllegalArgumentException("No sound name specified: …")`.
    4. Token 1 = volume (float, default 1.0). Token 2 = pitch (float, default 1.0).
       Token 3 = seed (long). A malformed number throws `NumberFormatException` with the texts
       in `SoundParser.java:177,184,192`.
  - The default gives sound `entity_player_teleport`, volume 0.7, pitch 1.0, category MASTER.
  - Bukkit resolves the name with `XSound.of`, which accepts the enum-style name. A Pumpkin port
    must map `ENTITY_PLAYER_TELEPORT` to `minecraft:entity.player.teleport` (lowercase,
    `_`→`.` is *not* a generic rule; use a lookup table or try both forms).
  - The sound is played after successful `/skin` changes (callers: commands, other agent).
- **`proxyMode.detection`**: see §8.3.
- **`proxyMode.api`**: see §8.3.

### 8.3 Proxy-mode determination (`plugin/SRServerPlugin.java:45-120`)

Server (backend) platforms only, at startup (`SRPlugin.java:347-350`):
1. `checkProxyMode()` deletes `<dataFolder>/(README) Use proxy config for settings! (README).txt`
   if present. On failure it logs severe `"Failed to create proxy warning file"` (sic).
2. `checkProxy()` decides by `server.proxyMode.detection`:
   - `ENABLED` → true.
   - `DISABLED` → false.
   - `AUTO`:
     1. If `<dataFolder>/enableProxyMode.txt` exists, log the warning
        `"Proxy mode files are deprecated, please use the config file instead."` → true.
     2. Else if `disableProxyMode.txt` exists, log the same warning → false.
     3. Else `serverAdapter.determineProxy()` (platform-specific, e.g. Bukkit reads the
        spigot/paper bungee/velocity settings; other agent).
3. If proxy mode is on, log at info:
   `"-------------------------/Warning\\-------------------------"`,
   `"This plugin is running in PROXY mode!"`,
   `"You have to put the same config.yml on all servers and on the proxy."`,
   `"(<proxy>/plugins/SkinsRestorer/)"`,
   `"-------------------------\\Warning/-------------------------"`.
4. In `startupPlatform` with proxy mode on (`SRServerPlugin.java:95-120`):
   1. `proxyModeApiFile = exists(<dataFolder>/enableSkinStorageAPI.txt)`. If it exists, log the
      warning `"Proxy mode API files are deprecated, please use the config file instead."`.
   2. If `proxyModeApiFile || server.proxyMode.api`:
      - If `database.type != FILE`: `loadStorage()`, `registerAPI()`, `registerFloodgate()`.
      - Else log the warning: `"Proxy mode API is enabled (server.proxyMode.api), but database storage is not set up. Configure MySQL or PostgreSQL on all servers and on the proxy and use the same settings."`
   3. Then the proxy-safe commands and the message channel are initialised (other agent).

For Pumpkin (a standalone server), set ENABLED/DISABLED/AUTO semantics with `determineProxy()`
returning true only if Pumpkin is configured for Velocity/Bungee forwarding.

---

## 9. `login.*` (`config/LoginConfig.java`)

No section comment.

| Path | Type | Default | Comment | Line |
|---|---|---|---|---|
| `login.noSkinIfLoginCanceled` | boolean | `true` | "Stops the skin update when an AntiBot plugin cancels the login event." / "Keep this option enabled unless your AntiBot plugin requires different behavior." | `LoginConfig.java:31` |
| `login.alwaysApplyPremium` | boolean | `false` | "Applies the stored skin to paid accounts that join an online-mode server." | `:33` |
| `login.offlineModeWarning.enabled` | boolean | `true` | "Shows offline-mode players one warning about launchers that override SkinsRestorer skins." / "SkinsRestorer cannot identify the player's launcher. Players can hide the warning with /skin notification ignore-cracked-client." | `:39` |

Behaviour:
- **`noSkinIfLoginCanceled`**: the login listener skips skin handling when
  `advanced.disableOnJoinSkins || (noSkinIfLoginCanceled && event.isCancelled())`
  (`listeners/LoginProfileListenerAdapter.java:62-64`).
- **`alwaysApplyPremium`**: step 3 of the skin-for-player chain (§6). Without it, online-mode
  players with no explicitly set skin get nothing from SkinsRestorer: no default skin and no
  lookup (`PlayerStorageImpl.java:248-250`).
- **`offlineModeWarning.enabled`** (`listeners/OfflineModeWarningService.java:54-72`): the
  checks run in this order:
  1. A pending flag for the player must be present (it is removed now).
  2. Not proxy mode.
  3. The option is enabled.
  4. The player has not dismissed the warning (`PlayerData.offlineModeWarningDismissed`).

  If all pass, send `Message.OFFLINE_MODE_SKIN_WARNING`.

---

### 9.1 Post-load corrections (`SRPlugin.revertSettings`, `SRPlugin.java:163-195`)

These run in this exact order after every load and reload. All of them are in memory only.

| # | Condition | Action | Log |
|---|---|---|---|
| 1 | `storage.defaultSkins.enabled && storage.defaultSkins.list.isEmpty()` | enabled := false | WARN `"[Config] No DefaultSkins configured! Disabling DefaultSkins."` |
| 2 | `commands.disabledSkins.enabled && list.isEmpty()` | enabled := false | WARN `"[Config] No DisabledSkins configured! Disabling DisabledSkins."` |
| 3 | `commands.restrictSkinUrls.enabled && list.isEmpty()` | enabled := false | WARN `"[Config] No RestrictSkinUrls configured! Disabling RestrictSkinUrls."` |
| 4 | `commands.forceDefaultPermissions` and `adapter.supportsDefaultPermissions()` | forceDefaultPermissions := false | DEBUG `"Disabling enforcing default permissions"` |
| 4b | `commands.forceDefaultPermissions` and the platform does **not** support default permissions | — | INFO `"Enforcing default permissions plugin-side due to platform limitations."` |
| 5 | `commands.perSkinPermissions` and consent ≠ `"I will follow the rules"` (ignoring case) | none | WARN `"You must agree to the rules at 'commands.perSkinPermissionsConsent' in the config to use per skin permissions."` |
| 6 | `!server.dismountPlayerOnSkinUpdate` | remountPlayerOnSkinUpdate := false | — |

On reload, `settings.reload()` re-reads the file first, so earlier in-memory overrides are
recomputed.

---

## 10. `api.*`, `advanced.*`, `dev.*`

### 10.1 `api.*` (`config/APIConfig.java`)

No section comment.

| Path | Type | Default | Line |
|---|---|---|---|
| `api.mineskinAPIKey` | string | `"key"` | `APIConfig.java:28` |
| `api.mineskinSecretSkins` | boolean | `false` | `:34` |
| `api.fetchRecommendedSkins` | boolean | `true` | `:41` |
| `api.mojangBatchWindowSeconds` | int | `1` | `:47` (plain `newProperty`, **not capped**) |
| `api.elyByEnabled` | boolean | `false` | `:53` |

Comments, verbatim:
- `mineskinAPIKey`: "Add a MineSkin API key to reduce request times." / "Request a key at https://mineskin.org/apikey" / "MineSkin offers 10% off your first three months (all plans except Lite) with the coupon SKINSRESTORER10." / "All plans other than Lite include cape generation, higher limits, and other exclusive features." / "The API key is optional."
- `mineskinSecretSkins`: "SkinsRestorer uses MineSkin to generate usable skins from links." / "By default, MineSkin shows generated skins in its public gallery." / "Enable this option to hide generated skins from the gallery."
- `fetchRecommendedSkins`: "SkinsRestorer provides a list of recommended skins." / "Players can use these skins through /skin random and the /skins GUI." / "Disable this option to stop loading or downloading recommended skins." / "The /skin random command does not work when this option is disabled."
- `mojangBatchWindowSeconds`: "The time window, in seconds, for each batch of Mojang API requests." / "A batch ends when this time expires or when it contains 10 requests." / "The default value is 1 second."
- `elyByEnabled`: "Enables Ely.by as a skin provider." / "When enabled, SkinsRestorer gets player skins from Ely.by instead of Mojang." / "Enable this option only if your server uses Ely.by accounts."

Behaviour (request details in `03-connections.md`):
- **`mineskinAPIKey`**:
  - `getApiKey()` (`connections/MineSkinAPIImpl.java:217-224`) returns empty if the value is
    `""` or exactly `"key"` (case-sensitive). Otherwise every MineSkin request gets the header
    `Authorization: Bearer <key>` (`MineSkinAPIImpl.java:186-188`).
  - It is excluded from `/sr dump` (`DumpService.java:97-100`).
  - An `invalid_api_key` error with message `"Invalid API Key"` logs the severe line
    `"The API Key provided is not registered on MineSkin! Please empty \"api.mineskinAPIKey\" in plugins/SkinsRestorer/config.yml and run /sr reload"`
    (`MineSkinAPIImpl.java:156-170`).
- **`mineskinSecretSkins`**: the request body's `visibility` is `UNLISTED` if true, `PUBLIC`
  otherwise (`MineSkinAPIImpl.java:198-199`).
- **`fetchRecommendedSkins`** (`connections/RecommendationsState.java:55-93`; startup only,
  `SRPlugin.java:378`):
  1. If false, log the info line `"Fetching recommended skins is disabled."` and return. The
     recommendations list stays empty, so the GUI recommendation source has 0 entries,
     `<random>` default skins fail, and `/skin random` fails.
  2. Otherwise load the cached `<dataFolder>/recommendations.json` if present.
  3. Schedule a repeating async refresh: initial delay `offset`, period `6h + offset` seconds,
     where `offset` is random in [0,300) if the file existed, else 0.
- **`mojangBatchWindowSeconds`** (`connections/MojangBatchAPI.java:85-102`):
  1. Each queued name lookup is added to the batch queue.
  2. If the queue size is `>= DEFAULT_BATCH_SIZE` (10), the batch runs immediately.
  3. Otherwise the delay is `max(0, windowSeconds*1000 - (now - lastBatchTime))` ms. The
     setting is read per request. Negative values behave like 0.
- **`elyByEnabled`**: Ely.by is tried first, with Mojang as fallback, in `getUUID`
  (`MojangAPIImpl.java:133`), `getProfile` (`:216`) and `getProfileFresh` (`:249`; here a
  DataRequestException from Ely.by is **not** caught, so it propagates). It also adds an Ely.by
  probe to the service checker (`ServiceCheckerService.java:112`).

### 10.2 `advanced.*` (`config/AdvancedConfig.java`)

Section comment (`AdvancedConfig.java:73-81`): `"\n"`, `"\n###############"`, `"\n# Danger Zone #"`,
`"\n###############"`, `"\n"`, "CAUTION: These options change advanced behavior. Change them only to solve a specific problem."

| Path | Type | Default | Line |
|---|---|---|---|
| `advanced.disableOnJoinSkins` | boolean | `false` | `AdvancedConfig.java:35` |
| `advanced.enablePaperJoinListener` | boolean | `true` | `:41` |
| `advanced.teleportRefresh` | boolean | `false` | `:48` |
| `advanced.noConnections` | boolean | `false` | `:56` |
| `advanced.playerHeadChatObjects` | boolean | `false` | `:62` |

Comments, verbatim:
- `disableOnJoinSkins`: "WARNING:" / "When enabled, SkinsRestorer does not apply skins when players join." / "Enable this only if another plugin runs /skin apply after the resource-pack prompt."
- `enablePaperJoinListener`: "Enables the Paper join event integration for immediate skins when players join." / "This integration also reapplies skins after a resource pack loads." / "If players have long loading screens, disable this option."
- `teleportRefresh`: "CAUTION:" / "This option teleports players to a distant location and back during a skin refresh." / "Use this workaround only when broken vanish support prevents normal skin refreshes." / "Arclight is one platform that can require this workaround."
- `noConnections`: "WARNING:" / "When enabled, SkinsRestorer does not connect to external services." / "Mojang skins, player UUID lookups, skin URLs, and update checks will not work." / "SkinsRestorer will only be able to access already downloaded skins." / "Enable this option only on servers without internet access."
- `playerHeadChatObjects`: "When enabled, SkinsRestorer uses player-head components in chat messages." / "Some server platforms and plugins do not support these components." / "This limitation is more common on older servers."

Behaviour:
- **`disableOnJoinSkins`**: when true, the login listener does nothing
  (`LoginProfileListenerAdapter.java:62-64`).
- **`enablePaperJoinListener`**: Bukkit only, at startup.
  - If Paper's event exists and the flag is true, log the info line `"Using paper join listener!"`
    and register `PaperPlayerJoinEvent`.
  - Otherwise register `PlayerJoinListener`, plus `PlayerResourcePackStatusListener` if the
    class exists (`SRBukkitInit.java:172-183`).
- **`teleportRefresh`**: Bukkit skin applier. When other players need a manual refresh, it uses
  `teleportOtherRefresh` instead of hide/show (`bukkit/.../SkinApplierBukkit.java:85-91`).
- **`noConnections`**:
  - `HttpClient.execute` throws `IOException("Connections are disabled.")` before any request
    (`connections/http/HttpClient.java:77-79`). This covers Mojang, MineSkin, recommendations
    and the dump.
  - The update checker prints "up to date" with cause `NETWORK_DISABLED` and skips the check
    (`update/UpdateCheckExecutor.java:33-36`).
- **`playerHeadChatObjects`**: read only through
  `AdvancedConfig.emptyIfPlayerHeadChatObjectsDisabled(settings, component)`
  (`AdvancedConfig.java:64-70`). It returns the component if enabled, else `Component.empty()`.
  - Used for the `<skin_head>` placeholder (a player-head object component) in `/skin` and
    `/skull` messages: `SkinCommand.java:189,304,350,418,452,492,500,535`;
    `SkullCommand.java:189`.
  - With the default false, `<skin_head>` renders as nothing.

### 10.3 `dev.*` (`config/DevConfig.java`)

Section comment (`DevConfig.java:28-41`): `"\n"`, "Update settings", "WARNING: Outdated versions do
not receive support and can contain known security problems.", `"\n"`, "To disable all automatic
updates, create this file:", "./plugins/SkinsRestorer/noautoupdate.txt", `"\n"`,
`"\n################"`, `"\n# Developer options #"`, `"\n################"`, `"\n"`,
"Enable these options only when a SkinsRestorer developer asks you to."

| Path | Type | Default | Comment | Line |
|---|---|---|---|---|
| `dev.debug` | boolean | `false` | "Enables debug messages for API requests and other plugin activity." | `DevConfig.java:24` |

Behaviour:
- Turns on debug logging: `logger.setDebug(debug || unitTest)` (`SRPlugin.java:158`).
- In `/sr status`, every service-check line is printed, not only failures
  (`commands/library/SRCommandService.java:59-63`).

---

## 11. Default `config.yml` (semantic reconstruction)

The exact quoting, indentation and comment placement are ConfigMe's export format and were not
verifiable without the library. This is the semantically equivalent file a fresh install gets,
with comments abbreviated. The full comment texts are in §2–§10.

```yaml
# (header, §2)
messages:
  locale: en
  consoleLocale: en
  disablePrefix: false
  perIssuerLocale: true
  dateFormat: dd MMMM yyyy
database:
  type: FILE
  host: localhost
  port: 3306
  database: db
  username: root
  password: pass
  maxPoolSize: 10
  tablePrefix: sr_
  connectionOptions: sslMode=trust&serverTimezone=UTC
commands:
  forceDefaultPermissions: true
  skinChangeCooldown: 30
  skullGetCooldown: 30
  skinErrorCooldown: 5
  skullErrorCooldown: 5
  restrictSkinUrls:
    enabled: false
    list:
      - https://i.imgur.com
      - http://i.imgur.com
      - https://storage.googleapis.com
      - http://storage.googleapis.com
      - https://cdn.discordapp.com
      - http://cdn.discordapp.com
      - https://textures.minecraft.net
      - http://textures.minecraft.net
  disabledSkins:
    enabled: false
    list: [steve, owner]
  perSkinPermissionsConsent: ''
  perSkinPermissions: false
  maxHistoryLength: 36
  maxFavouriteLength: 180
  customHelp:
    enabled: false
    message:
      - '<yellow>Skin plugin Help'
      - '<gray>---------------------'
      - '<gray>/skin set <skin> - <yellow>Set your skin'
  disableSkinCommand: false
  disableSkullCommand: false
  disableGUICommand: false
gui:
  notUnlockedSkin: c10591e6909e6a281b371836e462d67a2c78fa0952e910f32b41a26c48c1757c
  custom: {enabled: true, index: 0, onlyShowList: false, list: [xknat, pistonmaster]}
  players: {enabled: false, index: 1, onlyShowList: false,
            list: [7dcfc130-344a-4719-9fbe-3176bc2075c6, b1ae0778-4817-436c-96a3-a72c67cda060]}
  recommendations: {enabled: true, index: 2, onlyShowList: false, list: [vampire, space-suit]}
storage:
  defaultSkins:
    enabled: false
    applyForPremium: false
    list: [xknat, pistonmaster, '<random>']
  disallowAutoUpdateSkin: false
  skinExpiresAfter: 15
  uuidExpiresAfter: 60
proxy:
  notAllowedCommandServers:
    enabled: true
    ifNoServerBlockCommand: true
    allowList: false
    list: [auth]
server:
  resourcePackFix: true
  dismountPlayerOnSkinUpdate: true
  remountPlayerOnSkinUpdate: true
  dismountPassengersOnSkinUpdate: false
  sound:
    enabled: true
    value: ENTITY_PLAYER_TELEPORT, 0.7
  proxyMode:
    detection: AUTO
    api: true
login:
  noSkinIfLoginCanceled: true
  alwaysApplyPremium: false
  offlineModeWarning:
    enabled: true
api:
  mineskinAPIKey: key
  mineskinSecretSkins: false
  fetchRecommendedSkins: true
  mojangBatchWindowSeconds: 1
  elyByEnabled: false
advanced:
  disableOnJoinSkins: false
  enablePaperJoinListener: true
  teleportRefresh: false
  noConnections: false
  playerHeadChatObjects: false
dev:
  debug: false
# (footer, §2)
```

Total: 77 leaf keys across 11 sections.

---

## 12. Config migration (`config/ConfigMigratorService.java`)

`ConfigMigratorService implements ch.jalu.configme.migration.MigrationService`, injected with
`SRLogger` and `SRPlugin`.

### 12.1 Entry point (`ConfigMigratorService.java:29-40`)

```
checkAndMigrate(reader, configData):
    if performMigrations(reader, configData) == MIGRATION_REQUIRED
       || !configData.areAllValuesValidInResource():
        return MIGRATION_REQUIRED      // ConfigMe then saves the file
    return NO_MIGRATION_NEEDED

performMigrations = migrateV14Layout(...) | migrateNewGUILayout(...)   // non-short-circuit
```

When ConfigMe calls this, `configData` already holds the values read from the file (or defaults).
`setValue` overrides them *(ConfigMe)*.

### 12.2 `moveProperty(oldProp, newProp, reader, configData)` (`:93-106`)

1. `old = oldProp.determineValue(reader)`.
2. If `old.isValidInResource()`, i.e. the old path exists with a convertible value:
   - If `reader.contains(newProp.getPath())`: log the info line `"Detected deprecated property %s"`
     with the old path. The value is **not** copied; the new key wins.
   - Else: log the info line `"Renaming %s to %s"` with the old and new path, then
     `configData.setValue(newProp, old.getValue())`.
   - Return true either way, so the file is rewritten and the old key disappears.
3. Otherwise return false.

The old property's default value is irrelevant: it is only used when the key is missing, and
then nothing is moved.

### 12.3 `migrateV14Layout` (`:43-91`) — v14 flat layout → current keys, in this order

| # | Old path (type) | New path |
|---|---|---|
| 1 | `Debug` (bool) | `dev.debug` |
| 2 | `MySQL.Host` (string) | `database.host` |
| 3 | `MySQL.Port` (int) | `database.port` |
| 4 | `MySQL.Database` | `database.database` |
| 5 | `MySQL.Username` | `database.username` |
| 6 | `MySQL.Password` | `database.password` |
| 7 | `MySQL.ConnectionOptions` | `database.connectionOptions` |
| 8 | **database type** (§12.4) | `database.type` |
| 9 | `SkinWithoutPerm` (bool) | `commands.forceDefaultPermissions` |
| 10 | `SkinChangeCooldown` (int) | `commands.skinChangeCooldown` |
| 11 | `SkinErrorCooldown` (int) | `commands.skinErrorCooldown` |
| 12 | `EnableCustomHelp` | `commands.customHelp.enabled` |
| 13 | `DisablePrefix` | `messages.disablePrefix` |
| 14 | `DefaultSkins.Enabled` | `storage.defaultSkins.enabled` |
| 15 | `DefaultSkins.ApplyForPremium` | `storage.defaultSkins.applyForPremium` |
| 16 | `DefaultSkins.Names` (list) | `storage.defaultSkins.list` |
| 17 | `DisabledSkins.Enabled` | `commands.disabledSkins.enabled` |
| 18 | `DisabledSkins.Names` (list) | `commands.disabledSkins.list` |
| 19 | `NotAllowedCommandServers.Enabled` | `proxy.notAllowedCommandServers.enabled` |
| 20 | `NotAllowedCommandServers.AllowList` | `proxy.notAllowedCommandServers.allowList` |
| 21 | `NotAllowedCommandServers.IfNoServerBlockCommand` | `proxy.notAllowedCommandServers.ifNoServerBlockCommand` |
| 22 | `NotAllowedCommandServers.List` (list) | `proxy.notAllowedCommandServers.list` |
| 23 | `CustomGUI.Enabled` | `gui.custom.enabled` |
| 24 | `CustomGUI.ShowOnlyCustomGUI` | `gui.custom.onlyShowList` |
| 25 | `CustomGUI.Names` (list) | `gui.custom.list` |
| 26 | `PerSkinPermissions` | `commands.perSkinPermissions` |
| 27 | `SkinExpiresAfter` (int) | `storage.skinExpiresAfter` |
| 28 | `NoSkinIfLoginCanceled` | `login.noSkinIfLoginCanceled` |
| 29 | `AlwaysApplyPremium` | `login.alwaysApplyPremium` |
| 30 | `RestrictSkinUrls.Enabled` | `commands.restrictSkinUrls.enabled` |
| 31 | `RestrictSkinUrls.List` (list) | `commands.restrictSkinUrls.list` |
| 32 | `MineskinAPIKey` (string) | `api.mineskinAPIKey` |
| 33 | `ResourcePackFix` | `server.resourcePackFix` |
| 34 | `DismountPlayerOnSkinUpdate` | `server.dismountPlayerOnSkinUpdate` |
| 35 | `RemountPlayerOnSkinUpdate` | `server.remountPlayerOnSkinUpdate` |
| 36 | `DismountPassengersOnSkinUpdate` | `server.dismountPassengersOnSkinUpdate` |
| 37 | `DisableOnJoinSkins` | `advanced.disableOnJoinSkins` |
| 38 | `DisallowAutoUpdateSkin` | `storage.disallowAutoUpdateSkin` |
| 39 | `EnablePaperJoinListener` | `advanced.enablePaperJoinListener` |

After these moves, a legacy MySQL table names step runs (`:73-90`):
1. It runs only if the current `database.type` value (after step 8) is `MYSQL`.
2. If `MySQL.SkinTable` (string) is valid in the resource, write its value to
   `<dataFolder>/legacy_skin_table.txt` with `SRHelpers.writeIfNeeded`. That writes only when
   the content differs and creates parent directories (`utils/SRHelpers.java:301-311`). On an
   IOException, log the severe line `"Failed to write legacy_skin_table.txt"`.
3. The same for `MySQL.PlayerTable` → `legacy_player_table.txt`, with the severe line
   `"Failed to write legacy_player_table.txt"`.
4. These files are read by `MySQLAdapter` (`MySQLAdapter.java:943,947`) for the legacy-data
   migration (`02-storage.md`).
5. This step does **not** set the `migrated` flag. It is a side effect only.

### 12.4 Database type migration (`:54-58`, `:118-129`)

1. `migrated8 = migrateDatabaseType(reader, configData, Property<Boolean>("database.enabled"))`.
2. If that returned false: `migrated8 = migrateDatabaseType(..., Property<Boolean>("MySQL.Enabled"))`.
3. `migrateDatabaseType`: if the old boolean is valid in the resource, then
   `configData.setValue(database.type, value ? MYSQL : FILE)` and return true. Otherwise return
   false.
4. Unlike `moveProperty`, it does **not** check whether `database.type` is already present, and
   logs nothing. `database.enabled` is a v15-early intermediate key, and `MySQL.Enabled` is v14.

### 12.5 `migrateNewGUILayout` (`:109-116`)

| Old path | New path |
|---|---|
| `customGUI.enabled` (bool) | `gui.custom.enabled` |
| `customGUI.showOnlyCustomGUI` (bool) | `gui.custom.onlyShowList` |
| `customGUI.list` (list) | `gui.custom.list` |

### 12.6 Other legacy files handled at startup (not in `config/`, listed for completeness)

`SRPlugin.moveOldFiles()` (`SRPlugin.java:198-224`) runs after `checkProxyMode()`:
1. Rename the folder `Archive` to `archive`.
2. Move `messages.yml`, `command-messages.properties`, `command.properties` and `languages` into
   `<dataFolder>/archive/<name>_<epochSecond>`, logging the info line
   `"Moving old file %s to archive folder."`.
3. On failure, log the warning `"Failed to move old file %s to archive folder."`.

The locales themselves are the other agent's area.

---

## 13. Dump of config (`/sr dump`)

`DumpService` (`connections/DumpService.java:93-116`) serialises every property of the
ConfigurationData into nested JSON by splitting paths on `.`. Exclusions: every path starting with
`database.` and `api.mineskinAPIKey`. Values go through Gson `toJsonTree`, so a Locale becomes a
Gson object and an enum becomes its name. The upload endpoint is in `03-connections.md`/`05-core-misc.md`.

---

## 14. Quirks and edge cases

1. **`storage.uuidExpiresAfter` is compared in seconds**, not minutes
   (`CacheStorageImpl.java:94-97`: `now - ts <= expiresAfter`). The default 60 therefore expires
   cached UUIDs after 1 minute. **0 means never expire**, the opposite of the comment. A 1:1 port
   must keep this or deliberately fix it; document the choice.
2. **`server.resourcePackFix` is inverted on Bukkit**: the skin is re-applied on
   `SUCCESSFULLY_LOADED` only when the option is **false** (`PlayerResourcePackStatusListener.java:39-41`).
   The listener is not even registered when the Paper join listener is used.
3. **`proxy.notAllowedCommandServers.ifNoServerBlockCommand` is inverted**: the command is
   blocked when the option is **false** (`SRCommandManager.java:160-165`).
4. **`commands.customHelp`** also replaces `/skin help [query]`, not only bare `/skin`
   (`SkinCommand.java:126`), which contradicts its comment.
5. **`revertSettings` and `preloadDefaultSkins` mutate settings in memory only.**
   - The file never reflects them.
   - A `/sr reload` restores the file values and re-runs both, so default skins that failed are
     retried on reload.
   - `preloadDefaultSkins` runs async, so for a short time after startup or reload, failing
     default skins can still be picked.
6. **Capped integers clamp silently**: an out-of-range number stays in the file, but the
   in-memory value is clamped. A quoted number (`"30"`) is rejected and replaced by the default
   with a rewrite.
7. **`api.mojangBatchWindowSeconds` is not capped** (`APIConfig.java:47`). Negative values are
   harmless because of `max(0, …)`.
8. **`database.port` default 3306 is also used for PostgreSQL.** MySQL options are appended after
   a mandatory `&`, so empty options leave a trailing `&`. PostgreSQL omits `?` when the options
   are blank.
9. **`gui.*.list` values are concatenated into SQL unescaped** (`MySQLAdapter.java:708-713`,
   `:773-778`; same for PostgreSQL). An entry with a `'` breaks the query; it is an admin-only
   injection. An empty list with `onlyShowList=true` shows **all** skins on SQL but **none** with
   file storage.
10. **Recommendation `onlyShowList` matching is case-sensitive**. Custom and player lists are
    lowercased.
11. **The `<random>` default skin ignores `gui.recommendations.onlyShowList`**: it uses the full
    recommendation list. With `api.fetchRecommendedSkins=false` it always fails, with a warning.
12. **`defaultSkins.applyForPremium` does not affect online-mode players** unless
    `login.alwaysApplyPremium` is also true, because the online-mode check runs first
    (`PlayerStorageImpl.java:248-255`). It really means "use the default skin instead of looking
    up the premium skin by name".
13. **`.skin` stripping in `defaultSkins.list`** removes every `.skin` substring.
14. **`restrictSkinUrls`** is a raw `startsWith`. `https://i.imgur.com.attacker.tld/...` passes;
    an `HTTPS://` URL written in another case fails.
15. **`api.mineskinAPIKey` placeholder** `"key"` is matched case-sensitively. `"KEY"` would be
    sent as a real key.
16. **`messages.dateFormat` uses `SimpleDateFormat`**, not the `DateTimeFormatter` the comment
    links. Pattern letters mostly agree, but not entirely (e.g. `u`, `Y`). An invalid pattern
    fails at format time, so the command errors.
17. **Locale written with a hyphen** (`en-US`) parses into a single-part locale with language
    `en-us` and matches nothing. `a_b_c` is rejected and replaced by the default `en`.
18. **`commands.forceDefaultPermissions` is forced to false in memory** on platforms with native
    default permissions. Only Bungee reads it in code.
19. **`server.remountPlayerOnSkinUpdate` is forced to false** if dismount is disabled.
20. **Migration `moveProperty` returns true when the new key already exists.** The file is
    rewritten and the old key silently discarded, keeping the new value (log: "Detected
    deprecated property").
21. **`database.enabled` / `MySQL.Enabled` override `database.type` unconditionally** if either
    is still present, even when `database.type` is set.
22. **Legacy table-name files are written during config migration**, before storage exists. This
    happens only if the MySQL type was resolved, and on every load while the old keys survive. In
    practice it happens once, because the rewrite drops them.
23. **Values read once**: the `disable*Command` keys, `server.proxyMode.*`,
    `advanced.enablePaperJoinListener` and `api.fetchRecommendedSkins` need a restart. Everything
    else is live after `/sr reload`.
24. **Proxy-mode deprecated marker files** `enableProxyMode.txt`, `disableProxyMode.txt` and
    `enableSkinStorageAPI.txt` are still honoured (§8.3). The startup also deletes
    `(README) Use proxy config for settings! (README).txt`, with a misleading error message on
    failure.
25. **`playerHeadChatObjects` defaults to false**, so `<skin_head>` placeholders render empty.
    Enabling it requires the client/server to support object components (1.21.9+ "player head"
    object text).
26. **Section comments for `login` and `api` do not exist.** `gui`, `dev` and the others start
    with a `"\n"`, giving a blank line. The `dev` comment begins with "Update settings" and the
    `noautoupdate.txt` hint even though `dev` contains only `debug`.

---

## 15. Notes for the Pumpkin port

- A Rust port can use any YAML library (e.g. `serde_yaml`). Keep:
  - the key paths and defaults exactly;
  - fall back to the default on wrong type;
  - clamp capped ints;
  - rewrite the file when keys are missing or invalid, or after migration, keeping comments
    (hand-write the comment template);
  - the v14 migration table if importing old configs is desired.
- Platform-specific keys whose Java readers are only on Bukkit/mod: `advanced.enablePaperJoinListener`,
  `advanced.teleportRefresh`, `server.resourcePackFix`, the dismount/remount/passenger keys, the
  `server.sound.*` keys and `commands.forceDefaultPermissions`. They must be given Pumpkin
  semantics or be documented as no-ops. They should still be **parsed and written** so a shared
  config stays compatible across a network.

---

## 16. Called from / calls into

**Config is read from (other agent's areas):**
- Commands: `SkinCommand` (cooldowns, custom help, `<skin_head>`), `SkullCommand` (cooldowns,
  `<skin_head>`), `SRCommand` (`/sr reload` → `loadConfig`, `/sr info` expiry), `SRCommandService`
  (`dev.debug` in `/sr status`), `SRCommandManager` (proxy command restrictions), and the
  `disable*Command` keys in `SRPlugin.initCommands`.
- Permissions: `SkinPermissionManager` (per-skin permissions, disabled skins, URL restriction),
  and Bungee `WrapperCommandSender` (`forceDefaultPermissions`).
- Messages/locales: `SkinsRestorerLocale` (`messages.locale`, `disablePrefix`),
  `AbstractSRCommandSender` (`consoleLocale`), the platform `WrapperPlayer`s (`perIssuerLocale`,
  `locale`), and `SRHelpers.formatEpoch*` (`dateFormat`).
- GUI: `GUIStorage`, `GUIUtils` (`gui.*`).
- Listeners/login: `LoginProfileListenerAdapter` (`disableOnJoinSkins`, `noSkinIfLoginCanceled`),
  `OfflineModeWarningService`, Bukkit `SRBukkitInit` / `PlayerResourcePackStatusListener` /
  `SkinApplierBukkit`, and `SpigotPassengerUtil` / `SkinApplierMod`.
- Update checker: `UpdateCheckExecutor` (`noConnections`).
- Platform: `SoundUtil` (`server.sound.*`), and `SRServerPlugin` (`server.proxyMode.*`,
  `database.type`).

**Config is read from (this agent's areas, files 02/03/05):**
- Storage: `PlayerStorageImpl` (history/favourite limits, default skins, `alwaysApplyPremium`),
  `SkinStorageImpl` (default-skin preload, expiry, auto-update), `CacheStorageImpl` (UUID
  expiry), the File/MySQL/PostgreSQL adapters (GUI lists, table prefix), and the MySQL/PostgreSQL
  providers (connection).
- Connections: `HttpClient` (`noConnections`), `MineSkinAPIImpl` (API key, secret skins),
  `MojangAPIImpl` / `MojangBatchAPI` / `ServiceCheckerService` (Ely.by, batch window),
  `RecommendationsState` (fetch flag, GUI recommendation filter), and `DumpService` (config
  export, storage type).
- Core: `SRPlugin.loadConfig/revertSettings/loadStorage/startup`, `MetricsCounter` (`database.type`).

**Config calls into:** `SRLogger` (migration logs), `SRPlugin.getDataFolder()` (legacy table
files), `SRHelpers.writeIfNeeded`, `LocaleParser`, `CustomSkinData.sanitizeCustomSkinName` (via
adapters), and `SharedGUI.HEAD_COUNT_PER_PAGE` (defaults for history and favourites).

---

## 17. Could not be determined in-repo

- The exact ConfigMe fork behaviour (commit `beefdbdf7e` of `SkinsRestorer/ConfigMe`), which is
  not vendored:
  - whether enum matching ignores case;
  - whether booleans accept the strings `"true"`/`"false"`;
  - the exact YAML export style (indentation, quoting, comment line rendering for `"\n"`-prefixed
    lines);
  - whether `reload()` re-runs the migration service.

  §1.3 and §11 describe standard ConfigMe 1.x behaviour.
- `serverAdapter.determineProxy()` per platform (other agent / platform layer).
