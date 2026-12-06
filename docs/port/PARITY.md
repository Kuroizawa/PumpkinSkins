# PumpkinSkins — parity list, decisions, order

Port of **SkinsRestorer** (`.reference/skinsrestorer`, commit `162ed40`, 15.12.7-SNAPSHOT, GPL-3.0)
to a Pumpkin MC WASM plugin. Goal: **the same logic** — same commands, permissions, messages,
config keys, storage formats, lookup chains, expiry rules and documented quirks — on a platform
with a different (smaller) API. Specs: `docs/port/java-spec/01…09`. Platform facts:
`docs/port/research/pumpkin-skins-feasibility.md` ("feas").

Status words: **PORT** (same behaviour), **ADAPT** (same user-visible behaviour, different
mechanism), **DEFERRED** (not possible on plugin API v0.1 today; the reason is proven in the cited
section; revisit when the API allows), **N/A** (has no meaning on Pumpkin).

## Decisions

| # | Decision |
|---|---|
| D1 | **Layout.** `crates/skins-core` (pure Rust, no Pumpkin dependency, native unit tests: model, config, messages, storage logic, lookup chains, request/response codecs, command logic) + `src/` (cdylib `wasm32-wasip2`, glue). Pinned API: `pumpkin-plugin-api` tag `0.2.2+26.3-26.60`, WIT v0.1; server = Pumpkin master. |
| D2 | **Identity.** Plugin metadata name `PumpkinSkins`; data folder `plugins/data/PumpkinSkins/`. Licence GPL-3.0; README credits SkinsRestorer. Commands keep their names and aliases: `/skin`, `/skins`, `/sr` (`/skinsrestorer`), `/skull`. |
| D3 | **Permissions.** Pumpkin nodes must start with the plugin name: every Java node `skinsrestorer.<x>` becomes `PumpkinSkins:<x>` (e.g. `PumpkinSkins:command.set.url`, `PumpkinSkins:skin.<name>`, `PumpkinSkins:bypasscooldown`). Defaults as in spec06 §6 / spec07 §2 (PLAYER group → everyone, ADMIN group → op, ungrouped → op). `/sr docs permissions` prints the Pumpkin nodes. |
| D4 | **Config.** `config.yml` with the **same key paths, defaults, comments, clamps, post-load corrections and v14 migration** as spec04. Bukkit-only keys are parsed and written; their Pumpkin meaning is listed in the parity table. Pumpkin-only settings live under one extra top-level section `pumpkin:` (D8, D9). |
| D5 | **Messages.** The 60 locale files are shipped unchanged (embedded and written to `locales/repository/`); custom overrides in `locales/custom/*.json`; selection per spec07 §5; MiniMessage is rendered by our own renderer (the tag subset the catalogue and admins' overrides can use: colours incl. hex, decorations, `reset`, `click`, `hover`, `newline`, `gradient`/`rainbow` as plain fallbacks if unused, placeholders, the `<message>` parent chain). Host `i18n` is not used (broken, feas §8). |
| D6 | **Storage.** FILE backend with **byte-compatible** folder layout and JSON (spec02 §3) so a SkinsRestorer data folder can be dropped in, including the legacy migrations. All files are cached in memory, written atomically (rule R6; deviation from Java: a corrupt file is quarantined, not replaced). **MySQL/PostgreSQL: DEFERRED** — every driver blocks or needs an async runtime, and a blocking call holds the server-wide plugin permit (feas §6.2, §8). `database.type` other than FILE logs an error at start and FILE is used. |
| D7 | **HTTP.** `wasi:http` 0.2 through the `wasi` crate, permission `http.outbound`, **start → return → poll** in the single repeating task (feas §6.3). Every lookup the Java code does synchronously on an async thread is a job here: the command answers when the job finishes (same messages, same order). Timeouts, user agent (`SkinsRestorer/<version> (PUMPKIN)`), HTTPS-only and `advanced.noConnections` per spec03 §2. Concurrency caps as in Java (MineSkin 5). |
| D8 | **Applying a skin.** `player.set_skin` is the server-side truth (feas §1). **Others** see it through a world round trip via a void limbo world (feas §4.1) with `CRemovePlayerInfo` hygiene and XP/effect resend. **Self** needs a reconnect on v0.1 (feas §3): `pumpkin.selfRefresh: TRANSFER \| NOTICE` — `TRANSFER` reconnects the player to `pumpkin.transferHost`/`pumpkin.transferPort` with join/leave messages hidden; `NOTICE` applies for others and tells the player that they will see it after rejoining. Default decided by the step-02 experiments. `SkinApplyEvent` semantics (cancel, replace property) are kept inside the plugin and exposed over IPC (D11). |
| D9 | **Login.** Stored skin applied with `set_skin` in `player-login-event` (before anybody gets a tab entry); lookups that need the network start in `async-player-pre-login-event` and are applied when they finish (D8 refresh). Resolution chain exactly spec02 §8 / spec09 §2. Pumpkin's Bedrock players take the place of Floodgate players (no skin applied). |
| D10 | **GUI.** `/skins` as a locked 6-row chest GUI per spec08 (slots, items, clicks, paging, favourites glow); heads through the `profile` component (feas §5). Java's page-boundary bug (spec08 §9) is **kept** unless the owner decides otherwise; it is listed below under open questions. |
| D11 | **API for other plugins.** A Java API cannot be consumed by WASM plugins; the same operations (get/set/remove skin of a player, find skin data, apply, the apply event) are offered over Pumpkin IPC (`send-ipc-message`, JSON), specified in the step-06 plan. |
| D12 | **Proxy mode.** A backend behind a proxy running the Java SkinsRestorer talks over `sr:messagechannel` (spec05 §4, spec09 §4). Whether v0.1 delivers inbound plugin messages is researched in step 06; until proven otherwise this is **DEFERRED**. `server.proxyMode.*` keys are parsed. |
| D13 | **Metrics / update check / dump.** bStats: N/A (no Pumpkin service). Update check and `/sr dump` (bytebin upload) and `/sr status` (service checker): PORT over D7. |
| D14 | **Time units and quirks.** All unit quirks of spec02 §12 / spec03 §12 (minutes vs seconds, epoch seconds vs Javadoc) are reproduced exactly, with a test per quirk. Quirks that are crashes, data loss or races in the Java batching code are fixed and listed here when found. |

## Order of work

| Step | Plan | Content |
|---|---|---|
| 01 | `01-scaffold-core-model-config-messages.md` | workspace, build scripts, loading plugin stub; core: property/textures model, validation, utils, full config, messages + MiniMessage |
| 02 | `02-core-storage-connections.md` | core: file-format storage, skin/player/cache storage logic, cooldowns, hardcoded skins, GUI paging; pure request/response codecs and lookup state machines for Mojang, Ely.by, Eclipse, MineSkin, recommendations, service checker |
| 03 | `03-plugin-http-apply-experiments.md` | plugin: data folder, config/locales on disk, HTTP engine, job queue, limbo world, apply + refresh, login flow; the feasibility experiments 1–6 as selftests + a manual checklist |
| 04 | `04-commands-skin.md` | `/skin` tree, selectors, permissions, cooldowns, sound, help |
| 05 | `05-commands-sr-skull.md` | `/sr` tree, `/skull`, dump, status, purge |
| 06 | `06-gui-recommendations.md` | `/skins` GUI, recommended skins, favourites, history |
| 07 | `07-ipc-proxy-hardening-release.md` | IPC API, proxy channel research, bot tests, docs, 1.0.0 |

## Open questions for the owner
- Keep or fix the GUI page-boundary bug (D10)?
- Default of `pumpkin.selfRefresh` (after the experiments).

## Config keys on Pumpkin (step 03, plan D4)

Every key is parsed and written back unchanged (config parity). Keys that name a Bukkit/Paper mechanism get the meaning below.

| Key | Pumpkin meaning |
|---|---|
| `advanced.teleportRefresh` | **no-op.** The refresh is always the world round trip (others) plus `pumpkin.selfRefresh` (self); no teleport-based variant exists. Logged once at debug level when `true`. |
| `server.dismountPlayerOnSkinUpdate`, `server.remountPlayerOnSkinUpdate`, `server.dismountPassengersOnSkinUpdate` | **no-op.** WIT v0.1 has no vehicle/passenger API (no dismount, no passenger list). The round trip changes world; the server detaches riders itself. |
| `server.resourcePackFix` | **no-op.** The Paper resource-pack race it works around does not exist; a TRANSFER reconnect re-sends the pack like any join. |
| `server.sound.enabled`, `server.sound.value` | **kept.** The Bukkit sound name (`ENTITY_PLAYER_TELEPORT, 0.7`) is mapped to a namespaced key (`minecraft:entity.player.teleport`) and played with `play_custom_sound`. |
| `advanced.enablePaperJoinListener` | **no-op.** The login hook is always `AsyncPlayerPreLoginEvent` + `PlayerLoginEvent`. |
| `advanced.disableOnJoinSkins` | **kept** (no skin resolution at login). |
| `advanced.noConnections` | **kept** (every HTTP request is refused with the same error as in Java). |
| `advanced.playerHeadChatObjects` | **no-op** until step 06 decides on chat objects. |
| `login.noSkinIfLoginCanceled` | **limited.** Another plugin cancelling the login cannot be seen at pre-login; the skin is resolved anyway and only applied if the player actually logs in. |
| `login.alwaysApplyPremium`, `login.offlineModeWarning.*` | **kept**; online mode comes from `server.is-online-mode`. |
| `server.proxyMode.*`, `proxy.*` | **parsed only** (D12: proxy channel DEFERRED). |
| `api.*`, `storage.*`, `database.*`, `messages.*`, `commands.*`, `gui.*` | **kept** with the Java meaning (database types other than FILE are step 07 / N/A). |
| `pumpkin.selfRefresh` (`TRANSFER`/`NOTICE`), `pumpkin.transferHost`, `pumpkin.transferPort`, `pumpkin.limboWorld` | **new, Pumpkin only.** See `docs/EXPERIMENTS.md` for the recommended default. |
