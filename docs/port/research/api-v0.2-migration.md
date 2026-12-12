# Plugin API v0.2 migration: research (plan 07, phase 0)

Sources (read-only): `.reference/pumpkin-0.3` = tag `0.3.0+26.4-26.70` (commit `6f6321a`), the API
crate `crates/pumpkin-plugin-api` and WIT `crates/pumpkin-plugin-wit/v0.2/`; the old references
`.reference/pumpkin` (tag `0.2.2+26.3-26.60`, WIT v0.1) and `.reference/pumpkin-master` (`f8a6960`)
stay for comparison. Server binary: GitHub release `0.3.0+26.4-26.70`, asset `pumpkin-X64-Linux`
(sha256 `2faa9a85…751739`, checked against the release's `checksums.sha256`), kept as
`run/pumpkin-0.3`. Paths below are relative to `.reference/pumpkin-0.3/crates/` unless they start
with `src/`.

Labels: **[RUN]** observed on the 0.3.0 binary, **[SRC]** read in the source, **[BUILD]** observed
while compiling.

## 1. Build facts

| Topic | v0.1 (1.0.2) | v0.2 (1.1.0) | Source |
|---|---|---|---|
| API crate | `pumpkin-plugin-api` (v0.1) at tag `0.2.2+26.3-26.60` | same crate name, now v0.2, tag `0.3.0+26.4-26.70`; WIT package `pumpkin:plugin@0.2.0` | `pumpkin-plugin-api/src/lib.rs:1`, `pumpkin-plugin-wit/v0.2/plugin.wit:5` |
| Host accepts | 0.1.x | **only 0.2.x**; a 0.1 component fails with `ERROR Failed to load plugin from "./plugins/pumpkin_skins.wasm": Wasm plugin initialization error: Plugin is built against an unsupported version of the API: 0.1.0` and the server runs on without it [RUN] | `pumpkin-wasm-host/src/runtime.rs:331-345` |
| WASI on the host | p2 + p3 | **p3 only** (`417e282` removed `wasmtime_wasi::p2` and `wasmtime_wasi_http::p2`); wasmtime 51, WASI packages `@0.3.0` | `pumpkin-wasm-host/src/runtime.rs:372-378`; wit of `wasmtime-wasi-http 51.0.1` (`src/p3/wit/deps/http.wit:1`) |
| Target triple | `wasm32-wasip2` | **`wasm32-wasip3`** (a wasip2 build imports `wasi:*@0.2`, which nothing links any more). Upstream builds its own fixture for this target | `pumpkin-plugin-api/tests/component.rs:3-4,62`, `.github/workflows/rust.yml:164` |
| Toolchain | stable 1.99 | the stable channel has no prebuilt `wasm32-wasip3` std before **1.100** (`rustup target add wasm32-wasip3` on 1.99.1: "no prebuilt artifacts"); 1.100.1 has it. The repo pins `rust-toolchain.toml` to `1.100.1` with the target | [BUILD] |
| std on wasip3 | — | std's imports are all `wasi:*@0.3.0` (cli, clocks, filesystem, random), matching the host: `std::fs`, `Instant`, `SystemTime` keep working | [BUILD] probe crate, import names read from the component |
| `register_plugin!` | sync trait | `Plugin::new`/`metadata` stay sync; `on_load`, `on_unload`, `handle_ipc_message` are `async fn` (`async_fn_in_trait`, futures need not be `Send`) | `pumpkin-plugin-api/src/lib.rs:118-170` |
| Permissions (metadata) | `http.outbound`, `fs.read.data`, `fs.write.data` | same constants and meaning | `pumpkin-plugin-api/src/permissions.rs`, `pumpkin-wasm-host/src/runtime.rs:470-515` |
| Data folder | preopen `data` | same: `context.get_data_folder()`, preopen `data` read-write with `fs.write.data` | `pumpkin-wasm-host/src/runtime.rs:497-512` |
| Outbound HTTP | `wasi:http@0.2` `outgoing-handler` (crate `wasi 0.14`), polled with pollables | **`wasi:http@0.3.0`**: `client.send: async func(request) -> result<response, error-code>`, bodies are `stream<u8>`, trailers `future<…>`. Gate: `http.outbound` (`PluginHttpHooks.allow_outbound`) | wit of `wasmtime-wasi-http 51.0.1` `http.wit:454-459`, `pumpkin-wasm-host/src/state.rs:249-262` |
| HTTP bindings | `wasi = 0.14` | The ready-made `wasip3` crate does not fit: `0.10`/`0.11` are `wasi-0.3.2` (host has `0.3.0`), `0.9.0+wasi-0.3.0` uses wit-bindgen **0.62**, and a second wit-bindgen in the component brings a second async runtime (spawn and the task executor must be the same version, `wit-bindgen 0.64.1 src/rt/async_support/spawn.rs:117-121`). So the plugin generates `wasi:http@0.3.0` itself with the API's own `wit-bindgen 0.64.1`, from the WIT shipped in `wasmtime-wasi-http 51.0.1` (Apache-2.0 WITH LLVM-exception, compatible with GPL-3.0), vendored under `wit/` | crates.io versions; wit-bindgen source |
| Timeouts | request options + own deadline | request options are honoured by the default sender (connect, first byte) [SRC `wasmtime-wasi-http 51.0.1 src/p3/…/default_send_request.rs:54-158`]; the own deadline stays | |
| Redirects / size | not followed / 2 MiB cap | the same (the default sender is plain hyper, no redirect following); the cap is ours | |

## 2. Concurrency, re-entrancy and blocking (the edge cases of the plan)

| Case | Finding | Source |
|---|---|---|
| One permit for all plugins | Still there. Every root guest call (event, command, task, IPC, load/unload) takes the single `RootAdmission` semaphore shared by all wasm plugins and **holds it until the export returns its value, awaits included**. A handler that awaits a slow host call or a network request therefore still stalls every plugin call on the server. Rule R3 keeps holding: no network wait inside a handler. | `pumpkin-plugin-runtime/src/chain.rs:17-105` (`Semaphore::new(1)`), `executor.rs:695-740` (`acquire_root` per `call_guest`), `executor.rs:282-305` (guard dropped after the call), `pumpkin-wasm-host/src/lib.rs:127` (one policy for all plugins) |
| Re-entrancy | Calls made by our own handler chain inherit the admission (`inherited_context`), so nested dispatch into our own handlers works as on v0.1, depth limit 64. | `chain.rs:12,124-138`, `policy.rs:34-37` |
| Overlap inside the plugin | "A suspended callback may overlap another invocation in the same component": while a guest call is suspended at an `.await`, the host may run another export of the same instance that belongs to the same chain (re-entry), and futures spawned earlier (below) are polled. So **no `Mutex`/`RefCell` guard may live across an `.await`** (plan: "Await while locked"). | `pumpkin-plugin-api/src/lib.rs:12-14`, `events.rs:160-168`, `scheduler.rs:137-140` |
| Events | Blocking handlers run in order and are awaited; non-blocking ones are awaited too (`join_all`) — the firing task waits for both, as on v0.1. A notification's `set` now fails with `EventAccessError` instead of being ignored. | `pumpkin-core/src/plugin/mod.rs:2280-2320`, `pumpkin-plugin-api/src/events.rs:16-20` |
| Event handles | The event is a borrowed resource valid for the whole callback including awaits; `EventRef::get()` rebuilds the record (and its resource handles) on every call, so read it once. | `pumpkin-plugin-api/src/events.rs:1-12,96-110` |
| Scheduled task | `run_task` spawns `call_guest` (not awaited by the tick). The `Server` resource is deleted right after `handle-task` returns its value. A spawned future must not keep or use it. | `pumpkin-wasm-host/src/scheduler.rs:222-252` |
| Work after returning | wit-bindgen's `spawn_local` (feature `async-spawn`) runs a future inside the component-model task of the export that spawned it, after the export returned its value: "this can be used to express execution-after-returning". The host's admission is dropped at that return (`call_concurrent` resolves on `task.return`), so such a future does **not** hold the permit. It must stay away from Pumpkin resources (they are gone) and only do `wasi:http` I/O and in-memory bookkeeping. | `wit-bindgen 0.64.1 src/rt/async_support/spawn.rs:107-154`, `pumpkin-plugin-runtime/src/executor.rs:366-383` |
| Unload | `on_unload` is a guest call like any other; the store's final shutdown drains live wasmtime tasks (`poll_no_interesting_tasks`), so a spawned future that never finishes would hang the stop. Every spawned HTTP future therefore has its own deadline and is cancelled on unload. | `executor.rs:1140-1147,1185-1191` |
| Trap | A guest panic or any host error still poisons the store for good ("Wasm plugin store failed during a guest call"). R1 stays. | `executor.rs:695-702` |
| Thread-locals | On `wasm32-wasip3` a `thread_local!` value does **not** survive from one export call to the next: every async export runs in its own component-model task context, and std's thread-locals follow that context. Found by running: a request id stored by one tick was missing in the next (`next_id=1 slots=0` on every call). Plugin state therefore lives in `static`s (`Mutex`), never in `thread_local!`. Values that are not `Send` (wit-bindgen's `JoinHandle`) are not stored; a `futures::future::AbortHandle` (`Send`) is kept instead. | smoke run of phase 2 (probe log), `src/http.rs` |

