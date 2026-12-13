# Changelog

## 1.1.2

### Changed
- **The update check asks the Pumpkin Marketplace instead of GitHub.** At start and every 1-4 hours the plugin sends
  `GET https://market.pumpkinmc.org/api/v1/rest/check-update` with `plugin_name`, `current_version` and
  `api_version` (the plugin API this build targets, `0.2.0`), so a server is only told about versions it can load.
  Nothing is requested from `api.github.com` any more; the plugin's host list is now `market.pumpkinmc.org` for the
  update check. The marketplace's `update_available` decides; an update is only announced when the version it names is
  newer than the running one, so a listing that lags behind a locally built version does not nag. An unknown plugin
  (404), a rejected request (400), another status, an empty or malformed answer, missing fields or an answer over
  2 MiB log the warning `Failed to get update info from market.pumpkinmc.org` (details at debug level) and the check
  runs again at its next time.
- The log banner and the `OUTDATED` message for admins (all 60 locale files) point to the plugin's page on the
  Pumpkin Marketplace (https://market.pumpkinmc.org/plugin/KGHzFTWD) instead of GitHub releases. The issue tracker
  stays on GitHub. `noautoupdate.txt` and `advanced.noConnections` stop the check as before.
- The selftest `update_check_release` (a request to the real release endpoint) is replaced by `update_check_decision`,
  which runs the request and the decision on canned answers: no test contacts the real marketplace.
- Test tooling: the stub serves `market.pumpkinmc.org` (modes `current`, `lagging`, `unknownplugin`, `badrequest`,
  `nofields`), scenarios can set a stub mode before the server boots (`# stub-mode: host=mode`), and four new
  scenarios cover no update, a lagging listing, a failed check and `noautoupdate.txt`.

## 1.1.1

### Changed
- **`pumpkin.selfRefresh` defaults to `RESPAWN`**: a player sees their own new skin without a reconnect (a brief
  world-loading screen instead). Confirmed with a Minecraft 26.4 client: the skin is drawn and the player's chat
  messages are not marked as not secure. An existing `config.yml` keeps the value it holds (`TRANSFER` from
  1.1.0 and earlier); set `RESPAWN` there to get the new behaviour. Clients not on 26.4 get `NOTICE`.

## 1.1.0

Moves the plugin to Pumpkin's plugin API v0.2 (Pumpkin `0.3.0+26.4-26.70`, Minecraft 26.4). API v0.1 is gone
upstream: Pumpkin 0.3.0 refuses 1.0.x ("unsupported version of the API: 0.1.0"). Commands, permissions, config
keys, storage files and the IPC API are unchanged; a 1.0.x config and data folder load as they are.

- Built for `wasm32-wasip3` with Rust 1.100.1 (pinned in `rust-toolchain.toml`). Network requests run on
  `wasi:http` 0.3 in the background, outside the server's plugin lock; a truncated response body still counts as
  a failed request and is retried.
- **The skins menu closes on the server** when a click closes it (`player.close-inventory`). Before, only the
  client was told, and the player's first clicks in their own inventory afterwards could be lost.
- **Heads in chat** (`advanced.playerHeadChatObjects`, off by default) now work: `<skin_head>` shows the skin's
  head to clients from Minecraft 26.1. In 1.0.x the option had no visible effect.
- **`pumpkin.transferPort` defaults to 0**, the port the server listens on (1.0.x needed it set by hand and
  defaulted to 25565). An explicit port is still used as an override (port forwarding, a proxy); a 1.0.x file
  keeps its `25565`, and the plugin says once per run when that is not the server's own port.
- **New `pumpkin.selfRefresh: RESPAWN`** (experimental): the player sees their own new skin without a reconnect,
  because their own tab entry is replaced during the world round trip. Verified on the wire with the test bot;
  not yet with a real client, so `TRANSFER` stays the default. Clients not on 26.4 get `NOTICE`.
- After a skin refresh the XP bar is sent again through the server (`set-experience-points`) instead of a
  hand-built packet, and favourite heads glow through the typed item API instead of raw component bytes.

## 1.0.2

The port copied SkinsRestorer too literally in places. This release replaces what only made sense on Java servers.

- **Removed `/sr dump`** and the permission `PumpkinSkins:admincommand.dump`. The plugin no longer contacts
  `bytebin.lucko.me` and no longer asks for the `sys.info.os` host permission.
- **`config.yml` holds only options that work on Pumpkin** (63 keys instead of 81), with comments written for
  this plugin. Removed: `database.*`, `commands.forceDefaultPermissions`, `proxy.notAllowedCommandServers.*`,
  `server.resourcePackFix`, `server.proxyMode.api`, `advanced.enablePaperJoinListener`, `advanced.teleportRefresh`.
  A SkinsRestorer or 1.0.x file is converted once: every value that still applies is kept, the old file is saved
  as `config.yml.backup-<time>`, and one log line names what was dropped. Unknown keys and invalid values are
  reported.
- **Bedrock players** follow Pumpkin's rules, not Floodgate's: a stored skin, else the default skins, never a
  lookup of the Bedrock name at Mojang (also for `/skin clear` and the API); no refresh; the `/skins` chest menu is
  refused, because Bedrock inventory actions bypass it. Bedrock clients cannot be shown skins set by the plugin on
  plugin API v0.1.
- **Players behind Velocity/BungeeCord forwarding** are treated as online players: their own skin is no longer
  replaced by a default skin, no lookup on every join, no cracked-launcher warning.
- Messages say PumpkinSkins in all 60 languages, chat prefix `[PumpkinSkins]`; MineSkin requests identify as
  `PumpkinSkins/MineSkinAPI`.
- `noautoupdate.txt` now really switches the update check off.
- Fixed two broken links in the `pt_BR` and `ru` locales.

## 1.0.1

- The update check asked the SkinsRestorer repository and announced SkinsRestorer's version numbers and download
  page. It now reads the releases of PumpkinSkins, and the banner, the `OUTDATED` message and the links name this
  plugin.
- The log banner and the header of `config.yml` no longer send admins to SkinsRestorer's support channels or
  supporter page; problems with the port are reported in this repository.
- Requests identify themselves as `PumpkinSkins/<version> (PUMPKIN)`.
- The GPL-3.0 text is carried in the plugin file and written to `plugins/data/PumpkinSkins/LICENSE.txt` at start.
- README: a table of every host the plugin contacts and what `/sr dump` uploads.

## 1.0.0

First release: a port of SkinsRestorer 15 to Pumpkin MC (plugin API v0.1).

- Commands `/skin`, `/skins` (GUI), `/sr`, `/skull` with SkinsRestorer's permissions (as
  `PumpkinSkins:<x>`), messages (60 locales), config and byte-compatible FILE storage.
