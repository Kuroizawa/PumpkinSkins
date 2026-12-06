# Plan 03 — plugin foundation: files, HTTP driver, apply, login, experiments

Read first: `AGENTS.md`, both skills (for the Pumpkin skill also
`references/lifecycle-events.md`, `references/packets-virtual-entities.md`,
`references/items-gui-commands-permissions.md`), `docs/port/PARITY.md` (D2, D4–D9, D14),
`docs/port/research/pumpkin-skins-feasibility.md` (**all of it**: §1 profile, §2 packets, §3 self,
§4 others, §6 HTTP, §7 login, §11 experiments).
Specs: `01-api-and-model.md` §7 (apply flow), `05-core-misc.md` §2 (lifecycle order),
`09-platform-login-apply.md` §1–§3, §7 (login, applier, sound), `07-…messages.md` §1, §4–§5.
Existing core (`crates/skins-core`): config, messages (`Component`), storage (`Fs`, `FileAdapter`,
`SkinStorage`, `PlayerStorage`, `CacheStorage`, cooldowns), connections (`HttpStep` machines,
`MojangBatchScheduler`, `MineSkinLimiter`, recommendations). **Use it; add to core only what is
missing and pure.**

Result of this step: on a real server a player's skin can be set, stored, re-applied at login
and refreshed for other players, driven by a temporary console/debug command (the real
`/skin` tree is step 04). The feasibility experiments are answered with evidence.

## A. Runtime skeleton (`src/`)
A1. `state.rs`: one `static STATE: OnceLock<…>` with fine-grained mutexes (rule R2): config,
    locale repository, storage, job table, per-player runtime marks.
A2. `tick.rs`: **the** single repeating task (period 1 tick) with a time budget per tick
    (default 1 ms, hard cap 3 ms), a `run_later(ticks, Job)` queue and the HTTP driver poll (C).
    No other scheduled task anywhere (rule R5).
A3. `on_load` order follows spec05 §2 / spec09 §1 as far as it applies: data folder → config →
    locales → storage (+ migrations) → connections → events/commands → limbo world (E2).
    A failure in a stage logs the Java-equivalent error and leaves the plugin in the same
    half-initialised state Java would (spec05 fact 14), never a panic. `on_unload`: flush files,
    cancel jobs, unlock/restore nothing else.

## B. Files
B1. `RealFs` implementing core `Fs` over `std::fs` rooted at the plugin data folder (WASI
    preopen; check the skill for the path). Atomic write = `tmp` + rename; verify rename works on
    the preopen in a selftest, fall back to direct write with a logged warning if it does not.
B2. Config: read `config.yml` → `migrate_yaml` → `Config::parse` → rewrite the file with
    `Config::render` when the report asks for it (first start: write the default) →
    `apply_post_load_corrections` in memory. `database.type != FILE` → log the PARITY D6 error,
    continue with FILE.
B3. Locales: write the embedded locale files to `locales/repository/` when missing or different
    (spec07 §5), load `locales/custom/*.json`; expose `send(target, Message, placeholders)` that
    picks the locale per spec07 §5 (player locale via `player.get_locale()` when
    `messages.perIssuerLocale`, else/console `messages.consoleLocale`).
B4. `text.rs`: core `Component` → Pumpkin `TextComponent` (colours incl. hex, decorations,
    click, hover, insertion, children). `ComponentContent::PlayerHead` degrades to nothing unless
    the API offers object components. Console output uses `to_plain()`.
B5. Storage start-up: `FileAdapter<RealFs>` construction incl. migrations; cooldown cleanup;
    the periodic purge/cleanup jobs of spec02 as budgeted tick jobs.

## C. HTTP driver (feasibility §6)
C1. Dependency `wasi` (WASI 0.2 bindings; pick the version whose `wasi:http` world loads on
    the pinned host — verify by loading the plugin, experiment 5). No other HTTP crate.
C2. `http.rs`: executes core `HttpRequest`s without ever blocking: build the outgoing request,
    write the body with non-blocking stream calls, `outgoing_handler::handle`, then per tick
    poll the future / read the body in bounded chunks. Own wall-clock deadline per request
    (`timeout_ms`), response size cap (2 MiB), at most N concurrent requests (default 8),
    resources dropped child-before-parent on every path. Transport failures become
    `HttpEvent::TransportError(text)`.
C3. `jobs.rs`: a generic driver for core machines: holds `Box<dyn Machine>` state, feeds
    `HttpEvent`s, honours `HttpStep::WaitUntil` via the tick clock, calls a completion callback
    (`FnOnce(result)` stored as an enum of job kinds, not closures that capture host handles).
    `MojangBatchScheduler` and `MineSkinLimiter` are owned by plugin state and driven from the
    tick. Jobs of a player who left are dropped where Java would drop them.
C4. Never hold a state lock across a `wasi` call (rule R2).

## D. Applying a skin (PARITY D8; spec01 §7, spec09 §3; feasibility §3–§4)
D1. `apply.rs` — `apply_skin(player, property)`: internal `SkinApplyEvent` (cancel / replace,
    later exposed over IPC), `player.set_skin`, then refresh:
    - **others**: world round trip through the limbo world exactly as feasibility §4.1
      (remember position/rotation/world; hygiene `CRemovePlayerInfo` to Java players in other
      worlds; return teleport only after `PlayerChangedWorldEvent`; resend XP and effects after
      the return; dismount first; timeout/rollback if the event never arrives: teleport back
      after 100 ticks);
    - **self**: `pumpkin.selfRefresh` — `TRANSFER`: mark, `player.transfer(host, port)`, hide the
      leave/join messages of marked players (feasibility §3.2; skip the round trip); `NOTICE`:
      round trip + a message telling the player they will see it after rejoining (add the key
      to `locales/custom` defaults is NOT allowed — use a new core message key outside the 190
      Java keys, English text, overridable like the others).
    Empty skin (`applySkin` with nothing resolved, spec01 fact 12) clears the textures property.
