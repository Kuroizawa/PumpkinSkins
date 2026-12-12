# config.yml on Pumpkin: audit and compatibility

PumpkinSkins 1.0.0 and 1.0.1 wrote SkinsRestorer's `config.yml` one to one: 77 SkinsRestorer keys
(plus the 4 `pumpkin.*` keys) with SkinsRestorer's comments, header and links. This file records which
of those keys do something on Pumpkin, what was removed, and how files written by SkinsRestorer or by
older PumpkinSkins versions are loaded. Code: `crates/skins-core/src/config/` (`mod.rs` parser,
classification and notices, `render.rs` the generated file, `migrate.rs` the SkinsRestorer layout
migrations), `src/boot.rs` `load_config` (file handling).

## 1. Audit, key by key

Classes: **works** (read and changes behaviour on Pumpkin), **no effect** (read, but cannot change
anything on Pumpkin), **Java only** (not read at all by the port). Only **works** keys are written now,
plus one judgement call (marked). Readers are given as files under `crates/skins-core/src/` (core) or
`src/` (plugin).

| Key | Class | Reader / reason | Now |
|---|---|---|---|
| `messages.locale` | works | `src/msg.rs`, message selection | kept |
| `messages.consoleLocale` | works | `src/msg.rs` | kept |
| `messages.disablePrefix` | works | `messages/renderer.rs`, `src/msg.rs` | kept |
| `messages.perIssuerLocale` | works | `src/msg.rs` | kept |
| `messages.dateFormat` | works | `storage/gui_storage.rs`, `commands/run.rs` (`utils::format_epoch_seconds`, a `SimpleDateFormat` subset; the comment now lists the letters instead of linking the Java docs) | kept |
| `database.type` | Java only | `src/boot.rs` forced anything but FILE back to FILE with an error: no SQL driver can run without blocking the server (PARITY D6) | removed |
| `database.host`, `.port`, `.database`, `.username`, `.password`, `.maxPoolSize`, `.tablePrefix`, `.connectionOptions` | Java only | parsed and written back, never read | removed |
| `commands.forceDefaultPermissions` | no effect | only the post-load correction, which always switched it off because Pumpkin registers permission defaults itself (`src/commands.rs` `PermissionDefault`) | removed |
| `commands.skinChangeCooldown`, `skullGetCooldown`, `skinErrorCooldown`, `skullErrorCooldown` | works | `commands/run.rs` | kept |
| `commands.restrictSkinUrls.enabled`, `.list` | works | `commands/perm.rs`, `commands/run.rs` | kept |
| `commands.disabledSkins.enabled`, `.list` | works | `commands/perm.rs` | kept |
| `commands.perSkinPermissionsConsent`, `commands.perSkinPermissions` | works | `commands/perm.rs` | kept |
| `commands.maxHistoryLength`, `commands.maxFavouriteLength` | works | `storage/player_storage.rs` | kept |
| `commands.customHelp.enabled`, `.message` | works | `commands/run.rs` | kept |
| `commands.disableSkinCommand`, `disableSkullCommand`, `disableGUICommand` | works | `src/commands.rs` (registration), `commands/run.rs` | kept |
| `gui.notUnlockedSkin` | works | `storage/gui_storage.rs` | kept |
| `gui.custom.*`, `gui.players.*`, `gui.recommendations.*` (`enabled`, `index`, `onlyShowList`, `list`) | works | `storage/gui_storage.rs`, `connections/recommendations.rs` | kept |
| `storage.defaultSkins.enabled`, `.applyForPremium`, `.list` | works | `storage/player_storage.rs`, `storage/skin_storage.rs` | kept |
| `storage.disallowAutoUpdateSkin`, `storage.skinExpiresAfter` | works | `storage/skin_storage.rs` (+ `commands/run.rs`) | kept |
| `storage.uuidExpiresAfter` | works | `storage/cache_storage.rs` | kept |
| `proxy.notAllowedCommandServers.enabled`, `.ifNoServerBlockCommand`, `.allowList`, `.list` | Java only | never read: in SkinsRestorer only the BungeeCord/Velocity plugin uses it, and PumpkinSkins only implements the backend side of proxy mode | removed |
| `server.resourcePackFix` | Java only | never read (works around a Paper resource-pack race that Pumpkin does not have) | removed |
| `server.dismountPlayerOnSkinUpdate`, `remountPlayerOnSkinUpdate`, `dismountPassengersOnSkinUpdate` | works | `src/apply.rs` | kept |
| `server.sound.enabled`, `.value` | works | `src/apply.rs` (mapped to a namespaced sound key) | kept |
| `server.proxyMode.detection` | works | `src/proxy.rs` | kept |
| `server.proxyMode.api` | no effect | `src/proxy.rs` used it only to warn that the proxy storage API needs MySQL/PostgreSQL, which can never be set up here; the warning still follows the `enableSkinStorageAPI.txt` marker file | removed |
| `login.noSkinIfLoginCanceled` | works | `src/listener.rs` | kept |
| `login.alwaysApplyPremium` | works | `storage/player_storage.rs` | kept |
| `login.offlineModeWarning.enabled` | works | `src/apply.rs` | kept |
| `api.mineskinAPIKey`, `api.mineskinSecretSkins` | works | `connections/mineskin.rs` | kept |
| `api.fetchRecommendedSkins`, `api.mojangBatchWindowSeconds` | works | `src/jobs.rs` | kept |
| `api.elyByEnabled` | works | lookup chains (`storage/*`, `connections/*`) | kept |
| `advanced.disableOnJoinSkins` | works | `src/listener.rs` | kept |
| `advanced.enablePaperJoinListener` | Java only | never read (the login hook is always the pre-login + login events) | removed |
| `advanced.teleportRefresh` | Java only | never read (the refresh is always the limbo round trip) | removed |
| `advanced.noConnections` | works | every connection path (`connections/http.rs`, `src/jobs.rs`, `src/update.rs`, ...) | kept |
| `advanced.playerHeadChatObjects` | works (since 1.1.0) | `commands/run.rs` builds the head component, `src/text.rs` sends it through `text-component.from-json` as vanilla's `player` object (API v0.2). Clients before 26.1, admitted by a version plugin, get the word `player_sprite` from Pumpkin instead; the comment says so | kept |
| `dev.debug` | works (narrower than Java) | `commands/run.rs`: `/sr status` also lists the successful checks. Java's extra debug logging is the host's log level here; the comment says what it does on Pumpkin | kept |
| `pumpkin.selfRefresh`, `transferHost`, `transferPort`, `limboWorld` | works | `src/apply.rs`, `src/lib.rs`, `src/worlds.rs` | kept |