Decision for `src/http.rs` (phase 1): `start` builds the request and `spawn_local`s one future
per request that does `client::send`, reads the body stream up to the 2 MiB cap and stores the
result in a static table (not a `thread_local!`, see Thread-locals above); `poll` (from the tick, as before) only looks at that table.
The job machine of `src/jobs.rs` stays: it is the part that turns lookups into skin applies, and it
still must not wait inside a handler. What async removes is the hand-written request state
machine of `http.rs` (the `Sending`/`Waiting`/`Reading` phases, pollables and the per-tick read
budget): the background future does that work outside the permit.

## 3. Host functions the plugin uses

Generated from both WIT trees (`scripts`-free: a scratch script listed every v0.1 function name
that `src/` calls and looked it up in v0.2), then curated by hand to the resources the plugin
really calls. "async" = now `async func`, the call site gets an `.await`.

| Function (resource) | v0.2 | Where (v0.2 WIT) | Plugin use |
|---|---|---|---|
| `context.register-event` (via `register_event_handler`) | same, sync; returns the id, no `Result` | `context.wit:39` | listener, gui, proxy |
| `context.register-command` | **async** | `context.wit:49` | commands, debugcmd |
| `context.register-permission` | same | `context.wit:55` | commands |
| `context.get-data-folder`, `get-server` | same | `context.wit:67,70` | boot |
| `scheduler.schedule-repeating-task` | same (sync), the closure returns a future | `scheduler.wit:18`, API `scheduler.rs:146` | tick |
| `scheduler.cancel-task` | same | `scheduler.wit:23` | tick |
| `server.get-all-players`, `get-player-by-uuid`, `get-player-by-name`, `get-all-worlds`, `get-world-by-name`, `has-world`, `is-online-mode`, `get-sys-info` | same | `server.wit:175-260` | everywhere |
| `server.create-world` | **async** | `server.wit:222` | worlds |
| `server.unload-world` | **async** | `server.wit:230` | worlds |
| `player.get-id`, `get-name`, `get-world`, `get-position`, `get-yaw`, `get-pitch`, `get-health`, `get-locale`, `get-skin`, `set-skin`, `as-java`, `as-bedrock`, `as-entity`, `get-active-effects`, `get-experience-*`, `send-system-message`, `play-custom-sound`, `get-inventory-item` | same | `player.wit:843-1378` | apply, msg, gui, listener |
| `player.has-permission` | **async** | `player.wit:881` | commands, gui, update |
| `player.teleport` | **async** | `player.wit:1039` | apply (round trip, rescue) |
| `player.open-gui` | **async** | `player.wit:1046` | gui |
| `player.transfer` | **async**, now returns `bool` (packet queued) | `player.wit:1064` | apply |
| `player.add-effect` | **async** | `player.wit:1069` | apply (resend after the trip) |
| `player.set-inventory-item` | **async** | `player.wit:1164` | skull give |
| `java-player.get-server-address` | same | `player.wit:1488` | apply (transfer host) |
| `java-player.send-packet` | **async** | `player.wit:1494` | apply (hygiene, XP), gui (close) |
| `java-player.send-custom-payload` | **async** | `player.wit:1503` | proxy |
| `entity.get-vehicle`, `get-passengers`, `get-uuid`, `get-world` | same | `world.wit:408-491` | apply (dismount) |
| `entity.add-passenger`, `remove-passenger` | **async** | `world.wit:492-493` | apply (dismount/remount) |
| `world.get-name`, `get-dimension`, `get-entities`, `get-spawn-location`, `set-chunk-generator` | same | `world.wit:1018-1172` | apply, worlds |
| `world.has-custom-data` | same (sync on world) | `world.wit:1181` | worlds |
| world `set_string` (`PersistentDataHolder`) | **async** (all typed helpers) | API `persistent_data.rs:118-240` | worlds |
| `resolve-block-state` | same | `world.wit:1258` | worlds |
| `chunk-buffer.fill-biome`, `fill-cuboid`; generator trait | generator methods are **async** and take `ChunkBuffer` by value | API `worldgen.rs:47-58` | worlds |
| `command-sender.has-permission` | **async**, and **takes no `server` argument** any more | `command.wit:134` | commands, debugcmd |
| `command-sender.as-player`, `is-console`, `get-name`, `get-locale`, `send-message` | same | `command.wit:123-137` | commands |
| `command` / `command-node` builders, `execute`, `suggest` | same builders; `CommandHandler::handle` and `CommandSuggestionHandler::suggest` are **async** | API `commands.rs:58-90` | commands, complete |
| `consumed-args.get-value` | same | `command.wit:236` | commands |
| `gui` constructor | same | `gui.wit` | gui |
| `gui.set-item`, `set-allow-grab-items`, `set-allow-put-items` | **async** | `gui.wit:12,28,34` | gui |
| `item-stack.set-component`, `set-custom-name`, `set-lore` | **async** | `item-stack.wit:128-149` | gui, skull |
| `text-component` builders | same (chainable) | `text.wit` (file identical to v0.1) | text |
| `ipc.send-ipc-message` | **async** | `ipc.wit:9` | ipc (subscribers) |
| `uuid.parse`, `to-string` | same | `uuid.wit` | util |

