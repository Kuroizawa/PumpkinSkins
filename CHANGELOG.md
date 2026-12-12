# Changelog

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