Comment blocks that were dropped: the "SkinsRestorer config" header box, the SkinsRestorer
installation/troubleshooting/proxy-installation guide links and Discord, the database introduction
(SSL modes, permissions of the database user), the XSeries javadoc link for sounds, the Java
`DateTimeFormatter` link, the MineSkin coupon, the Arclight/vanish note, the update-settings block
(`./plugins/SkinsRestorer/noautoupdate.txt`, an auto-updater the port does not have) and the footer
(SkinFile Generator, SkinSystem/AuthMe, Spigot/GitHub/Discord links). Every kept option has a
comment that describes what it does on Pumpkin, with permission names in the `PumpkinSkins:<node>`
form.

Result: 63 keys (59 SkinsRestorer keys + 4 `pumpkin.*`), about 240 lines instead of about 400. Key
names and nesting of the kept options are unchanged, so SkinsRestorer's documentation of an option
still applies.

Code removed with the options: `DatabaseConfig`/`DatabaseType`, `ProxyConfig`, the fields of the
removed keys, the `ForceDefaultPermissions` post-load rule (and the `supports_default_permissions`
parameter), the v14 migration entries whose target was removed (`MySQL.*`, `database.enabled` /
`MySQL.Enabled` → `database.type`, `SkinWithoutPerm`, `NotAllowedCommandServers.*`,
`ResourcePackFix`, `EnablePaperJoinListener`) and the legacy MySQL table names of the migration
report, which nothing read. `server.proxyMode.api` had a reader in `src/proxy.rs`; its warning now
depends on the marker file only.

## 2. Loading old files

### When the file is written

`config.yml` is written only when `ParseReport::needs_rewrite` is true:

- a kept key is missing or has an unusable value (wrong type, unparsable enum or locale);
- a SkinsRestorer layout migration moved a key (pre-v14 names, the old `customGUI` section);
- the file still holds a removed setting (`REMOVED_KEYS`: the keys of section 1 and their pre-v14
  names `MySQL.*`, `SkinWithoutPerm`, `NotAllowedCommandServers.*`, `ResourcePackFix`,
  `EnablePaperJoinListener`).

The new file is rendered from the parsed values, so every value of a kept key survives (tested). A
rendered file never needs a rewrite, so the conversion happens once and a file is not rewritten on
every start. Unknown keys alone never cause a rewrite. Integers outside their range are clamped in
memory without a rewrite, as before.

Before an existing file with at least one key is rewritten, it is saved as
`config.yml.backup-<unix time>` next to it: the rewrite drops removed and unknown keys, invalid values
and the admin's own comments, and all of that stays readable in the copy. If the copy cannot be
written, `config.yml` is not touched (the parsed values are still used) and an error says so. A file
that is not YAML, or whose top level is not a mapping, is moved to `config.yml.corrupt-<unix time>`
and a default file is written (rule R6, unchanged). The same logic runs on `/sr reload`.