Events used — all still exist, same fields: `async-player-pre-login-event` (`event.wit:1100`),
`player-login-event` (`:55`), `player-join-event` (`:35`), `player-leave-event` (`:41`),
`player-changed-world-event` (`:1134`), `inventory-click-event` (`:225`),
`inventory-close-event` (`:237`), `player-custom-payload-event` (`:141`). Handlers are
`async fn handle(&self, Server, EventRef<'_, E>)`; edits go through `event.set(…)`.

Typed packets the plugin sends: `c-remove-player-info`, `c-set-experience`, `c-close-container`
— records identical in v0.1 and v0.2 (`java-packets.wit:943,1900,2073`); the host encodes them for
the client's version.

## 4. Protocol 26.3 → 26.4 (Java 777 → 778)

| What the plugin sends | Change | Source |
|---|---|---|
| Typed packets above | none for the plugin (host-encoded) | WIT records identical |
| Head item `minecraft:profile` component (bytes built by `skins_core::commands::skull`) | none: `ProfileImpl` codec untouched between `f8a6960` and the tag (`git diff f8a6960 6f6321a -- crates/pumpkin-protocol/src/codec/data_component.rs` has no hunk in `ProfileImpl`, lines 2907-3010); the text components inside other components moved to the 26.4 NBT encoding, which the host does for us | `pumpkin-protocol/src/codec/data_component.rs:2907-3010` |
| `minecraft:enchantment_glint_override` (`[0x01]`) | none (bool) | |
| Custom payload `sr:messagechannel` | none (opaque bytes) | |
| The bot | uses Pumpkin's protocol crates at the server's commit; moves from `f8a6960` to `6f6321a` (protocol 778) | `tools/skins-bot/Cargo.toml` |