D2. Limbo world: created at load (`pumpkin.limboWorld`), void generator, never saved if the API
    allows; a player who logs in inside limbo (crash during a round trip) is sent to their
    remembered position, else the default world spawn.
D3. Sound per spec09 §7 / spec06 §8 (config `server.sound.*` semantics) through the nearest
    Pumpkin API; if no suitable call exists, document it as DEFERRED with the WIT evidence.
D4. Bukkit-only config keys (`advanced.teleportRefresh`, dismount/remount keys,
    `server.resourcePackFix`, …): give each its Pumpkin meaning or mark it no-op in a table in
    `docs/port/PARITY.md` (append a section "Config keys on Pumpkin").

## E. Login (PARITY D9; spec02 §8, spec09 §2; feasibility §7)
E1. `async-player-pre-login-event` (non-blocking registration): start the resolution machine
    for the player (name, uuid); never wait.
E2. `player-login-event`: if the machine already finished (or the skin is in storage) →
    `set_skin` before the join broadcast. Bedrock players: no skin (Floodgate rule).
E3. Result arriving after the player joined → `apply_skin` (D1) without sound (join path has no
    sound, spec01 fact 12).
E4. Online-mode vs offline-mode handling exactly as the resolution chain says
    (`isOnlineMode` from the server configuration if the API exposes it; otherwise from whether
    the profile carried a `textures` property at login — document which).

## F. Debug command and experiments
F1. Console-only command `skinsdebug` (permission `PumpkinSkins:debug`, default op) with
    `http <https-url>` (runs a GET through the driver, logs status/length/time),
    `set <player> <skin input>` (full `findOrCreateSkinData` → store as the player's skin →
    apply), `clear <player>`, `apply <player>` (re-resolve + apply), `refresh <player>`,
    `transfer <player>`, `info <player>` (current textures value hash, stored skin id),
    `selftest`.
F2. `selftest` (logs `SELFTEST <name> OK|FAIL …` and `SELFTEST DONE ok=… fail=…`): data folder
    read/write/rename; config round trip on disk; locale files present; message rendering to a
    TextComponent; an HTTPS GET to `https://api.mojang.com/` and a Mojang profile lookup of a
    well-known name through the real machines (mark these two `NETWORK` and report `SKIP`
    instead of `FAIL` when the transport fails); storage write/read of every file type.
F3. **Bot harness for the experiments.** Copy `~/Documents/Github/WorldInAJar/tools/wiaj-bot`
    (the owner's own headless Java-protocol client, read its `README`/`docs/BOT_TESTING.md` in
    that repo) to `tools/skins-bot` and `scripts/bot-test.sh` adapted to this repo, and extend
    the bot with what is needed (keep changes minimal and documented): assertions on received
    Player-Info ADD entries (`expect_skin <player> <value-substring|none>` checks the `textures`
    property of the latest entry for that player), `expect_player_info_remove <player>`,
    handling of a `CTransfer` packet (reconnect to the given host/port and continue the
    scenario), world-change counting already exists. Scenarios (two bots where needed):
    1. `login_stored_skin`: skin stored for the bot → at join the bot's **own** tab entry and
       the other bot's view carry the stored value (experiment 1 at packet level).
    2. `set_refresh_others`: `skinsdebug set` on bot A → bot B receives remove + add with the
       new value; bot A went through two world changes and is back at its position
       (experiment 3); XP level set before is resent.
    3. `other_world_hygiene`: bot B in another world gets `CRemovePlayerInfo` and, when A
       arrives there, an ADD with the new value (experiment 4).
    4. `self_transfer`: `pumpkin.selfRefresh=TRANSFER` → bot A receives the transfer, reconnects,
       its own entry has the new value, no "duplicate login" kick, join/leave messages hidden
       for bot B (experiment 2).
    5. `unsigned_value`: `set_skin` with an unsigned property is still sent as given (experiment 6;
       what a real client renders is for the manual checklist).
    Tests must not depend on MineSkin; Mojang lookups may be used but every scenario that needs
    the network must also have an offline variant using a property injected through
    `skinsdebug setraw <player> <value> [signature]`.
F4. `docs/EXPERIMENTS.md`: for each experiment of feasibility §11 the result with evidence (log
    lines, scenario names), and a **manual checklist** for the owner for what only a real client
    shows (F5 self view after login apply, after NOTICE, after TRANSFER; signed vs unsigned for
    viewers; visual smoothness of the round trip).

## G. Acceptance
G1. `scripts/dev.sh test` green; build and both clippy runs with zero warnings.
G2. `SMOKE_COMMANDS=$'skinsdebug selftest' scripts/dev.sh smoke 20` → `SELFTEST DONE … fail=0`.
G3. `scripts/bot-test.sh` green for the scenarios of F3 (ports: `BOT_PORT=25642`).
G4. Final report: per requirement; the experiment table; recommended default for
    `pumpkin.selfRefresh` with reasons; deviations; open questions for step 04.