### What the admin is told

At most one line per kind (`config::load_notices`), long key lists cut after 12 names:

| Case | Level | Line |
|---|---|---|
| file asks for MySQL/PostgreSQL | error | `database.type MYSQL is not supported on Pumpkin: an SQL driver would block the whole server. Skins and player data are stored as files in the data folder (FILE).` |
| removed settings found | warn | `config.yml holds settings that have no effect on Pumpkin and were removed from the file: database.*, commands.forceDefaultPermissions, proxy.*, .... The previous file is saved as config.yml.backup-<t>.` |
| unknown keys, no rewrite | warn | `config.yml has unknown keys, ignored: <keys>; delete or correct them.` (every start until fixed) |
| unknown keys, rewrite | warn | `... ignored: <keys>; removed from the file. The previous file is saved as ...` |
| invalid values | warn | `config.yml has invalid values, the defaults are used: <keys>.` |
| missing keys (file had keys) | info | `config.yml: missing keys, the defaults are used: <keys>` |
| old SkinsRestorer layout moved | info | `config.yml: moved <n> keys of an older SkinsRestorer layout to their current names` |

Secrets (database password, MineSkin key) are never part of a line: only key names are listed.

### Storage type MYSQL / POSTGRESQL

Baseline before this change: `database.type` other than FILE logged an error at every start and FILE
was used; the file kept the database section. Now: the requested type is detected from
`database.type`, or from the older `database.enabled` / `MySQL.Enabled` (same precedence as
SkinsRestorer's migration: `database.enabled`, then `MySQL.Enabled`, then `database.type`); the error
line above is logged, FILE is used, and the database section goes to the backup with the rest of the
removed settings. Because the section is gone afterwards, the error appears once, on the start that
converts the file. `storage.type` is not a SkinsRestorer key; it is reported as an unknown key.

### Matrix

| Input | Values used | Rewrite | Backup | Lines | Test (`config::tests`) |
|---|---|---|---|---|---|
| no file | defaults | new file | – | info "Created the default config.yml" | – |
| file written by this version | as written | no | – | none | `default_render_round_trips_cleanly`, `rendered_file_holds_exactly_the_kept_keys` |
| SkinsRestorer 15 file, `database.type: MYSQL`, database filled in | every kept value; `pumpkin.*` defaults; FILE storage | once | yes | error (MYSQL), warn (removed), info (missing `pumpkin.*`) | `skinsrestorer_file_with_mysql_loads_with_one_line_per_problem` |
| SkinsRestorer pre-v14 layout | moved values | once | yes | info (moved), warn (removed), error if `MySQL.Enabled: true` | `migration_v14_layout_moves_kept_keys_and_reports_removed_ones`, `migration_every_moved_key_individually` |
| PumpkinSkins 1.0.0 / 1.0.1 file | every value the admin set | once | yes | warn (removed) | `pumpkinskins_1_0_0_file_keeps_its_values`, `pumpkinskins_1_0_1_file_keeps_every_admin_value` |
| unknown keys only | ignored | no | – | warn, every start | `unknown_keys_are_reported_but_never_cause_a_rewrite` |
| unknown keys + another reason to rewrite | ignored | yes, dropped | yes | warn (names the backup) | same test |
| wrong type / invalid value | default for that key, valid list items kept | yes | yes | warn | `wrong_types_fall_back_and_are_backed_up`, `capped_ints_clamp_without_rewrite_and_reject_strings`, `enum_parsing_case_insensitive_and_invalid_fallback` |
| a section that is a scalar (`messages: 5`) | defaults of its keys | yes | yes | warn (unknown `messages`), info (missing) | `wrong_types_fall_back_and_are_backed_up` |
| a removed section that is empty or a scalar (`proxy: {}`) | – | yes | yes | warn (removed) | same test |
| only a few keys | those + defaults | yes | yes (keeps the admin's comments) | info (missing) | `a_file_with_a_few_keys_is_completed_and_backed_up` |
| empty or comment-only file | defaults | yes | no | none | `empty_yaml_yields_defaults_and_needs_rewrite` |
| not YAML, or top level not a mapping | defaults | quarantined, default written | the quarantined file | error | `corrupt_yaml_returns_error`, `wrong_types_fall_back_and_are_backed_up` |
| backup cannot be written | parsed values | no | – | error + "are ignored" wording | `notices_when_the_backup_failed_and_the_file_stays` (wording; the file I/O is in `src/boot.rs`) |
| database type requested in any spelling | FILE | (with the removal) | yes | error once | `requested_storage_follows_the_java_precedence` |
