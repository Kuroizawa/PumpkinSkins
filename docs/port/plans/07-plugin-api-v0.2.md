# Plan 07: move to plugin API v0.2 (Pumpkin 0.3.0, Minecraft 26.4)

## Why

Upstream removed plugin API v0.1 (`78a398a`, 2026-12-10), ported the server to Minecraft 26.4
(`206526e`) and released `0.3.0+26.4-26.70` (2026-12-12). The marketplace no longer accepts v0.1
plugins. PumpkinSkins 1.0.2 is compiled against tag `0.2.2+26.3-26.60` (v0.1) and will not load on
a current server. This plan supersedes the earlier decision to stay on v0.1.

Target: API crate `pumpkin-plugin-api` at tag `0.3.0+26.4-26.70`, server binary of that release.
Result: PumpkinSkins **1.1.0**. Same commands, permissions, config keys and storage files.

## What is known before starting (verify each, do not trust)

- v0.1 is gone from the tree; `pumpkin-plugin-api-v0_2` was renamed `pumpkin-plugin-api`, the WIT
  lives in `crates/pumpkin-plugin-wit/v0.2/`.
- The API is **async**: `Plugin::on_load`, `on_unload`, `handle_ipc_message` are `async fn`, and so
  are the event, command, suggestion and task entry points (`wit-bindgen` with the `async` feature).
- `417e282` removed the WASI 0.2 host bindings. Find out what that means for the build target
  (`wasm32-wasip2` today), for `std::fs`, time, random and for outbound HTTP (`src/http.rs`).
- v0.2 has modules v0.1 did not have: `forms` (Bedrock forms), `inventory`, `java-dialogs`,
  `persistent_data`, `bedrock-packets`, more events.
- This plugin has about 5 600 lines of glue in `src/` over the pure crate `crates/skins-core`.
- The bot (`tools/skins-bot`) takes its packet codecs from the `pumpkin_protocol` crate of the
  pinned source and has to move to the 26.4 protocol with the same change.

## Rules

- `AGENTS.md` and both skills apply. Exception: work on a new branch `api-v0.2` and **commit after
  every phase** (message ends with `Co-Authored-By: Claude Fable 5.2 <noreply@anthropic.com>`).
  Never push.
- Never write under `/tmp`. Scratch: `~/.cache/pumpkinskins-scratch/api-v0.2/` or `target/`.
- Always `--release`; never `cargo clean`.
- Do not touch the other repository's `playtest/` server or any process you did not start. Never
  kill a process by name. The `pumpkin` binary starts a server whatever flag it gets.
- No feature is dropped. "Not possible on v0.2" needs proof from the source (file and line).
- Prefer a native API call over `execute_command`.
- Nothing personal in committed files (no user names, no home paths: write `~`).
- Network: the scenarios talk only to the local stub. Do not send test traffic to the real skin
  services beyond what `scripts/dev.sh smoke` already does at start-up.

## Phase 0: references and inventory (no plugin code changes)

1. Add the new source as `.reference/pumpkin-0.3` (a checkout of tag `0.3.0+26.4-26.70`; the old
   references stay). Get the release server binary into `run/` next to the old one.
2. Write `docs/port/research/api-v0.2-migration.md`:
   - every host function, type, event and packet the plugin uses (grep `src/`), each with its v0.2
     counterpart: same / renamed / signature changed / async now / gone / better replacement, with
     file and line in the new source.
   - build facts: target triple, toolchain, `register_plugin!`, permission declaration (today
     `http.outbound`, `fs.read.data`, `fs.write.data`), data folder and filesystem access, outbound
     HTTP, blocking code in async handlers, handler concurrency and re-entrancy against the
     plugin's global state.
   - protocol 26.3 → 26.4 differences that touch what the plugin sends itself (tab list / player
     info packets, respawn, container close, head item components, profile properties).
   - the v0.1 limits this plugin works around, each with: does v0.2 lift it, how, risk:
     1. own skin needs a reconnect (`pumpkin.selfRefresh: TRANSFER`): is there now a way to resend
        the player's own profile and respawn them in place, as SkinsRestorer does?
     2. other players' refresh through the limbo world: is there a native hide/show or re-send?
     3. a window cannot be closed from the server (stale inventory handler after the menu closes);
     4. `proxyMode.detection: AUTO` cannot ask the host whether it is behind a proxy;
     5. Bedrock: no way to push a skin to Bedrock viewers, no menu on Bedrock (D15). Check
        `bedrock-packets.wit` and `forms.wit`: a Bedrock form for `/skins` and a Bedrock skin
        update may now be possible;
     6. chat head component shows nothing (`advanced.playerHeadChatObjects`);
     7. anything else found under "v0.1", "cannot", "workaround" in `docs/port/PARITY.md`,
        `docs/EXPERIMENTS.md` and code comments.
