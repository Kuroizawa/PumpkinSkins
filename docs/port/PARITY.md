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
| D12 | **Proxy mode (backend).** A backend behind a proxy running the Java SkinsRestorer talks over `sr:messagechannel` (spec05 §4, spec09 §4). **PORT (step 06 D2)** with one platform limit: see the D2 row of the step 06 table (AUTO detection cannot ask the host). |
| D13 | **Metrics / update check / dump.** bStats: N/A (no Pumpkin service). Update check (**PORT, step 06**), `/sr dump` (bytebin upload) and `/sr status` (service checker): PORT over D7. |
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
- ~~Default of `pumpkin.selfRefresh`~~ decided by the owner: `TRANSFER` (see "Config keys on Pumpkin").

## Config keys on Pumpkin (step 03, plan D4)

Every key is parsed and written back unchanged (config parity). Keys that name a Bukkit/Paper mechanism get the meaning below.

| Key | Pumpkin meaning |
|---|---|
| `advanced.teleportRefresh` | **no-op.** The refresh is always the world round trip (others) plus `pumpkin.selfRefresh` (self); no teleport-based variant exists. Logged once at debug level when `true`. |
| `server.dismountPlayerOnSkinUpdate`, `server.remountPlayerOnSkinUpdate`, `server.dismountPassengersOnSkinUpdate` | **kept (step 06 A2).** WIT v0.1 does have `entity.get_vehicle` / `remove_passenger` / `add_passenger` / `get_passengers`; apply dismounts, remounts later (bounded wait while a trip is live). |
| `server.resourcePackFix` | **no-op.** The Paper resource-pack race it works around does not exist; a TRANSFER reconnect re-sends the pack like any join. |
| `server.sound.enabled`, `server.sound.value` | **kept.** The Bukkit sound name (`ENTITY_PLAYER_TELEPORT, 0.7`) is mapped to a namespaced key (`minecraft:entity.player.teleport`) and played with `play_custom_sound`. |
| `advanced.enablePaperJoinListener` | **no-op.** The login hook is always `AsyncPlayerPreLoginEvent` + `PlayerLoginEvent`. |
| `advanced.disableOnJoinSkins` | **kept** (no skin resolution at login). |
| `advanced.noConnections` | **kept** (every HTTP request is refused with the same error as in Java). |
| `advanced.playerHeadChatObjects` | **no-op** until step 06 decides on chat objects. |
| `login.noSkinIfLoginCanceled` | **kept (step 06 A1).** The pre-login event is non-blocking and sees the final `cancelled` flag; the login event re-checks. |
| `login.alwaysApplyPremium`, `login.offlineModeWarning.*` | **kept**; online mode comes from `server.is-online-mode`. |
| `server.proxyMode.detection`, `server.proxyMode.api` | **kept (step 06 D2).** `ENABLED`/`DISABLED` exact; `AUTO` = the deprecated marker files, else standalone (the host's own proxy setting cannot be read, see the D2 row below). Decided at start, never by `/sr reload`. |
| `api.*`, `storage.*`, `database.*`, `messages.*`, `commands.*`, `gui.*` | **kept** with the Java meaning (database types other than FILE are step 07 / N/A). |
| `pumpkin.selfRefresh` (`TRANSFER`/`NOTICE`), `pumpkin.transferHost`, `pumpkin.transferPort`, `pumpkin.limboWorld` | **new, Pumpkin only.** Default `selfRefresh` is **`TRANSFER`** (owner decision). Host: `pumpkin.transferHost`, else the address the client connected with (`JavaPlayer.get-server-address`, handshake address, `src/apply.rs` `transfer`, `skins_core::refresh::transfer_host`); port: `pumpkin.transferPort` (default 25565) because the handshake port is not exposed to plugins (`pumpkin-core/src/net/java/handshake.rs:15` stores only the address). No usable host: that player gets `NOTICE`, one warning per run names the keys. A player transferred in the last 60 s, and Bedrock players, are never transferred (`NOTICE` / nothing). Existing `config.yml` files keep the value they hold. Needs `accepts_transfers = true` (Pumpkin default). |

## Step 06: hardening, final status

| Item | Status | Proof |
|---|---|---|
| A1 login gate (`disableOnJoinSkins`, `noSkinIfLoginCanceled`) | PORT | `src/listener.rs` `login_gate`; Pumpkin `dispatch_event` runs non-blocking handlers after blocking ones |
| A2 dismount/remount | PORT | `src/apply.rs` `dismount`/`remount` (SpigotPassengerUtil) |
| A3 limbo world must not persist | **N/A in part**: no per-world no-save switch, no FS access outside the data folder (permissions are only `fs.read.data`/`fs.write.data`); about 300 KB of region/entities files remain once the world was visited. Mitigation: ownership marker (`PumpkinSkins:limbo` custom data), a foreign world of the same name is refused, the world is unloaded on stop/unload. | `src/worlds.rs` |
| A4 Bedrock | ADAPT: pre-login has no platform flag (Bedrock UUID is the Microsoft id); detected at the login event (`as_java()` is none), lookup jobs cancelled, stored skin only (Floodgate rule). Window close for Bedrock is impossible: the bedrock `clientbound-packet` variant has no container-close. | `src/listener.rs` |
| A5 plugin API v0.2 (research only, no migration) | Pinned crate and running server use v0.1; v0.2 is host feature `plugin-v0_2` (opt in), `run/pumpkin` is built without it. v0.2 turns 28 functions we use into `async func` (permission checks, teleport, open-gui, transfer, add-effect, packets, world create/unload, passengers, gui/inventory/item-stack setters, ...), and `on-load`, `on-unload`, `handle-event`, IPC send become async. It adds `player.close-inventory` / `has-open-inventory`. Migration needs the guest rewritten for async; the GUI close behaviour is unchanged. | `.reference/pumpkin-master` wit v0.1 vs v0.2 |
| A6 `/sr dump` platform data | ADAPT: `pumpkin_version` and (with `sys.info.os`) OS name/version; no plugin-list API, so only this plugin is listed. Commit/branch/build time from `build.rs`. | `src/commands.rs` |
| A7 GUI page cost | measured: 36 heads, one pass about 0.4 ms, two passes with layout under 1 ms (`gui_page_5000`) | `src/selftest.rs` |
| Offline-mode warning on join | PORT (was missing) | `src/listener.rs`, `src/apply.rs` |
| C1 storage failure | PORT: core write/read failure tests; real FS partial-temp bug fixed | `storage/robustness.rs`, `src/fsx.rs`, selftest `storage_write_failure` |
| C2 corrupt files | PORT: 15 garbage patterns x 7 kinds, never panic, never overwritten | `storage/robustness.rs` |
| C3 HTTP failure matrix against a stub | PORT: test-only host map in the HTTP driver (`src/http.rs` `parse_hostmap`/`mapped_port`; only active when the data folder holds the fixture file `DEBUG-HTTP-HOSTMAP-TEST-ONLY.txt`, which only `scripts/bot-test.sh` writes; it logs a TEST ONLY warning; mapped hosts are sent as plain HTTP to `127.0.0.1:<port>` only) and a loopback stub (`tools/stub/stub.py`, started and stopped by PID by the harness, `# stub: on`). Matrix per service (Mojang bulk/legacy/session, Eclipse fallbacks, MineSkin): 500, 429 with and without `Retry-After`, 404, 204, empty, truncated, wrong content type, garbage, redirect, 10 MB body, slow drip, hang (5 s timeouts), dropped connection; fallbacks used in the right order; player leaves, `/sr reload` and plugin unload mid-request; the job queue and the HTTP driver end empty. Bug found and fixed: the driver released `wasi:http` resources in the wrong order on failure paths ("resource has children" trap). Nothing is ever sent to a real service. | `net_failures.scn`, `net_midrequest.scn`, `src/http.rs` `advance`/`step` |
| C4 50 logins load | PORT: 50 bots with stored skins log in within 10 s (all joined, mean connect 25 ms), 50 `LOGIN-APPLY` lines, queue empty. The plugin measures itself (`skinsdebug jobs`): slowest repeating-task tick 346-482 us, slowest event handler 393 us (limit asserted: 50 000 us), 0 ticks over its own 3 ms cap. | `load_50_logins.scn`, `src/tick.rs` `HandlerTimer` |
| C5 reload/restart | PORT (spec04 §1.2): live after `/sr reload`: `commands.skinChangeCooldown`, `advanced.noConnections`; NOT live (change nothing until a restart): `commands.disableSkinCommand`, `api.fetchRecommendedSkins`. The other restart-only keys (`disable{GUI,Skull}Command`, `server.proxyMode.*`) go through the same start-time path (`src/commands.rs` `register`, `src/proxy.rs` `init`). A real server restart on the same data folder keeps skins, history, favourites and the stored cooldown, and applies the not-live keys. | `reload_restart.scn` + `.phase2` |
| C6 unwrap/index/`as` review | PORT: clippy denies unwrap/expect/panic/indexing in non-test code (both clippy runs clean). All `as` casts reviewed: 5 remain, each commented as lossless or range-checked (`config/mod.rs` f64 -> i32 after a range check, two `i32 -> i64` widenings in `const fn` in `storage/cache_storage.rs` and `storage/skin_storage.rs`); the others were replaced by `try_from`. | clippy, `grep ' as '` |
| D1 plugin API over IPC | PORT (D11), bot-verified | `docs/API.md`, `api_ipc.scn` (16 assertions) |
| D2 proxy mode (D12) | PORT for `ENABLED` and the deprecated marker files; **AUTO detection is N/A**. Receiving: `PlayerCustomPayloadEvent` (fired for every serverbound custom payload, `pumpkin-core/src/net/java/mod.rs:1227`), sending: `JavaPlayer.send-custom-payload`. Ported: `skinUpdateV2/V3` (+ ack), `giveSkull`, `openGUI` (gzip + modified UTF-8) and the `guiActionList` answer, no `/skin` commands and no login listener in proxy mode, `/sr status` and `/sr dump` report the mode, all banner and warning lines verbatim (spec05 §2.5). Velocity forwarding itself already works (`proxy/velocity.rs:92`). **N/A proof for `AUTO`:** Java asks the platform (`determineProxy()`, spec05 §2.5); no v0.1 WIT interface exposes the host's proxy setting (`grep -i 'proxy\|velocity\|bungee'` over `pumpkin-plugin-wit/v0.1/*.wit` finds only unrelated `velocity` vectors) and the plugin may read only its own data folder (permissions `fs.read.data`), so `pumpkin.toml` cannot be read. `AUTO` therefore means standalone unless `enableProxyMode.txt` exists (Java warning logged); behind a proxy set `server.proxyMode.detection: ENABLED`. Misconfiguration (proxy API on with a FILE storage) logs the Java warning. | `src/proxy.rs`, `crates/skins-core/src/proxy.rs`, `proxy_mode.scn`, `proxy_marker_file.scn`, `proxy_off.scn` |
| Update check (`Message::Outdated`) | PORT as in Java (spec09 §1.8, §2.6): GitHub `releases/latest` of `SkinsRestorer/SkinsRestorer` at start and every 60..240 min, same banners, `noautoupdate.txt`/`noupdate.txt`, `advanced.noConnections` prints the "network disabled" banner; players with the `/sr` permission (`Perm::Sr`) get `OUTDATED` on join. There is no downloader (a WASM plugin cannot replace itself). The network selftest `update_check_release` SKIPs on a transport failure. | `src/update.rs`, `crates/skins-core/src/update.rs`, `update_check.scn`, `update_check_off.scn` |
| bStats | N/A (no Pumpkin service) | |
| MySQL/PostgreSQL | DEFERRED (D6) | |
| E3 migration of a real SkinsRestorer folder | PORT: byte-identical load/save of all formats | `storage/robustness.rs` |

## Dependencies (rule R10)

Beyond the plan's list one pure-Rust crate was added: `miniz_oxide 0.8` (`default-features = false`,
`with-alloc`; depends only on `adler2`; MIT/Zlib/Apache-2.0, GPL-3.0 compatible) in `crates/skins-core`,
used only to inflate the gzip-compressed `openGUI` message of a SkinsRestorer proxy
(`crates/skins-core/src/proxy.rs`). It builds for `wasm32-wasip2` (the plugin build). The inflated size is
capped at 1 MiB, the CRC and length trailer are checked.
