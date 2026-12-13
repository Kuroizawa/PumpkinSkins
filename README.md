# PumpkinSkins

PumpkinSkins is a skin management plugin for [Pumpkin MC](https://github.com/Pumpkin-MC/Pumpkin),
written in Rust and compiled to WebAssembly (`wasm32-wasip3`). It is a port of
[SkinsRestorer](https://github.com/SkinsRestorer/SkinsRestorer): the same commands, permissions,
messages, config keys, storage formats and lookup chains, on a platform with a smaller API.

Version 1.1.0. Requires Pumpkin 0.3.0 or later (plugin API v0.2; built and tested against
`0.3.0+26.4-26.70`) and Minecraft 26.4 clients. PumpkinSkins 1.0.x was built for plugin API v0.1,
which Pumpkin 0.3.0 refuses ("unsupported version of the API: 0.1.0"); replace the `.wasm` with
1.1.0, which reads the same config and data folder.

## Install

1. Build: `scripts/dev.sh build` (Rust 1.100.1 and the `wasm32-wasip3` target, both pinned in
   `rust-toolchain.toml`); the plugin is `target/wasm32-wasip3/release/pumpkin_skins.wasm`.
2. Copy it to the server's `plugins/` folder and grant it the permissions it asks for
   (HTTP outbound, data folder read/write).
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
| `PumpkinSkins:bypasscooldown` | op | `skinsrestorer.bypasscooldown` |
| `PumpkinSkins:bypassdisabled` | op | `skinsrestorer.bypassdisabled` |
| `PumpkinSkins:ownskin` | op | `skinsrestorer.ownskin` |
<!-- permissions:end -->

## Configuration

`config.yml` holds only the options that work on Pumpkin, each with a comment that describes what
it does here. They keep SkinsRestorer 15's key names, nesting, defaults and clamps, so a
SkinsRestorer guide that names an option still applies. Pumpkin-only settings live in the
`pumpkin:` section (`selfRefresh`, `transferHost`, `transferPort`, `limboWorld`). `/sr reload`
re-reads the file; the `disable*Command` options, `server.proxyMode.detection` and
`pumpkin.limboWorld` need a restart.

Not available on Pumpkin, and therefore not in the file: the `database` section (storage is always
FILE), `proxy.notAllowedCommandServers` (a setting of the proxy plugin), `server.proxyMode.api`,
`commands.forceDefaultPermissions`, `server.resourcePackFix`, `advanced.enablePaperJoinListener` and
`advanced.teleportRefresh`. A `config.yml` copied from SkinsRestorer, or written by PumpkinSkins
1.0.x, still loads with all its values: the plugin logs one line naming the settings it cannot use
(and one error if the file asked for MySQL/PostgreSQL), rewrites the file once in the current form
and keeps the old one as `config.yml.backup-<time>`. A file is only rewritten when something in it
needs it (missing or invalid keys, an old layout, removed settings), never on every start; every
rewrite of an existing file is preceded by such a backup. Unknown keys are reported and ignored.
Details and the full option-by-option audit: `docs/port/config-audit.md`.

Messages: the 60 SkinsRestorer locale files are embedded; overrides go to `locales/custom/`.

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
| Update check at start and every 1-4 hours | `market.pumpkinmc.org` (the Pumpkin Marketplace) | the plugin name, its version and the plugin API version it was built for (`plugin_name`, `current_version`, `api_version`) |

The `eclipse`, `axolotl` and `cool-skins` hosts are services run by the SkinsRestorer project, the
same ones SkinsRestorer itself uses. Requests carry the user agent `PumpkinSkins/<version> (PUMPKIN)` (`PumpkinSkins/MineSkinAPI` for MineSkin).
`advanced.noConnections: true` stops every connection; an empty file `noautoupdate.txt` in the data
folder stops only the update check.

## Limitations

- Seeing your own new skin: by default (`pumpkin.selfRefresh: RESPAWN`, since 1.1.1) the player sees it without a reconnect, because their own tab entry is replaced during the short world round trip (a brief world-loading screen); players on another client version than 26.4 get `NOTICE`. `TRANSFER` (the default up to 1.1.0, kept by a config file that holds it) reconnects the player to the address they connected with (port `pumpkin.transferPort`, default 0 = the port the server listens on; needs `accepts_transfers = true`); `NOTICE` only asks them to rejoin. A `transferPort` from a 1.0.x file (25565) is kept; set it to 0 if your server listens elsewhere.
- Heads in chat (`advanced.playerHeadChatObjects`, off by default as in SkinsRestorer) need Minecraft 26.1 or newer on the client; older clients, admitted by a version plugin, see the word `player_sprite`.
- Bedrock players (Pumpkin's own Bedrock support): Java players see the skin this plugin sets for them (a stored skin, else a default skin when `storage.defaultSkins` is on; their name is never looked up at Mojang). Bedrock players never see skins set by any plugin, neither on themselves nor on others: Pumpkin converts a player's skin for Bedrock once, when they join. A skin changed after a Bedrock player joined reaches Java players with their next rejoin or world change (no transfer or refresh trip for Bedrock players). The `/skins` menu is not available on Bedrock; `/skin` commands work. Derived from the Pumpkin source, not yet tried with a Bedrock client.
- Behind a proxy that forwards player data (Pumpkin's Velocity/BungeeCord support), players whose login carries a Mojang skin count as online players, as in SkinsRestorer on Paper.
- Proxy backend mode (a Pumpkin server behind a proxy that runs SkinsRestorer, `sr:messagechannel`) is implemented, but `server.proxyMode.detection: AUTO` cannot ask the host whether it is behind a proxy: set `ENABLED` there.
- The update check asks the [Pumpkin Marketplace](https://market.pumpkinmc.org/plugin/KGHzFTWD) whether a newer version is published (banner in the log, `OUTDATED` message for admins); a version that is not newer than the running one is never announced; there is no auto-updater. No bStats, no MySQL/PostgreSQL.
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