3. Update `.agents/skills/pumpkin-plugin-dev/SKILL.md` to v0.2.

Commit: research + skill.

## Phase 1: compile on v0.2

- `Cargo.toml` to the new tag, toolchain and target as found. `crates/skins-core` stays free of
  Pumpkin types.
- Port `src/` in dependency order (state, util, fsx, http and jobs first; then apply/worlds,
  listener, commands, gui, proxy, ipc, update, tick, selftest). The job machine in `src/jobs.rs`
  was written for a synchronous API with polling: keep it unless async removes the need for a
  piece of it, and say which.
- No state lock held across an `.await`.
- `scripts/dev.sh test` (278) and `scripts/dev.sh build` pass, no new warnings.

Commit.

## Phase 2: boot, selftest, old data

- `scripts/dev.sh` to the new target path and binary.
- `SMOKE_COMMANDS=$'skinsdebug selftest' scripts/dev.sh smoke 25`: 23/23.
- A data folder written by 1.0.2 (the one in `run/`) loads unchanged: config not rewritten, player
  and skin files read, the update banner correct.

Commit.

## Phase 3: the bot and the scenarios

- `tools/skins-bot` to the 26.4 protocol; `tools/stub/stub.py` unchanged unless a request changed.
- `scripts/bot-test.sh`: all 45 scenarios. A scenario that fails once is run three times and
  explained; none is deleted to get a green run.

Commit.

## Phase 4: replace every workaround that v0.2 can do natively

Phase 4 is not optional polish. Wherever v0.2 offers the normal, native way to do something this
plugin does through a workaround, the workaround is replaced by the native route. A workaround
stays only when the new source shows (file and line) that v0.2 still cannot do it, or when the
native route fails a scenario that was run; "it works as it is" is not a reason to keep one.

The phase 0 list of workarounds is made complete first: code comments, `PARITY.md`,
`EXPERIMENTS.md`, the plans, every `execute_command` use, polling in place of events, the limbo
world, the transfer-based self refresh, packet tricks in place of host calls, the stale inventory
handler after the menu closes, the Bedrock limits. Then every entry is taken in turn, starting
with the most valuable: (1) own skin without reconnect, (3) window close, (5) Bedrock, (2), (4),
(6), then the rest. For each: edge-case matrix first (below is the start of one), a scenario, and
its own commit.

Where the native route is proven, it becomes the default and the workaround's code and config
value are removed, not kept as a second path. An old config value must still be read without an
error and mapped to the new behaviour. No feature is dropped and no data is lost. A replacement
that cannot be proven with the bot is not shipped blind: it is reported as "needs a real client".

Self refresh matrix to complete: player in a vehicle, sleeping, dead, in the limbo world, in
another dimension, with an open container, flying/gliding, with potion effects, during the first
tick after join, Bedrock, behind a proxy, two changes within a second, change by an admin while
the target is being transferred, server at its player limit.

## Phase 5: docs and version

- Version 1.1.0; `README.md` (requirements: Pumpkin 0.3.0 or later, Minecraft 26.4; the
  Limitations section rewritten from what phase 4 changed), `CHANGELOG.md`, `docs/port/PARITY.md`,
  `docs/TESTING.md`, `docs/BOT_TESTING.md`, `AGENTS.md`.
- The "Network connections" table in the README must still be exact: list any new host or any
  change in what is sent.

Commit.

## Edge cases to decide and write down (extend in phase 0)

| Case | Question |
|---|---|
| Handler concurrency | Can login events of two players, a command and the tick task run at once? What guards the job table and the marks? |
| Re-entrancy | `set_skin` / teleport inside a handler firing another of our handlers. |
| Await while locked | Any lock held across a host call that is now async. |
| HTTP | Is outbound HTTP still a host import with the same permission? Timeouts, redirects, response size limits, concurrent requests. |
| Unload | `on_unload` with requests in flight and players in the limbo world. |
| Limbo world | World creation and removal API on v0.2; the ownership marker; a limbo world left by 1.0.x. |
| Transfer | Still available and still needed as the fallback? |
| IPC | Message format and `handle_ipc_message` being async: the documented API in `docs/API.md` must keep working for callers. |
| Permissions | Declaration format; default levels; the `PumpkinSkins:` namespace. |
| Old plugin file | A 1.0.x wasm on a 0.3.0 server: what does the admin see? (for the README) |

## Report

What was verified by running (with the numbers), what only by reading source, every behaviour that
differs from 1.0.2, the limits lifted and the ones kept with proof, the commit list, and what a
real Java or Bedrock client still has to confirm. The report has a table of every workaround with
the columns: workaround, native route found (source reference), and outcome (replaced / kept with
proof / needs a real client).
