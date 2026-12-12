# Changelog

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
