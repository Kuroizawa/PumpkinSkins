# PumpkinSkins

PumpkinSkins is a skin management plugin for [Pumpkin MC](https://github.com/Pumpkin-MC/Pumpkin),
written in Rust and compiled to WebAssembly (`wasm32-wasip2`). It is a port of
[SkinsRestorer](https://github.com/SkinsRestorer/SkinsRestorer): the same commands, permissions,
messages, config keys, storage formats and lookup chains, on a platform with a smaller API.

Version 1.0.1. Target: Pumpkin master (plugin API v0.1).

## Install

1. Build: `scripts/dev.sh build` (needs the `wasm32-wasip2` target); the plugin is
   `target/wasm32-wasip2/release/pumpkin_skins.wasm`.
2. Copy it to the server's `plugins/` folder and grant it the permissions it asks for
   (HTTP outbound, data folder read/write, `sys.info.os`).
3. Start the server. The data folder is `plugins/data/PumpkinSkins/` (`config.yml`, `locales/`,
   skin storage).

## Commands

`/skin`, `/skins` (chest GUI), `/sr` (alias `/skinsrestorer`), `/skull`. Names, aliases, arguments
and messages follow SkinsRestorer; `/sr help` and `/skin help` list what you may use.

Debugging (console only): `skinsdebug selftest`.

## Permissions

Pumpkin nodes must start with the plugin name, so SkinsRestorer's `skinsrestorer.<x>` is
`PumpkinSkins:<x>`. Per-skin permissions are `PumpkinSkins:skin.<name>`. This table is generated
from the registry and checked by a unit test (`UPDATE_README=1 scripts/dev.sh test` rewrites it).

<!-- permissions:begin -->
| Node | Default | Java node |
|---|---|---|
| `PumpkinSkins:command` | everyone | `skinsrestorer.command` |
| `PumpkinSkins:admincommand` | op | `skinsrestorer.admincommand` |
| `PumpkinSkins:command.skull` | op | `skinsrestorer.command.skull` |
| `PumpkinSkins:command.gui` | everyone | `skinsrestorer.command.gui` |
| `PumpkinSkins:command.set` | everyone | `skinsrestorer.command.set` |
| `PumpkinSkins:command.set.other` | op | `skinsrestorer.command.set.other` |
| `PumpkinSkins:command.set.url` | everyone | `skinsrestorer.command.set.url` |
| `PumpkinSkins:command.clear` | everyone | `skinsrestorer.command.clear` |
| `PumpkinSkins:command.clear.other` | op | `skinsrestorer.command.clear.other` |
| `PumpkinSkins:command.random` | everyone | `skinsrestorer.command.random` |
| `PumpkinSkins:command.random.other` | op | `skinsrestorer.command.random.other` |
| `PumpkinSkins:command.search` | everyone | `skinsrestorer.command.search` |
| `PumpkinSkins:command.edit` | everyone | `skinsrestorer.command.edit` |
| `PumpkinSkins:command.update` | everyone | `skinsrestorer.command.update` |
| `PumpkinSkins:command.update.other` | op | `skinsrestorer.command.update.other` |
| `PumpkinSkins:command.undo` | everyone | `skinsrestorer.command.undo` |
| `PumpkinSkins:command.undo.other` | op | `skinsrestorer.command.undo.other` |
| `PumpkinSkins:command.favourite` | everyone | `skinsrestorer.command.favourite` |
| `PumpkinSkins:command.favourite.other` | op | `skinsrestorer.command.favourite.other` |
| `PumpkinSkins:admincommand.skull.get` | op | `skinsrestorer.admincommand.skull.get` |
| `PumpkinSkins:admincommand.skull.get.other` | op | `skinsrestorer.admincommand.skull.get.other` |
| `PumpkinSkins:admincommand.skull.get.url` | op | `skinsrestorer.admincommand.skull.get.url` |
| `PumpkinSkins:admincommand.skull.random` | op | `skinsrestorer.admincommand.skull.random` |
| `PumpkinSkins:admincommand.skull.random.other` | op | `skinsrestorer.admincommand.skull.random.other` |
| `PumpkinSkins:admincommand.reload` | op | `skinsrestorer.admincommand.reload` |
| `PumpkinSkins:admincommand.status` | op | `skinsrestorer.admincommand.status` |
| `PumpkinSkins:admincommand.drop` | op | `skinsrestorer.admincommand.drop` |
| `PumpkinSkins:admincommand.info` | op | `skinsrestorer.admincommand.info` |
| `PumpkinSkins:admincommand.applyskin` | op | `skinsrestorer.admincommand.applyskin` |
| `PumpkinSkins:admincommand.createcustom` | op | `skinsrestorer.admincommand.createcustom` |
| `PumpkinSkins:admincommand.purgeolddata` | op | `skinsrestorer.admincommand.purgeolddata` |
| `PumpkinSkins:admincommand.dump` | op | `skinsrestorer.admincommand.dump` |
| `PumpkinSkins:bypasscooldown` | op | `skinsrestorer.bypasscooldown` |
| `PumpkinSkins:bypassdisabled` | op | `skinsrestorer.bypassdisabled` |
| `PumpkinSkins:ownskin` | op | `skinsrestorer.ownskin` |
<!-- permissions:end -->

## Configuration

`config.yml` has the same key paths, defaults, clamps and migrations as SkinsRestorer 15. Bukkit
specific keys are parsed and kept; their Pumpkin meaning is listed in `docs/port/PARITY.md`.
Pumpkin-only settings live in the `pumpkin:` section (`selfRefresh`, `transferHost`,
`transferPort`, `limboWorld`). Messages: the 60 SkinsRestorer locale files are embedded; overrides go
to `locales/custom/`.

## Migrating a SkinsRestorer data folder

Copy the FILE-backend folder (`players/`, `skins/`, `urls/`, `custom/`, `cache/`, ...) into
`plugins/data/PumpkinSkins/`. The formats are byte compatible; a unit test loads and re-saves a
real folder and asserts identical bytes. A corrupt file is moved aside (quarantined) instead of
being replaced. MySQL/PostgreSQL are not available: `database.type` other than FILE logs an error and
FILE is used.

## Using the skin API from another plugin

Over Pumpkin IPC with JSON requests: see `docs/API.md` and `examples/skins-api-consumer`.

## Network connections

The plugin talks to these hosts, and to no others:

| When | Host | What is sent |
|---|---|---|
| Skin lookups (join, `/skin`, `/skull`) | `api.minecraftservices.com`, `api.mojang.com`, `sessionserver.mojang.com`, `account.ely.by`, `skinsystem.ely.by`, `eclipse.skinsrestorer.net` | the player name or UUID that is looked up |
| `/skin url`, `/skull url`, custom skins from an image | `api.mineskin.org`, `axolotl.skinsrestorer.net` | the image URL the player gave |
| Recommended skins in `/skins` | `cool-skins.skinsrestorer.net` | nothing (a list is downloaded) |
| Update check at start and every 1-4 hours | `api.github.com` (this repository's latest release) | nothing |
| **Only when an admin runs `/sr dump`** | `bytebin.lucko.me` | a support report: plugin version and build, storage type, proxy mode, the plugin config with secrets redacted, the Pumpkin version, and the operating system's name, version and architecture. It is uploaded as a paste that anyone with the link can read. |

The `eclipse`, `axolotl` and `cool-skins` hosts are services run by the SkinsRestorer project, the
same ones SkinsRestorer itself uses. Requests carry the user agent `PumpkinSkins/<version> (PUMPKIN)`.
`advanced.noConnections: true` stops every connection; an empty file `noautoupdate.txt` in the data
folder stops only the update check.

## Limitations

- Seeing your own new skin needs a reconnect on plugin API v0.1: by default (`pumpkin.selfRefresh: TRANSFER`) the plugin transfers the player to the address they connected with (port `pumpkin.transferPort`, default 25565; needs `accepts_transfers = true`); `NOTICE` only asks them to rejoin.
- Bedrock players: only an explicitly stored skin is applied, no lookups (Floodgate rule).
- Proxy backend mode (a Pumpkin server behind a proxy that runs SkinsRestorer, `sr:messagechannel`) is implemented, but `server.proxyMode.detection: AUTO` cannot ask the host whether it is behind a proxy: set `ENABLED` there.
- The update check looks at the releases of this repository (banner in the log, `OUTDATED` message for admins); there is no auto-updater. No bStats, no MySQL/PostgreSQL.
- The void limbo world used for refreshing leaves a few hundred KB of region files once visited.

All deviations with proof: `docs/port/PARITY.md`. Manual checks that need a real client:
`docs/TESTING.md`.

## Credit & Licence

PumpkinSkins is a port of SkinsRestorer (by the SkinsRestorer Team, GPL-3.0). This project is
licensed under the **GNU General Public License v3.0** (`GPL-3.0-only`); see [LICENSE](LICENSE).

## Development

- `scripts/dev.sh test` native unit tests for `skins-core`
- `scripts/dev.sh build` release WASM plugin
- `scripts/dev.sh deploy` build and copy into `run/plugins/`
- `scripts/dev.sh smoke [seconds]` boot a headless server and check the plugin loads cleanly
- `BOT_PORT=25642 scripts/bot-test.sh [scenario]` in-game scenarios with the headless bot
  (`docs/BOT_TESTING.md`)
