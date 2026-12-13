# PumpkinSkins — parity list, decisions, order

Port of **SkinsRestorer** (`.reference/skinsrestorer`, commit `162ed40`, 15.12.7-SNAPSHOT, GPL-3.0)
to a Pumpkin MC WASM plugin. Goal: **the same logic** — same commands, permissions, messages,
config keys, storage formats, lookup chains, expiry rules and documented quirks — on a platform
with a different (smaller) API. Specs: `docs/port/java-spec/01…09`. Platform facts:
`docs/port/research/pumpkin-skins-feasibility.md` ("feas").

Status words: **PORT** (same behaviour), **ADAPT** (same user-visible behaviour, different
mechanism), **DEFERRED** (not possible on the plugin API today (v0.2 since 1.1.0, v0.1 before); the reason is proven in the cited
section; revisit when the API allows), **N/A** (has no meaning on Pumpkin).

## Decisions

| # | Decision |
|---|---|
| D1 | **Layout.** `crates/skins-core` (pure Rust, no Pumpkin dependency, native unit tests: model, config, messages, storage logic, lookup chains, request/response codecs, command logic) + `src/` (cdylib `wasm32-wasip3`, glue). Pinned API: `pumpkin-plugin-api` tag `0.3.0+26.4-26.70`, WIT v0.2 (async); server = the Pumpkin release `0.3.0+26.4-26.70` (Minecraft 26.4). Until 1.0.2: `wasm32-wasip2`, tag `0.2.2+26.3-26.60`, WIT v0.1, Pumpkin master. Migration: plan 07, `research/api-v0.2-migration.md`. |
| D2 | **Identity.** Plugin metadata name `PumpkinSkins`; data folder `plugins/data/PumpkinSkins/`. Licence GPL-3.0; README credits SkinsRestorer. Commands keep their names and aliases: `/skin`, `/skins`, `/sr` (`/skinsrestorer`), `/skull`. |
| D3 | **Permissions.** Pumpkin nodes must start with the plugin name: every Java node `skinsrestorer.<x>` becomes `PumpkinSkins:<x>` (e.g. `PumpkinSkins:command.set.url`, `PumpkinSkins:skin.<name>`, `PumpkinSkins:bypasscooldown`). Defaults as in spec06 §6 / spec07 §2 (PLAYER group → everyone, ADMIN group → op, ungrouped → op). `/sr docs permissions` prints the Pumpkin nodes. |
| D4 | **Config.** `config.yml` with the **same key paths, defaults, clamps, post-load corrections and v14 migration** as spec04 for every option that works on Pumpkin; options that only work on Java servers are **removed** (not written, reported once and dropped from an old file, which is kept as a backup), and the comments are PumpkinSkins's own. Audit and compatibility matrix: [`config-audit.md`](config-audit.md). Pumpkin-only settings live under one extra top-level section `pumpkin:` (D8, D9). |
| D5 | **Messages.** The 60 locale files are shipped unchanged (embedded and written to `locales/repository/`); custom overrides in `locales/custom/*.json`; selection per spec07 §5; MiniMessage is rendered by our own renderer (the tag subset the catalogue and admins' overrides can use: colours incl. hex, decorations, `reset`, `click`, `hover`, `newline`, `gradient`/`rainbow` as plain fallbacks if unused, placeholders, the `<message>` parent chain). Host `i18n` is not used (broken, feas §8). |
| D6 | **Storage.** FILE backend with **byte-compatible** folder layout and JSON (spec02 §3) so a SkinsRestorer data folder can be dropped in, including the legacy migrations. All files are cached in memory, written atomically (rule R6; deviation from Java: a corrupt file is quarantined, not replaced). **MySQL/PostgreSQL: DEFERRED** — every driver blocks or needs an async runtime, and a blocking call holds the server-wide plugin permit (feas §6.2, §8). `database.type` other than FILE logs an error and FILE is used; the database section is removed from `config.yml` (once, with a backup, see `config-audit.md`). |
| D7 | **HTTP.** `wasi:http` 0.3 (bindings generated from vendored WIT, `wit/`), permission `http.outbound`, **start → return → poll**: each request runs as a future spawned with `wit_bindgen::spawn_local`, which goes on after the guest call returned and so outside the one permit all plugins share; the single repeating task picks up the result (research/api-v0.2-migration.md §2; up to 1.0.2 a hand-written state machine over `wasi:http` 0.2 pollables, feas §6.3). Every lookup the Java code does synchronously on an async thread is a job here: the command answers when the job finishes (same messages, same order). Timeouts, user agent (`PumpkinSkins/<version> (PUMPKIN)`, `PumpkinSkins/MineSkinAPI` for MineSkin), HTTPS-only and `advanced.noConnections` per spec03 §2. Concurrency caps as in Java (MineSkin 5). |
| D8 | **Applying a skin.** `player.set_skin` is the server-side truth (feas §1). **Others** see it through a world round trip via a void limbo world (feas §4.1) with `CRemovePlayerInfo` hygiene and XP/effect resend. **Self** (feas §3): `pumpkin.selfRefresh: TRANSFER \| NOTICE \| RESPAWN` — `TRANSFER` reconnects the player to `pumpkin.transferHost`/`pumpkin.transferPort` with join/leave messages hidden; `NOTICE` applies for others and tells the player that they will see it after rejoining; `RESPAWN` (1.1.0, experimental) replaces the player's own tab entry while they are parked in the limbo world (typed REMOVE + hand-encoded ADD through `send-raw-packet`, `skins_core::packets`; research/api-v0.2-migration.md §7 W1, §8), so the Respawn of the way back shows the new skin; clients not on 26.4 get `NOTICE`. Default `RESPAWN` since 1.1.1 (a real 26.4 client confirmed it, `docs/TESTING.md`); `TRANSFER` up to 1.1.0. XP is resent with `set-experience-points` since 1.1.0. `SkinApplyEvent` semantics (cancel, replace property) are kept inside the plugin and exposed over IPC (D11). |
| D9 | **Login.** Stored skin applied with `set_skin` in `player-login-event` (before anybody gets a tab entry); lookups that need the network start in `async-player-pre-login-event` and are applied when they finish (D8 refresh). Resolution chain exactly spec02 §8 / spec09 §2. Bedrock players: see D15 (not the Floodgate rule). `hasOnlineProperties` is whether the login profile carries `textures`, as on Bukkit (D15). |
| D10 | **GUI.** `/skins` as a locked 6-row chest GUI per spec08 (slots, items, clicks, paging, favourites glow); heads through the `profile` component (feas §5). Java's page-boundary bug (spec08 §9) is **kept** unless the owner decides otherwise; it is listed below under open questions. |
| D11 | **API for other plugins.** A Java API cannot be consumed by WASM plugins; the same operations (get/set/remove skin of a player, find skin data, apply, the apply event) are offered over Pumpkin IPC (`send-ipc-message`, JSON), specified in the step-06 plan. |
| D12 | **Proxy mode (backend).** A backend behind a proxy running the Java SkinsRestorer talks over `sr:messagechannel` (spec05 §4, spec09 §4). **PORT (step 06 D2)** with one platform limit: see the D2 row of the step 06 table (AUTO detection cannot ask the host). |
| D13 | **Metrics / update check / status.** bStats: N/A (no Pumpkin service). Update check (**PORT, step 06**) and `/sr status` (service checker): PORT over D7. `/sr dump` is **removed on purpose**, see "Deliberate removals" below. |
| D14 | **Time units and quirks.** All unit quirks of spec02 §12 / spec03 §12 (minutes vs seconds, epoch seconds vs Javadoc) are reproduced exactly, with a test per quirk. Quirks that are crashes, data loss or races in the Java batching code are fixed and listed here when found. |
| D15 | **Bedrock players and the login profile on Pumpkin** (replaces the copied Floodgate rule; section "Bedrock players on Pumpkin" below has the facts with sources). (1) A Bedrock player is one whose `as_bedrock()` is some, decided at `player-login-event`; `as_java()` being none is not the test (simulated players have neither). The pre-login event only gets a hint from the uuid (`skins_core::platform::looks_like_bedrock`) and leaves such players to the login event. (2) Resolution chain: a stored skin as for everyone; otherwise the **default skins** when enabled (whatever `applyForPremium` and the online mode say); **never** the own-skin lookup by name (a Bedrock name is not a Java account). Applies to every caller (`jobs::spawn` marks the machine by uuid, as Java checks Floodgate inside `getSkinForPlayer`), so `/skin clear` and the IPC resolve on a Bedrock player no longer look the gamertag up at Mojang. (3) No refresh for a Bedrock player (no transfer, no round trip, no dismount); a skin set at `player-login-event` reaches Java viewers at once, later changes with the next tab entry. (4) No offline-mode warning for Bedrock players. (5) The `/skins` chest menu is refused for Bedrock players. (6) `hasOnlineProperties` = the login profile has `textures` (Bukkit's definition, `EventWrapper.java:39`), not the server's `online_mode`: behind Pumpkin's own Velocity/BungeeCord forwarding `online_mode` is off but the profile is Mojang's. The pre-login event guesses from `online_mode`; the login event resolves again when the guess was wrong (`skins_core::platform::login_restart`). |

## Deliberate removals

The 1:1 port went further than a Pumpkin plugin needs. These parts of SkinsRestorer are left out on
purpose; they are not gaps to be filled later.

| Removed | Why |
|---|---|
| `/sr dump` (uploads a support report to `bytebin.lucko.me`), its help line, tab completion, permission `PumpkinSkins:admincommand.dump`, the five locale keys `help_sr_dump`, `admincommand_dump_uploading`, `admincommand_dump_success`, `admincommand_dump_error` and `permission_admincommand_dump` in all 60 locale files, `connections/dump.rs`, and the `sys.info.os` host permission (nothing else read the operating system) | The report exists for the SkinsRestorer support team, who do not support this plugin and read no such reports. The plugin no longer contacts `bytebin.lucko.me`, and no config or system information leaves the server. The command is also gone in proxy-backend mode, where only `/sr` help and `/sr status` remain. |
| `config.yml` options that only work on Java servers: `database.*`, `commands.forceDefaultPermissions`, `proxy.notAllowedCommandServers.*`, `server.resourcePackFix`, `server.proxyMode.api`, `advanced.enablePaperJoinListener`, `advanced.teleportRefresh`; SkinsRestorer's header, guide links, update-settings and footer comments | Nothing on Pumpkin reads them, or reading them cannot change anything (no SQL storage, Pumpkin registers permission defaults, no Paper listeners). Old files still load with all their values; see [`config-audit.md`](config-audit.md). |

The Java behaviour specs in `docs/port/java-spec/` and the old plans in `docs/port/plans/` still
describe `/sr dump`, because they document the original code and the work as it was planned.

## Order of work

| Step | Plan | Content |
|---|---|---|
| 01 | `01-scaffold-core-model-config-messages.md` | workspace, build scripts, loading plugin stub; core: property/textures model, validation, utils, full config, messages + MiniMessage |
| 02 | `02-core-storage-connections.md` | core: file-format storage, skin/player/cache storage logic, cooldowns, hardcoded skins, GUI paging; pure request/response codecs and lookup state machines for Mojang, Ely.by, Eclipse, MineSkin, recommendations, service checker |
| 03 | `03-plugin-http-apply-experiments.md` | plugin: data folder, config/locales on disk, HTTP engine, job queue, limbo world, apply + refresh, login flow; the feasibility experiments 1–6 as selftests + a manual checklist |
| 04 | `04-commands-skin.md` | `/skin` tree, selectors, permissions, cooldowns, sound, help |
| 05 | `05-commands-sr-skull.md` | `/sr` tree, `/skull`, status, purge (dump was ported here and removed later, see "Deliberate removals") |
| 06 | `06-gui-recommendations.md` | `/skins` GUI, recommended skins, favourites, history |
| 07 | `07-ipc-proxy-hardening-release.md` | IPC API, proxy channel research, bot tests, docs, 1.0.0 |

## Open questions for the owner
- Keep or fix the GUI page-boundary bug (D10)?
- ~~Default of `pumpkin.selfRefresh`~~ decided by the owner: `TRANSFER` up to 1.1.0, `RESPAWN` since 1.1.1 (confirmed with a real 26.4 client) (see "Config keys on Pumpkin").

## Config keys on Pumpkin (step 03, plan D4; revised after 1.0.1)

Up to 1.0.1 every SkinsRestorer key was parsed and written back unchanged. Since then `config.yml`
holds only the options that work on Pumpkin; the option-by-option audit (works / no effect / Java
only, with the readers), the comments that were dropped and the loading rules for SkinsRestorer and
PumpkinSkins 1.0.x files are in [`config-audit.md`](config-audit.md). Kept options whose Pumpkin
meaning differs from Java:

| Key | Pumpkin meaning |
|---|---|
| `server.dismountPlayerOnSkinUpdate`, `server.remountPlayerOnSkinUpdate`, `server.dismountPassengersOnSkinUpdate` | **kept (step 06 A2).** WIT v0.1 and v0.2 have `entity.get_vehicle` / `remove_passenger` / `add_passenger` / `get_passengers`; apply dismounts, remounts later (bounded wait while a trip is live). |
| `server.sound.enabled`, `server.sound.value` | **kept.** The Bukkit sound name (`ENTITY_PLAYER_TELEPORT, 0.7`) is mapped to a namespaced key (`minecraft:entity.player.teleport`) and played with `play_custom_sound`; a namespaced key works as well. |
| `advanced.disableOnJoinSkins` | **kept** (no skin resolution at login). |
| `advanced.noConnections` | **kept** (every HTTP request is refused with the same error as in Java). |
| `advanced.playerHeadChatObjects` | **PORT since 1.1.0**: `<skin_head>` is vanilla's `player` object with the textures property, built as JSON and passed through `text-component.from-json` (`src/text.rs`; research/api-v0.2-migration.md §7 W11). Clients before 26.1 get `player_sprite` from Pumpkin. In 1.0.x it had no visible effect. `chat_head.scn`, `chat_head_off.scn`. |
| `dev.debug` | **kept, narrower**: `/sr status` also lists the successful checks; log verbosity is the host's. |
| `login.noSkinIfLoginCanceled` | **kept (step 06 A1).** The pre-login event is non-blocking and sees the final `cancelled` flag; the login event re-checks. |
| `login.alwaysApplyPremium`, `login.offlineModeWarning.*` | **kept**; whether a player counts as online is decided from the login profile (D15), not from `server.is-online-mode`. |
| `server.proxyMode.detection` | **kept (step 06 D2).** `ENABLED`/`DISABLED` exact; `AUTO` = the deprecated marker files, else standalone (the host's own proxy setting cannot be read, see the D2 row below). Decided at start, never by `/sr reload`. |
| `api.*`, `storage.*`, `messages.*`, `commands.*`, `gui.*` | **kept** with the Java meaning (`commands.forceDefaultPermissions` removed). |
| `pumpkin.selfRefresh` (`TRANSFER`/`NOTICE`/`RESPAWN`), `pumpkin.transferHost`, `pumpkin.transferPort`, `pumpkin.limboWorld` | **new, Pumpkin only.** Default `selfRefresh` is **`RESPAWN`** since 1.1.1 (**`TRANSFER`** before, owner decisions). Host: `pumpkin.transferHost`, else the address the client connected with (`JavaPlayer.get-server-address`, handshake address, `src/apply.rs` `transfer`, `skins_core::refresh::transfer_host`); port: `pumpkin.transferPort`, default 0 = the port the server listens on (`server.get-port`, v0.2 `server.wit:287`; 1.0.x defaulted to 25565, and a 1.0.x file keeps that value, logged once when it differs); the handshake port itself is still not exposed to plugins (`pumpkin-core/src/net/java/handshake.rs:15` stores only the address). No usable host: that player gets `NOTICE`, one warning per run names the keys. A player transferred in the last 60 s, and Bedrock players, are never transferred (`NOTICE` / nothing). Existing `config.yml` files keep the value they hold. Needs `accepts_transfers = true` (Pumpkin default). |

Removed (Java only or no effect): `database.*`, `commands.forceDefaultPermissions`,
`proxy.notAllowedCommandServers.*`, `server.resourcePackFix`, `server.proxyMode.api`,
`advanced.enablePaperJoinListener`, `advanced.teleportRefresh`.

## Step 06: hardening, final status

| Item | Status | Proof |
|---|---|---|
| A1 login gate (`disableOnJoinSkins`, `noSkinIfLoginCanceled`) | PORT | `src/listener.rs` `login_gate`; Pumpkin `dispatch_event` runs non-blocking handlers after blocking ones |
| A2 dismount/remount | PORT | `src/apply.rs` `dismount`/`remount` (SpigotPassengerUtil) |
| A3 limbo world must not persist | **N/A in part**: no per-world no-save switch, no FS access outside the data folder (permissions are only `fs.read.data`/`fs.write.data`); about 300 KB of region/entities files remain once the world was visited. Mitigation: ownership marker (`PumpkinSkins:limbo` custom data), a foreign world of the same name is refused, the world is unloaded on stop/unload. | `src/worlds.rs` |
| A4 Bedrock | ADAPT (D15): Bedrock players decided at the login event by `as_bedrock()` (pre-login: uuid hint only); stored skin, else default skins, never a name lookup; no refresh; no chest menu (Bedrock inventory actions bypass the click event and the lock). Window close for Bedrock is impossible: the bedrock `clientbound-packet` variant has no container-close. | `src/listener.rs`, `src/jobs.rs`, `src/gui.rs`, `skins_core::platform` |
| A5 plugin API v0.2 | **Done in 1.1.0 (plan 07)**, see D1 and `research/api-v0.2-migration.md`. Text as of 1.0.2: pinned crate and running server use v0.1; v0.2 is host feature `plugin-v0_2` (opt in), `run/pumpkin` is built without it. v0.2 turns 28 functions we use into `async func` (permission checks, teleport, open-gui, transfer, add-effect, packets, world create/unload, passengers, gui/inventory/item-stack setters, ...), and `on-load`, `on-unload`, `handle-event`, IPC send become async. It adds `player.close-inventory` / `has-open-inventory`. Migration needs the guest rewritten for async; the GUI close behaviour is unchanged. | `.reference/pumpkin-master` wit v0.1 vs v0.2 |
| A6 `/sr dump` platform data, `/sr status` version | `/sr dump` **removed** (see "Deliberate removals"). `/sr status` shows `pumpkin_version` (needs no host permission) and the commit from `build.rs`. | `src/commands.rs` |
| A7 GUI page cost | measured: 36 heads, one pass about 0.4 ms, two passes with layout under 1 ms (`gui_page_5000`) | `src/selftest.rs` |
| Offline-mode warning on join | PORT (was missing) | `src/listener.rs`, `src/apply.rs` |
| C1 storage failure | PORT: core write/read failure tests; real FS partial-temp bug fixed | `storage/robustness.rs`, `src/fsx.rs`, selftest `storage_write_failure` |
| C2 corrupt files | PORT: 15 garbage patterns x 7 kinds, never panic, never overwritten | `storage/robustness.rs` |
| C3 HTTP failure matrix against a stub | PORT: test-only host map in the HTTP driver (`src/http.rs` `parse_hostmap`/`mapped_port`; only active when the data folder holds the fixture file `DEBUG-HTTP-HOSTMAP-TEST-ONLY.txt`, which only `scripts/bot-test.sh` writes; it logs a TEST ONLY warning; mapped hosts are sent as plain HTTP to `127.0.0.1:<port>` only) and a loopback stub (`tools/stub/stub.py`, started and stopped by PID by the harness, `# stub: on`). Matrix per service (Mojang bulk/legacy/session, Eclipse fallbacks, MineSkin): 500, 429 with and without `Retry-After`, 404, 204, empty, truncated, wrong content type, garbage, redirect, 10 MB body, slow drip, hang (5 s timeouts), dropped connection; fallbacks used in the right order; player leaves, `/sr reload` and plugin unload mid-request; the job queue and the HTTP driver end empty. Bug found and fixed: the driver released `wasi:http` resources in the wrong order on failure paths ("resource has children" trap). Nothing is ever sent to a real service. | `net_failures.scn`, `net_midrequest.scn`, `src/http.rs` `advance`/`step` |
| C4 50 logins load | PORT: 50 bots with stored skins log in within 10 s (all joined, mean connect 25 ms), 50 `LOGIN-APPLY` lines, queue empty. The plugin measures itself (`skinsdebug jobs`): slowest repeating-task tick 346-482 us, slowest event handler 393 us (limit asserted: 50 000 us), 0 ticks over its own 3 ms cap. | `load_50_logins.scn`, `src/tick.rs` `HandlerTimer` |
| C5 reload/restart | PORT (spec04 §1.2): live after `/sr reload`: `commands.skinChangeCooldown`, `advanced.noConnections`; NOT live (change nothing until a restart): `commands.disableSkinCommand`, `api.fetchRecommendedSkins`. The other restart-only keys (`disable{GUI,Skull}Command`, `server.proxyMode.*`) go through the same start-time path (`src/commands.rs` `register`, `src/proxy.rs` `init`). A real server restart on the same data folder keeps skins, history, favourites and the stored cooldown, and applies the not-live keys. | `reload_restart.scn` + `.phase2` |
| C6 unwrap/index/`as` review | PORT: clippy denies unwrap/expect/panic/indexing in non-test code (both clippy runs clean). All `as` casts reviewed: 5 remain, each commented as lossless or range-checked (`config/mod.rs` f64 -> i32 after a range check, two `i32 -> i64` widenings in `const fn` in `storage/cache_storage.rs` and `storage/skin_storage.rs`); the others were replaced by `try_from`. | clippy, `grep ' as '` |
| D1 plugin API over IPC | PORT (D11), bot-verified | `docs/API.md`, `api_ipc.scn` (16 assertions) |
| D2 proxy mode (D12) | PORT for `ENABLED` and the deprecated marker files; **AUTO detection is N/A**. Receiving: `PlayerCustomPayloadEvent` (fired for every serverbound custom payload, `pumpkin-core/src/net/java/mod.rs:1227`; 0.3.0 `:1229`), sending: `JavaPlayer.send-custom-payload`. Ported: `skinUpdateV2/V3` (+ ack), `giveSkull`, `openGUI` (gzip + modified UTF-8) and the `guiActionList` answer, no `/skin` commands and no login listener in proxy mode, `/sr status` reports the mode, all banner and warning lines verbatim (spec05 §2.5). Velocity forwarding itself already works (`proxy/velocity.rs:92`). **N/A proof for `AUTO`:** Java asks the platform (`determineProxy()`, spec05 §2.5); no v0.1 or v0.2 WIT interface exposes the host's proxy setting (`grep -i 'proxy\|velocity\|bungee'` over `pumpkin-plugin-wit/v0.1/*.wit` and `v0.2/*.wit` finds only unrelated `velocity` vectors) and the plugin may read only its own data folder (permissions `fs.read.data`), so `pumpkin.toml` cannot be read. `AUTO` therefore means standalone unless `enableProxyMode.txt` exists (Java warning logged); behind a proxy set `server.proxyMode.detection: ENABLED`. Misconfiguration (proxy API on with a FILE storage) logs the Java warning. | `src/proxy.rs`, `crates/skins-core/src/proxy.rs`, `proxy_mode.scn`, `proxy_marker_file.scn`, `proxy_off.scn` |
| Update check (`Message::Outdated`) | PORT as in Java (spec09 §1.8, §2.6): since 1.1.2 the Pumpkin Marketplace's `GET https://market.pumpkinmc.org/api/v1/rest/check-update?plugin_name=PumpkinSkins&current_version=<v>&api_version=0.2.0` (Java asks GitHub `releases/latest`; this port was GitHub-based up to 1.1.1) at start and every 60..240 min; the marketplace's `update_available` decides, with one rule of our own: an update is only reported when its `latest_version` is newer than the running version by `is_version_newer` (so a marketplace that lags behind a local build does not nag), and a `false` is never overridden (the server also knows which versions this API can load); 404 (unknown plugin), 400, other statuses, empty/malformed bodies, missing fields and a failed or over-size (`response too large`, 2 MiB) request give the warning `Failed to get update info from market.pumpkinmc.org`; same banners, `noautoupdate.txt`/`noupdate.txt`, `advanced.noConnections` prints the "network disabled" banner; players with the `/sr` permission (`Perm::Sr`) get `OUTDATED` on join. There is no downloader (a WASM plugin cannot replace itself). The selftest `update_check_decision` runs the request and the decision on canned answers (the real endpoint is never contacted by a test). | `src/update.rs`, `crates/skins-core/src/update.rs`, `update_check.scn`, `update_check_none.scn`, `update_check_lagging.scn`, `update_check_fail.scn`, `update_check_noautoupdate.scn`, `update_check_off.scn` |
| bStats | N/A (no Pumpkin service) | |
| MySQL/PostgreSQL | DEFERRED (D6) | |
| E3 migration of a real SkinsRestorer folder | PORT: byte-identical load/save of all formats | `storage/robustness.rs` |

## Bedrock players on Pumpkin (D15)

SkinsRestorer's Floodgate rule (a Bedrock player only gets an explicitly stored skin) exists
because on a Java server Geyser/Floodgate bring the Bedrock player's own skin to Java viewers.
Pumpkin has no Geyser; what it does instead (`.reference/pumpkin-master`, commit `f8a6960`; all
paths under `crates/`; the host calls rechecked on `0.3.0+26.4-26.70`, `.reference/pumpkin-0.3`).
**Derived from source only, no Bedrock client was available.**

| Fact | Source |
|------|--------|
| A connection is `ClientPlatform::Java`, `::Bedrock` or `::SimulatedPlayer`. v0.1 `as_java()` / `as_bedrock()` test the first two; simulated players answer none to both. | `pumpkin-core/src/net/mod.rs:146`, `pumpkin-wasm-host-v0_1/src/player.rs:2797-2818`; v0.2: `pumpkin-wasm-host/src/player.rs:2880-2889` |
| The Bedrock login builds the profile with **no properties**; uuid = v3 MD5 of `pocket-auth-1-xuid:<xuid>` (stable per Xbox account); name = gamertag with `bedrock.username_prefix` (default empty, so it can equal a Java name) and spaces maybe replaced. With Bedrock `online_mode = false` the name comes from an unverified token. | `pumpkin-core/src/net/bedrock/login/login.rs:14, 41-98`, `pumpkin-auth/src/jwt/mod.rs:488-533`, `pumpkin-config/src/networking/bedrock.rs:194-201` |
| Bedrock players fire the same `async-player-pre-login-event` (name, uuid, address only) and `player-login-event`. | `login.rs:255-263`, `pumpkin-core/src/server/mod.rs:825` |
| The skin the Bedrock client sends (`ClientData.skin_data` etc.) is parsed and used nowhere. | `pumpkin-protocol/src/bedrock/server/login.rs:174-240`; no reader in `pumpkin-core` |
| Java viewers get the profile's `textures` in the player-info ADD (none for Bedrock: Steve/Alex). | `pumpkin-core/src/world/mod.rs:3953-3978` |
| Bedrock viewers get `player.bedrock_skin`: converted **once** from the `textures` URL (PNG download) in a task spawned by `Server::add_player` *before* `player-login-event` fires (a plugin's login-time `set_skin` races it); otherwise a white placeholder. Nothing updates it later; there is no Bedrock skin packet in the v0.1 `clientbound-packet` variant besides `c-player-list`, nor in v0.2's `bedrock-packets.wit`. | `pumpkin-core/src/server/mod.rs:792-801`, `entity/player.rs:839-879, 951-958, 1374-1391`, `pumpkin-protocol/src/bedrock/client/player_list.rs:118-143` |
| `set_skin` only replaces the profile property. | `pumpkin-wasm-host-v0_1/src/player.rs:2556-2570`; v0.2: `pumpkin-wasm-host/src/player.rs:2648-2662` |
| Cross-world teleport sends a Bedrock client `CChangeDimension` with the dimension id of the target (overworld to the overworld-type limbo: 0 to 0). | `pumpkin-core/src/entity/player.rs:5205-5227` |
| `transfer` sends the Bedrock transfer packet too. | `entity/player.rs:5470-5495` |
| Bedrock inventory actions (`handle_item_stack_request`) fire no `InventoryClickEvent` and do not check `allow_grab_items`/`allow_put_items` (only the Java click path does). | `pumpkin-core/src/net/bedrock/play/item_stack_request.rs`, `pumpkin-inventory/src/screen_handler.rs:866, 1515-1521`, `pumpkin-core/src/entity/player.rs:7465` |
| Player heads: no Bedrock translation of the `profile` component exists. | no match in `pumpkin-protocol/src/bedrock`, `pumpkin-core/src/net/bedrock` |

Consequences: a `textures` skin set on a Bedrock player is exactly what **Java viewers** see of
them (otherwise Steve/Alex); **Bedrock viewers and the player** see the white placeholder (or the
race winner) whatever the plugin does; a **Bedrock viewer** sees a Java player with the skin the
profile had when that player joined (their Mojang skin; a stored skin only if the login-time
`set_skin` won the race), never later changes. A Mojang lookup by a Bedrock name finds an
unrelated Java account. Storage is keyed by uuid, which is stable for a Bedrock player.

Matrix (J = Java viewers, B = Bedrock viewers and the player):

| Case | Plugin does | J sees | B sees |
|------|-------------|--------|--------|
| Join, stored skin | `set_skin` at the login event | stored skin from the join on | placeholder |
| Join, no stored skin, default skins on | default skin resolved (may need HTTP) and set | at once if resolved before login, else from the next tab entry (rejoin, world change) | placeholder |
| Join, no stored skin, default skins off | nothing, no lookup, no offline-mode warning | Steve/Alex | placeholder |
| `/skin set` by the Bedrock player, or on them by an admin | stored and `set_skin`; no transfer, no round trip, no dismount | from the next tab entry | placeholder |
| `/skin clear` (self / by an admin) | stored skin removed; resolution again with the Bedrock rule (default skin or empty) | from the next tab entry | placeholder |
| `/skins` menu | refused with an error line (would neither react nor stay locked) | - | - |
| `/skull` by a Bedrock player | head with the `profile` component given | textured head | plain head (no translation) |
| Java player's skin changed, Bedrock viewer | round trip as usual | new skin | skin from the Java player's join |
| Proxy backend mode | Bedrock players join the backend's own Bedrock listener, the proxy never sees them; the backend registers no login listener there, so they get no skin | Steve/Alex | placeholder |

Not done, open: refreshing Java viewers of a Bedrock player with the world round trip (needs a test
with a real Bedrock client: two overworld-to-overworld `CChangeDimension` loads); a Bedrock form
(`bedrock-player.open-form`) in place of the chest menu; pushing skins to Bedrock viewers through
`c-player-list` (needs a PNG decoder and the Bedrock geometry, a new dependency); upstream, a
Pumpkin change that rebuilds `bedrock_skin` when the profile changes would fix Bedrock viewers for
every plugin.

### Java-world assumptions sweep (D15)

| Item | Verdict on Pumpkin |
|------|--------------------|
| `hasOnlineProperties` taken from `server.is-online-mode` | **wrong behind Pumpkin's Velocity/BungeeCord forwarding** (players with Mojang skins counted as offline: default skins over their skins with `applyForPremium`, Mojang lookups on every join, the cracked-launcher warning for everybody). Fixed: profile `textures`, D15 (6). |
| Bedrock test `as_java().is_none()` | wrong for simulated players; fixed (`as_bedrock()`). |
| Floodgate rule only on the login path | the commands/IPC resolve looked Bedrock names up at Mojang; fixed (D15 (2)). |
| Legacy player migration by name | kept; names that are not plain file names (possible for Bedrock offline-mode names) are not looked up. |
| Dismount before the apply (`SpigotPassengerUtil`) | kept: on Pumpkin it protects the cross-world round trip (riding across worlds is unverified); skipped when there is no round trip. |
| Offline-mode warning (TLauncher/SKLauncher) | kept for Java clients: those launchers replace skins on the client, whatever the server. Never for Bedrock players. |
| User agent `PumpkinSkins/<v> (PUMPKIN)`, update check against the Pumpkin Marketplace (since 1.1.2), `platform` placeholder `Pumpkin Server` | already Pumpkin-specific. |
| Sound names in Bukkit enum style (`server.sound`) | kept: config compatibility, converted to keys. |
| Proxy backend mode | kept (owner decision); Bedrock players bypass the proxy, see the matrix. |

## Dependencies (rule R10)

Beyond the plan's list one pure-Rust crate was added: `miniz_oxide 0.8` (`default-features = false`,
`with-alloc`; depends only on `adler2`; MIT/Zlib/Apache-2.0, GPL-3.0 compatible) in `crates/skins-core`,
used only to inflate the gzip-compressed `openGUI` message of a SkinsRestorer proxy
(`crates/skins-core/src/proxy.rs`). It builds for `wasm32-wasip3` (the plugin build; `wasm32-wasip2` up to 1.0.2). The inflated size is
capped at 1 MiB, the CRC and length trailer are checked.