## 5. The v0.1 limits, one by one

| # | Limit on v0.1 | v0.2 | How / proof | Risk |
|---|---|---|---|---|
| 1 | Own skin needs a reconnect (`pumpkin.selfRefresh: TRANSFER`/`NOTICE`) | **Can be lifted**, not with a ready call | `player.respawn` is a death respawn (moves to the respawn point; `pumpkin-core/src/entity/player.rs:5994` → `world/mod.rs:4999-5080`), so it is no in-place refresh. Typed `c-respawn` carries the dimension as `inexpressible-host-type` (`java-packets.wit:1908-1912`), so it cannot be built. **`java-player.send-raw-packet(id, payload)`** (`player.wit:1497`, host `pumpkin-wasm-host/src/player.rs:4012-4027`, `try_enqueue_raw_packet_direct`) sends any clientbound play packet. SkinsRestorer's route can be rebuilt: tab REMOVE + ADD (with the new `textures`) to the player, a **same-dimension `Respawn`** (vanilla keeps the level and recreates the local player, which takes the new skin from its tab entry), then a teleport to the same place through the host (`player.teleport`, so the host tracks the teleport id) and the state a new local player lacks (abilities, health/food, XP, held slot, inventory, effects, attributes). Needs our own encoder for `Respawn` 778 (layout from `pumpkin-protocol` at the tag). | high: client-side behaviour; the bot proves the packets and the server state, a real client must confirm the picture. Default changes only after a scenario proves it (phase 4). |
| 2 | Other players' refresh only through the limbo-world round trip | **Partly**: a native hide/show exists but does nothing | `player.hide-player`/`show-player` only edit `hidden_players`, which nothing reads (`pumpkin-core/src/entity/player.rs:4935-4959`; `grep -rn 'hidden_players\|can_see('` finds no other use). The raw-packet route gives an alternative: to each viewer in range send tab REMOVE+ADD, `remove-entities` and a fresh spawn of the player entity (+ metadata and equipment). That needs the entity spawn layout and the viewer list; the round trip stays the proven route. | medium-high |
| 3 | A window cannot be closed from the server (stale handler) | **Lifted** | `player.close-inventory` (`player.wit:1048`) → `Player::close_handled_screen` sends `CCloseContainer` with the real sync id (Java) or `SContainerClose` (Bedrock) and resets the server-side handler (`pumpkin-core/src/entity/player.rs:7164-7197`). `has-open-inventory` (`player.wit:1050`) also exists. | low |
| 4 | `proxyMode.detection: AUTO` cannot ask the host | **Kept** | No v0.2 interface exposes the host's proxy setting: `grep -n -i 'proxy\|velocity\|bungee\|forward' pumpkin-plugin-wit/v0.2/*.wit` finds only movement `velocity` fields in `bedrock-packets.wit`; the plugin still may only read its own data folder (`runtime.rs:497-512`). | — |
| 5a | Bedrock: no menu (D15) | **Possible, not proven**: `bedrock-player.open-form(form) -> u32` (`player.wit:1574`) with `simple-form` buttons (`forms.wit`), answer in `bedrock-form-response-event { player, form-id, response-data }` (`event.wit:304`) | A form menu needs a Bedrock client to verify (the bot speaks Java only). | medium |
| 5b | Bedrock viewers never get a skin change | **Still not possible in practice** | Bedrock viewers get `player.bedrock_skin`, converted once from the texture PNG by the server at join (`pumpkin-core/src/server/mod.rs:868`); nothing exposes that conversion and `set-skin` does not redo it (`pumpkin-wasm-host/src/player.rs:2648-2662`). A plugin would have to download the PNG from `textures.minecraft.net` (a new network host) and decode it itself, then send a raw Bedrock PlayerSkin packet (`bedrock-player.send-raw-packet`, `player.wit:1571`; there is no typed variant). | high |
| 6 | Chat head component shows nothing (`advanced.playerHeadChatObjects`) | **Lifted** (phase 4, W11) | `text.wit` has no builder for it, but `text-component.from-json` (`text.wit:24`) parses vanilla's `player` object into `TextContent::PlayerSprite` (`pumpkin-util/src/text/mod.rs:2193-2200`), which the host sends to 26.1+ clients (`mod.rs:118-129`). The earlier "kept" verdict missed `from-json`. | `chat_head.scn`, `chat_head_off.scn` |
| 7a | Transfer port: the handshake port is not exposed | **Kept** for the handshake port; `server.get-port` (`server.wit:287`) gives the server's own listening port — a better default than a fixed 25565 when `transferPort` is unset | — | low |
| 7b | `schedule_delayed_task` leaked its closure | API now takes and frees the closure on run (`pumpkin-plugin-api/src/scheduler.rs:67-85`) | the plugin keeps its single task anyway (R5) | — |
| 7c | Command suggestion handlers crashed the server on 26.60 | not seen on master; kept cheap | | — |

## 6. Edge cases (plan table, decided)

| Case | Decision |
|---|---|
| Handler concurrency | Login events of two players, a command and the tick task never run *truly* at once (one permit, §2); they interleave only through re-entry and through spawned HTTP futures at `.await` points. The job table and marks stay behind `std::sync::Mutex` locked only inside closures with no `.await` and no host call. |
| Re-entrancy | Unchanged from v0.1: `set_skin` does not re-enter; `teleport` fires `PlayerChangedWorldEvent` (our handler), so no lock across it. |
| Await while locked | Forbidden; enforced by keeping every lock inside the `with_*` closures (sync closures cannot `.await`). |
| HTTP | Still a host import gated by `http.outbound`; now `wasi:http@0.3.0` through generated bindings; one spawned future per request with connect/first-byte timeouts plus the own deadline; 2 MiB cap; max concurrency 8 as before; no redirects followed. |
| Unload | Tick task cancelled first; live HTTP futures cancelled (a `futures` `AbortHandle` per request, see Thread-locals in §2) so the store can drain; players in the limbo world rescued as before (teleports are now awaited). |
| Limbo world | `create-world`/`unload-world` are async but otherwise identical; marker via `PersistentDataHolder::set_string` (async). A limbo world left by 1.0.x is not reloaded by Pumpkin across restarts, so nothing to migrate. |
| Transfer | Still available (`player.transfer`, returns whether the packet was queued) and kept as the fallback/old route. |
| IPC | `handle_ipc_message` is async; the message format (JSON, `docs/API.md`) does not change. `send-ipc-message` to subscribers is awaited. |
| Permissions | Declaration format unchanged (`permission` record, namespace `PumpkinSkins:`). |
| Old plugin file | A 1.0.x wasm on 0.3.0: one `ERROR … unsupported version of the API: 0.1.0`, the server starts without the plugin, the data folder is not touched [RUN]. |

## 7. Workaround inventory (owner's change to phase 4)

Every place where 1.0.2 does something through a workaround, from the code comments, `PARITY.md`,
`EXPERIMENTS.md`, the plans, `execute_command` uses (none: `grep -rn execute_command src/` is
empty), polling in place of events, packet tricks and the Bedrock limits. Each row is decided in
phase 4: **replace** (native route proven by a scenario becomes the only route), **kept with
proof** (file and line in the 0.3.0 source), or **needs a real client** (the bot cannot prove it).
Paths are under `.reference/pumpkin-0.3/crates/`.

| # | Workaround in 1.0.2 | Native route on v0.2 | Plan |
|---|---|---|---|
| W1 | Own skin: reconnect through `player.transfer` (`pumpkin.selfRefresh: TRANSFER`) or a notice (`NOTICE`) | **None native.** `player.respawn` is a death respawn (`pumpkin-core/src/entity/player.rs:5994`); typed `c-respawn` has an inexpressible dimension (`pumpkin-plugin-wit/v0.2/java-packets.wit:1908-1912`) and the host does not serialize it (no `CRespawn` arm in `pumpkin-wasm-host/src/generated_packets.rs:17-1140`); typed `c-player-info-update` cannot carry `textures` (its `properties` field uses the attribute `property` record, `java-packets.wit:1778-1781` and `2243-2247`) and is not serialized either (`generated_packets.rs:1140` `_ => None`). Route left: `java-player.send-raw-packet` (`player.wit:1497`) with our own encoders for PlayerInfoUpdate ADD and a same-dimension Respawn, then host calls for the rest. | **Done as an option**: `pumpkin.selfRefresh: RESPAWN` (§8). Only the ADD is hand-encoded; no Respawn is needed, the round trip already sends two (`player.rs:5240-5255`). `self_respawn.scn` (+`.bot2`) proves own REMOVE → ADD with the new value → Respawn, twice, no transfer, no notice, back at the origin. Whether the client draws it: **needs a real client**, so TRANSFER stays the default. |
| W2 | Viewers: round trip through the void limbo world | **None native.** `hide-player`/`show-player` only edit a set nothing reads (`pumpkin-core/src/entity/player.rs:4935-4959`); typed `c-player-info-update` see W1; a raw re-spawn of the player entity for each viewer would replace the server's own spawn/metadata/equipment code with hand-encoded packets (a bigger packet trick than the round trip, which lets the server send all of it). | **Kept with proof.** |
| W3 | Tab-entry hygiene: typed `CRemovePlayerInfo` to players in other worlds before the round trip | **None native**: no call removes a tab entry for one viewer (`hide-player` see W2); the typed packet is the host-encoded form (`generated_packets.rs:660-670`). | **Kept with proof.** |
| W4 | XP after the round trip: raw-built typed `CSetExperience` | **Native**: `player.set-experience-points` (`player.wit:1234`) → `Player::set_experience` resets `last_sent_xp` and resends (`pumpkin-core/src/entity/player.rs:6880-6898`); the world change itself still sends no XP (`player.rs:5290-5320`). | **Replaced** (`xp_after_trip.scn`). |
| W5 | Effects after the round trip: re-add each effect (`add_effect`) | Native already (host call); no "resend effects" call exists in WIT (`send_active_effects` is used only by the join, `pumpkin-core/src/world/mod.rs:4776`). | Kept (already native). |
| W6 | Menu close: client-side `CCloseContainer` with a guessed id; server kept a stale handler until the client's next close (`docs/port/findings/gui_stale_close.scn.txt`) | **Native**: `player.close-inventory` (`player.wit:1048`) → `close_handled_screen` (`pumpkin-core/src/entity/player.rs:7164-7197`). | **Replaced** in phase 1; the delayed close is guarded by the menu's open count; `gui_close_server.scn`. |
| W7 | Dismount before the round trip, remount after | **None native** for a riding player: a player's own cross-world teleport never dismounts (`pumpkin-core/src/entity/player.rs:8561-8591`, `5175-5230`); only a vehicle's teleport carries its passengers (`entity/mod.rs:5230-5260`). | **Kept with proof.** |
| W8 | Head items and menu heads: `profile` component as raw bytes (`set_component(Profile, bytes)`) | No typed profile setter (`item-stack.wit:39-160`: no profile/skull call); `set-component` with bytes is the API's own route. | Kept with proof. |
| W9 | Favourite glint: `set_component(EnchantmentGlintOverride, [0x01])` | **Native**: `item-stack.set-enchantment-glint-override(option<bool>)` (`item-stack.wit:96`). | **Replaced** (`gui_favourite.scn` checks the glint). |
| W10 | `proxyMode.detection: AUTO` cannot ask the host | **None**: no proxy setting in any v0.2 WIT (`grep -i 'proxy\|bungee\|forward' pumpkin-plugin-wit/v0.2/*.wit` empty apart from movement `velocity`). | **Kept with proof.** |
| W11 | Chat head objects (`advanced.playerHeadChatObjects`) degrade to nothing | `text-component.from-json` (`text.wit:24`) with `{"player":{"properties":[textures]}}` → `TextContent::PlayerSprite` (`pumpkin-util/src/text/mod.rs:2193-2200`; serialized as the `player` object for clients from 26.1, the profile name, here `player_sprite`, for older ones, `mod.rs:118-129`). The first pass of this inventory missed `from-json`. | **Replaced** (`chat_head.scn`: the head with the textures value and signature reaches the client; `chat_head_off.scn`: none with the option off). Drawing it needs a real client. |
| W12 | Transfer target port: fixed default 25565 | **Native**: `server.get-port` (`server.wit:287`) is the server's own port. | **Replaced** (default `transferPort: 0`; an explicit port stays an override, a 1.0.x `25565` is kept and logged once when it differs). Every transfer scenario runs on the default; `self_transfer_ownport.scn`. |
| W13 | HTTP: hand-written start/poll state machine over `wasi:http@0.2` pollables | **Native**: `wasi:http@0.3.0` async in spawned futures. | **Replaced** in phase 1. |
| W14 | Jobs: commands answer when a polled job finishes, not by awaiting the lookup | **None**: awaiting the network inside a handler holds the one permit of all plugins (`pumpkin-plugin-runtime/src/chain.rs:17-105`, `executor.rs:695-740`); a spawned future cannot touch Pumpkin resources after its export returned (`pumpkin-wasm-host/src/scheduler.rs:222-252`). | **Kept with proof.** |
| W15 | Delayed work: a queue in the single repeating task (`run_later`) instead of `schedule_delayed_task` | Native delayed tasks no longer leak (`pumpkin-plugin-api/src/scheduler.rs:67-85`), but each is a separate root guest call that takes the shared permit (`chain.rs:17-105`); the queue runs all due work in one budgeted call. | Kept: design (rule R5, measured tick budget), not a platform workaround. |
| W16 | Bedrock: `/skins` menu refused | Forms exist (`bedrock-player.open-form`, `player.wit:1574`; `bedrock-form-response-event`, `event.wit:304`); Bedrock inventory actions still fire no `InventoryClickEvent` (no match under `pumpkin-core/src/net/bedrock/`). | **Needs a real client** (the bot speaks Java only); not shipped blind. |
| W17 | Bedrock viewers never see a skin change | **None**: `set-skin` only replaces the profile property (`pumpkin-wasm-host/src/player.rs:2648-2662`); the Bedrock skin is converted once at join (`pumpkin-core/src/server/mod.rs:868`). A plugin-side PNG download + decode + raw Bedrock skin packet is a new network host and decoder. | **Kept with proof**; upstream fix noted. |
| W18 | Bedrock players: no refresh (no transfer, round trip, dismount) | as W1/W2; a Bedrock client is needed to judge any route. | **Needs a real client.** |
| W19 | Messages rendered by our own MiniMessage renderer, host `i18n` unused | Host `i18n` maps a key to a string per locale (`i18n.wit:12,20`); it renders no MiniMessage and no placeholders, which the 60 SkinsRestorer locale files need. | Not a workaround of the platform; kept. |
| W20 | Update checker cannot download (a plugin cannot replace its own module) | unchanged: the plugin may write only its data folder (`fs.write.data`). | Kept with proof. |
| W22 | Pre-login: `hasOnlineProperties` guessed from the server's `online_mode`, corrected at the login event | **None**: the pre-login event still carries only name, uuid, address (`pumpkin-plugin-wit/v0.2/event.wit:1100-1106`, same fields as v0.1); the login event has the profile (`event.wit:55-59`, `player.get-skin`). | **Kept with proof** (found in the code-comment sweep of phase 4). |
| W23 | Pre-login: a Bedrock player recognised by a version-3 uuid that is not the name's offline uuid (`looks_like_bedrock`), decided for sure at login | **None** at pre-login (same record, `event.wit:1100-1106`); at login `as-bedrock` (`pumpkin-wasm-host/src/player.rs:2880-2889`), which is used. | **Kept with proof** (found in the code-comment sweep). |
| W21 | SQL storage deferred (blocking drivers would hold the permit) | v0.2 removes the blocker in principle (`wasi:sockets@0.3` async in spawned futures), but there is no SQL driver for `wasm32-wasip3`. | A deferred feature, not a workaround; out of scope of plan 07, reported. |

## 8. W1 self refresh without a reconnect: design and edge-case matrix

The round trip through the limbo world already sends the player two Respawn packets, and a
Respawn names the dimension **type** (`minecraft:overworld` for the limbo world too,
`pumpkin-core/src/entity/player.rs:5240-5255`), so each one makes a vanilla client build a new
local player. The new local player reads its skin from the player's own tab entry. What the round
trip does not do is refresh that own entry: the server sends tab entries to the *other* players,
and the client ignores an ADD for a uuid it already holds. So `pumpkin.selfRefresh: RESPAWN` =
the NOTICE round trip, plus, when the player arrives in the limbo world and before the return
teleport, a typed `CRemovePlayerInfo` of the player to themself and a raw `PlayerInfoUpdate` ADD
(`java-player.send-raw-packet`, id 72 at protocol 778) carrying the new `textures`. Raw because the
typed record cannot carry the property (W1 in §7). The ADD mirrors the server's own join ADD:
actions `ADD_PLAYER | UPDATE_GAME_MODE | UPDATE_LISTED | UPDATE_LATENCY | UPDATE_LIST_PRIORITY |
UPDATE_HAT` = `0xDD`, listed, latency 0, order 0, hat shown (`pumpkin-core/src/world/mod.rs:4191-4210`,
encoder `pumpkin-protocol/src/java/client/play/player_info_update.rs`). No hand-encoded Respawn is
needed: the server sends both. Raw and typed packets share the connection's outgoing queue
(`pumpkin-core/src/net/java/mod.rs:609-624`), and the return teleport runs one tick later.

| Case | Decision |
|---|---|
| Riding / ridden | As for NOTICE: dismount before, remount after the trip (W7). |
| Sleeping, flying, gliding, open container, spectating an entity | As for NOTICE: the cross-world teleport does what it does for any world change (abilities, held slot and health are resent by the server, `player.rs:5290-5320`). |
| Dead | As for NOTICE: no trip while dead, retried 20 ticks later (bounded). |
| Already in the limbo world / a trip running | As for NOTICE: `again` makes one more trip after this one; the own ADD reads the property current at the time it is sent. |
| Other dimension (nether, end) | Trip nether → limbo (overworld type) → nether: both Respawns change the dimension; the own entry is replaced while in limbo, so the return Respawn builds the local player from it. |
| Potion effects, XP | Resent by the plugin after the trip (W4, W5). |
| First tick after join | The login-time apply sets the skin before anybody gets a tab entry; no trip (unchanged). |
| Bedrock / simulated players | No refresh (D15), as for NOTICE. |
| Behind a proxy | Works: no reconnect, so no transfer host or port is needed (the main gain over TRANSFER). |
| Server at its player limit | Not affected: nobody reconnects. |
| Two changes within a second | Second change sets `again`; the second trip sends the second property. |
| Tab-list name set by another plugin | The raw ADD carries no display name (as the server's own ADD); the plugin then sets the name again through the host (`set-tab-list-name(get-tab-list-name())`), which sends the update to everybody. |
| Unlisted / custom tab order set by another plugin | WIT has setters but no getters for listed and order (`player.wit:915,919`), so the own ADD lists the player for themself with order 0, as the server's join ADD does. Other viewers are not affected. |
| Chat session | Pumpkin attaches the chat session to tab entries (`INITIALIZE_CHAT`, `pumpkin-core/src/net/java/play/chat_message.rs:229-232`, `world/mod.rs:4445-4483`); the plugin cannot read the session keys, so the player's own entry has none after the refresh. Signed chat of the player may be shown as not secure **on their own screen** until they rejoin. **Needs a real client** to judge. |
| What the bot can prove | Order and content: own REMOVE, then own ADD with the new `textures`, then a Respawn (`expect_self_refresh`), decoded with Pumpkin's own protocol crates; the player stays connected and back at the origin. Whether the vanilla client draws the new skin: **needs a real client**. |

Default: TRANSFER stays the default and NOTICE stays available, until a real Java client confirms
RESPAWN (owner rule: nothing that the bot cannot prove is shipped as the default).
