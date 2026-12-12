---
name: pumpkin-plugin-dev
description: Must be read before writing or changing any Pumpkin plugin code in this repo (src/, Cargo.toml, scripts/dev.sh); it gives the exact Rust API paths, runtime rules and verified pitfalls of Pumpkin 0.3.0+26.4-26.70 (plugin API WIT v0.2, async, wasm32-wasip3).
---

# Writing a Pumpkin plugin (Pumpkin 0.3.0+26.4-26.70, Java protocol 778, plugin API WIT v0.2)

Labels: **[RUN]** executed against `run/pumpkin-0.3` (the release binary), **[COMPILED]** compiles
against the pinned crate, **[SRC]** read in `.reference/pumpkin-0.3` but not executed,
**UNVERIFIED** a hypothesis.

Do not guess API names. Look them up:
- WIT: `.reference/pumpkin-0.3/crates/pumpkin-plugin-wit/v0.2/*.wit`.
- Rust wrappers and re-exports: `.reference/pumpkin-0.3/crates/pumpkin-plugin-api/src/` (`lib.rs`,
  `events.rs`, `commands.rs`, `scheduler.rs`, `worldgen.rs`, `persistent_data.rs`).
- Host behaviour: `.reference/pumpkin-0.3/crates/pumpkin-wasm-host/src/` and `pumpkin-core/src/`.
- The full research behind this file: `docs/port/research/api-v0.2-migration.md`.
- The files in `references/` were written for API v0.1 (tag `0.2.2+26.3-26.60`). Their facts about
  events that fire or not, entities, blocks, items and packets mostly still hold, but every code
  snippet in them is v0.1 syntax: apply the table in section 3 before copying anything.

wit-bindgen naming: kebab-case functions become snake_case, types PascalCase. A WIT `string`
parameter is `&str`; records with strings/lists are passed as `&Record`; scalar records by value;
an owned resource parameter (`ItemStack`, `TextComponent`, `World`, `Gui`, `Entity`, `Player`) is
**moved**. A WIT `async func` is an `async fn` on the Rust side: call it with `.await`.
`TextComponent`, `Command`, `CommandNode` builder methods are chainable (`self -> Self`).

## 1. Mental model

1. **A plugin is a WASM component built for `wasm32-wasip3`.** The 0.3.0 host links only WASI 0.3
   (`pumpkin-wasm-host/src/runtime.rs:372-378`); a `wasm32-wasip2` build does not load. The target
   needs Rust ≥ 1.100 (this repo pins `1.100.1` in `rust-toolchain.toml`). The host refuses any
   component whose API is not `0.2.x` (`runtime.rs:331-345`).
2. **Every callback is async**: `on_load`, `on_unload`, `handle_ipc_message`, event handlers,
   command and suggestion handlers, scheduled tasks, chunk generator phases. `new` and `metadata`
   stay sync and must not call host imports.
3. **One permit for all wasm plugins, held across awaits.** Each root guest call takes the single
   `RootAdmission` semaphore and keeps it until the export returns its value
   (`pumpkin-plugin-runtime/src/chain.rs`, `executor.rs:695-740`). An `.await` on a slow host call
   or on the network inside a handler therefore stalls every plugin call on the server.
   **Never wait for the network inside a handler.**
4. **Interleaving.** While a call is suspended at an `.await`, other code of the plugin can run:
   re-entrant callbacks of the same chain, and futures spawned earlier. **No `Mutex` guard or
   `RefCell` borrow may live across an `.await`** (and none across any host call, as before).