- Lookup chains (Mojang, Ely.by, Eclipse, MineSkin), cooldowns, history, favourites, recommendations.
- Skin refresh for other players through a void limbo world; own refresh by an automatic transfer (`pumpkin.selfRefresh`, default `TRANSFER`; `NOTICE` to only ask for a rejoin; falls back to `NOTICE` without a usable host).
- Hardening: login gate (`disableOnJoinSkins`, `login.noSkinIfLoginCanceled`), offline-mode warning,
  Bedrock players get only stored skins, vehicle dismount and remount on apply, limbo world ownership
  marker and teardown on unload, atomic writes that no longer leave partial temp files, `/sr dump` with
  host version and OS.
- Skin API for other plugins over IPC (`docs/API.md`) and an example consumer.
- Proxy backend mode (`server.proxyMode.detection: ENABLED`, or the deprecated marker files): `sr:messagechannel`
  messages `skinUpdateV2/V3`, `giveSkull`, `openGUI`, acks and GUI actions. `AUTO` cannot ask the host, see PARITY D2.
  One new pure-Rust dependency, `miniz_oxide`, for the gzip of `openGUI`.
- Update check as in SkinsRestorer (GitHub releases, banner in the log, `OUTDATED` message for admins, disabled by
  `advanced.noConnections` or `noautoupdate.txt`); no auto-updater.
- The `pumpkin.selfRefresh` default is `TRANSFER`; an existing `config.yml` keeps its value. A player is not
  transferred twice within 60 s, Bedrock players never.
- Test tooling: loopback stub of every web service and a test-only host map (`docs/BOT_TESTING.md`), bot steps
  `tab_complete`, `expect_suggestions`, `swarm`, `expect_stub`, `expect_log_max`; scenarios for every command, the
  HTTP failure matrix, 50 logins in 10 s, reload and restart.
- Not included: MySQL/PostgreSQL, bStats (see `docs/port/PARITY.md`).
