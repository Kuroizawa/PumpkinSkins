# Changelog

## 1.0.0

First release: a port of SkinsRestorer 15 to Pumpkin MC (plugin API v0.1).

- Commands `/skin`, `/skins` (GUI), `/sr`, `/skull` with SkinsRestorer's permissions (as
  `PumpkinSkins:<x>`), messages (60 locales), config and byte-compatible FILE storage.
- Lookup chains (Mojang, Ely.by, Eclipse, MineSkin), cooldowns, history, favourites, recommendations.
- Skin refresh for other players through a void limbo world; own refresh by reconnect (`pumpkin.selfRefresh`).
- Hardening: login gate (`disableOnJoinSkins`, `login.noSkinIfLoginCanceled`), offline-mode warning,
  Bedrock players get only stored skins, vehicle dismount and remount on apply, limbo world ownership
  marker and teardown on unload, atomic writes that no longer leave partial temp files, `/sr dump` with
  host version and OS.
- Skin API for other plugins over IPC (`docs/API.md`) and an example consumer.
- Not included: MySQL/PostgreSQL, proxy mode, update check, bStats (see `docs/port/PARITY.md`).