5. **Work after returning.** `wit_bindgen::spawn_local` (feature `async-spawn`, enabled in this
   repo's `Cargo.toml`) runs a future inside the component-model task of the export that spawned
   it, after that export returned; the permit is already released then. Use it only for
   `wasi:http` I/O and in-memory bookkeeping: Pumpkin resources of that call (the task's `Server`,
   event handles) are gone. Give every spawned future a deadline and cancel it on unload, or the
   server's stop waits for it (`executor.rs:1140-1191`). It must be the same `wit-bindgen`
   version as the API crate (0.64.1) — never add a crate that brings another wit-bindgen.
6. **Handlers stall their caller.** Blocking and non-blocking handlers are both awaited by the
   firing task (`pumpkin-core/src/plugin/mod.rs:2280-2320`). Keep them O(small).
7. **A trap kills the plugin until reload.** A guest panic or a host error poisons the store
   ("Wasm plugin store failed during a guest call"). Never `unwrap`/`expect`/index/divide by zero.
8. **Re-entrancy is real.** Host calls such as `player.teleport` fire your own handlers nested
   (`PlayerChangedWorldEvent`), depth limit 64.

```rust
// [COMPILED] the state pattern: sync closure, no host call, no await inside
fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> R {
    let mut g = STATE.lock().unwrap_or_else(|e| e.into_inner());
    f(&mut g)
}
```

**Handles:** store ids (UUID, world names), never resource handles. Event handles live for the
callback (awaits included) and `EventRef::get()` rebuilds the record each time — read it once.
A task's `Server` is deleted when the task returns. Handles you create (`ItemStack::new`,
`Gui::new`) live until dropped.

## 2. Project and build facts (this repo)

- `Cargo.toml`: `pumpkin-plugin-api = { git = "https://github.com/Pumpkin-MC/Pumpkin", tag =
  "0.3.0+26.4-26.70" }`, `wit-bindgen = "=0.64.1"` (features incl. `async-spawn`, also used to
  generate `wasi:http@0.3.0` from `wit/`), `.cargo/config.toml` target `wasm32-wasip3`. Wasm at
  `target/wasm32-wasip3/release/pumpkin_skins.wasm`.
- `crates/skins-core`: pure logic, **no** Pumpkin dependency, native tests (`scripts/dev.sh test`).
- Plugin entry: `impl Plugin` with `async fn on_load(&self, context: Context) -> Result<()>`,
  `register_plugin!(T)`.
- Events: `context.register_event_handler::<E, _>(handler, EventPriority::Normal, blocking)`
  returns the id (no `Result`). `impl EventHandler<E> for H { async fn handle(&self, server:
  Server, event: EventRef<'_, E>) }`; read with `event.get()`, edit with `event.set(data)` (only
  allowed in blocking handlers; a notification gets `EventAccessError`).
- Commands: `context.register_command(cmd, perm).await`; `CommandHandler::handle` is async;
  `sender.has_permission(node).await` takes **no server** any more.
- Scheduler: `scheduler::schedule_repeating_task(delay, period, |server| async move { … })`
  returns the task id; runs may overlap only through re-entry. Keep exactly one repeating task.
- World gen: `GeneratorManager::register(gen)`; `ChunkGenerator` methods are `async fn
  generate_*(&self, chunk: ChunkBuffer)`. `server.create_world(..).await`, `unload_world(..).await`.
- Persistent data on worlds/entities: `PersistentDataHolder::set_string(..).await`; `world.
  has_custom_data(ns, key)` is a sync host call.
- Data folder: `context.get_data_folder()` = `"data"`, a WASI preopen of
  `run/plugins/data/PumpkinSkins/`, with `fs.read.data`/`fs.write.data` in the metadata; plain
  `std::fs` works (std on wasip3 imports `wasi:filesystem@0.3.0`).
- HTTP: `http.outbound`; `wasi:http@0.3.0` `client::send(request).await` — only from a spawned
  future (rule 3/5).
- Permission nodes `"PumpkinSkins:<rest>"`, registered before use; re-registering returns `Err`.
- Logging: `tracing` macros (the SDK installs its subscriber in `init-plugin`).

## 3. v0.1 → v0.2 cheat sheet (apply to every snippet in `references/`)

| v0.1 | v0.2 |
|---|---|
| `fn on_load(&self, context: Context)` | `async fn on_load(&self, context: Context)` |
| `fn handle(&self, server, event: XData) -> XData` | `async fn handle(&self, server, event: EventRef<'_, X>)`, `event.get()` / `event.set()` |
| `context.register_event_handler(h, prio, blocking)?` | `context.register_event_handler::<X, _>(h, prio, blocking)` (returns `u32`) |
| `context.schedule_repeating_task(d, p, f)` | `scheduler::schedule_repeating_task(d, p, \|s\| async move { … })` |
| `sender.has_permission(&server, node)` | `sender.has_permission(node).await` |
| `player.teleport/open_gui/transfer/add_effect/has_permission/set_inventory_item(..)` | same name `.await` (`transfer` returns `bool`) |
| `java.send_packet(&p)`, `send_custom_payload` | `.await` |
| `gui.set_item/set_allow_*`, `item.set_component/set_custom_name/set_lore` | `.await` |
| `entity.add_passenger/remove_passenger` | `.await` |
| `server.create_world/unload_world` | `.await` |
| no way to close a window | `player.close_inventory().await` (real sync id, resets the server handler; `pumpkin-core/src/entity/player.rs:7164`) |
| — | `java.send_raw_packet(id, payload)` (sync): any clientbound play packet, already encoded |
| `wasi::http::outgoing_handler` + pollables | `wasi:http@0.3.0` `client::send` in a `spawn_local` future |

Not usable although the names suggest it [SRC]: `player.respawn()` is a death respawn to the
respawn point (`pumpkin-core/src/world/mod.rs:4999`); `player.hide_player/show_player` only edit a
set nothing reads (`pumpkin-core/src/entity/player.rs:4935-4959`); typed `CRespawn` carries an
inexpressible dimension (`java-packets.wit:1908-1912`).

## 4. Reference files (v0.1-era detail; translate with section 3)

| File | Read it when you... |
|---|---|
| `references/lifecycle-events.md` | rely on an event firing or being cancellable, use the scheduler, persist data |
| `references/world-blocks-entities.md` | create worlds, chunk generators, blocks, entities, teleports, player API |
| `references/items-gui-commands-permissions.md` | items, GUIs and clicks, commands, permissions, text, sounds |
| `references/packets-virtual-entities.md` | raw/typed packets, fake entities, packet events |

## 5. Pitfall checklist

1. [ ] No `unwrap()`/`expect()`/`[i]`/overflowing casts or arithmetic in plugin code.
2. [ ] No lock guard or `RefCell` borrow alive across any host call **or any `.await`**.
3. [ ] Locks use `.lock().unwrap_or_else(|e| e.into_inner())`.
4. [ ] No handler, command or task awaits the network; network I/O lives in spawned futures with a
       deadline, cancelled on unload.
5. [ ] Only ids are stored long-term; no `Player`/`World`/`Server` handle in statics or in spawned
       futures.
6. [ ] Event edits only in handlers registered with `blocking = true`.
7. [ ] Every permission node is registered before it is checked.
8. [ ] GUI: `set_allow_grab_items(false).await` / `set_allow_put_items(false).await` before
       `player.open_gui(gui).await`; close with `player.close_inventory().await`.
9. [ ] Raw packets: Java only (`as_java()`), encoded for protocol 778; anything that needs a real
       client to judge is labelled UNVERIFIED and fails harmlessly.
10. [ ] Never `server.execute_command` for mechanics; sounds via `play_custom_sound`.
11. [ ] Never register `PacketSentEvent`; never more than one repeating task.
12. [ ] No `thread_local!` for plugin state: on wasm32-wasip3 every export call sees a fresh one.
        Use `static` + `Mutex` (`unsafe` is forbidden, so keep only `Send` values there, e.g. a
        `futures::future::AbortHandle` instead of wit-bindgen's `JoinHandle`).
