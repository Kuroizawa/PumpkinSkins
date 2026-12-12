---
name: skins-port-workflow
description: Mandatory working rules for porting SkinsRestorer (Java) to the PumpkinSkins Pumpkin WASM plugin in this repository — read before starting any task here.
---

# PumpkinSkins port — workflow and rules

## 1. What you are given
- A plan file `docs/port/plans/NN-*.md`. It is the specification. Implement **every** numbered
  requirement; a requirement you skip is a bug. If one is impossible, do not silently drop it:
  implement the closest safe behaviour and list it under "Deviations" in your final report.
- Java behavioural specs `docs/port/java-spec/*.md`. Plans cite sections like `spec02 §8`
  (= `docs/port/java-spec/02-storage.md`, heading 8). **Read the cited sections in full before
  coding**: they hold the exact algorithms, constants, file formats and message strings. When a
  spec is unclear, open the Java file it cites under `.reference/skinsrestorer/`. **Java is the
  tie-breaker for behaviour** (the goal is the same logic, including documented quirks unless
  PARITY.md says a quirk is fixed); the plan is the tie-breaker for anything Pumpkin-specific.
- `docs/port/PARITY.md` decisions. They override the Java design where they conflict.

## 2. Order of work for every task
1. Read: this file, the `pumpkin-plugin-dev` skill (+ its reference files for your topic),
   `PARITY.md`, the feasibility report, the plan, the cited spec sections.
2. Check every signature you use in `.reference/pumpkin-0.3/crates/pumpkin-plugin-api/src` and
   `.reference/pumpkin-0.3/crates/pumpkin-plugin-wit/v0.2/*.wit` (**v0.2**, async). Never invent a
   function. If the compiler says a method does not exist, find the real one in the WIT file.
3. Logic that needs no host call goes into `crates/skins-core` with unit tests (port the Java
   unit tests of the same class when they exist under `.reference/skinsrestorer/**/src/test`).
4. Plugin glue goes into `src/`.
5. `scripts/dev.sh test` → `scripts/dev.sh build` (zero warnings, `cargo clippy --release
   --all-targets` clean) → `scripts/dev.sh smoke` with the selftest commands the plan lists.
6. Do **not** run `git commit`, `git push`, `git stash` or `git checkout`: leave your changes in
   the working tree; the project owner commits after review.
7. Final report: what was implemented (per requirement number), deviations, anything that could
   not be verified without a real Minecraft client.

## 3. Hard rules
- **R1 No panics.** A panic or wasm trap kills the plugin until restart. Forbidden in non-test
  code: `unwrap`, `expect`, `panic!`, `unreachable!`, `todo!`, indexing with `[]` on non-constant
  indices, truncating `as` casts without a bounds check, overflowing arithmetic on untrusted
  values. Crate roots carry `#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic,
  clippy::indexing_slicing)]`; do not `allow` around it except inside `#[cfg(test)]`.
- **R2 Host calls can fail and can re-enter.** Never hold a `Mutex` guard across a host call
  (anything on `Server`, `World`, `Player`, `ItemStack`, `Gui`, `Context`, packets, scheduling,
  **and every `wasi:http` call**), nor across an `.await`. Pattern: lock → copy out → unlock → host call → lock → write
  back. Global state is one `static STATE: OnceLock<…>` with fine-grained `Mutex`es.
- **R3 Never block.** One global permit serialises every plugin call on the server and is held
  across awaits (API v0.2): a handler that waits (an awaited HTTP request, blocking read, sleep,
  busy loop) stalls the whole server. All network I/O is "start, return, poll": `src/http.rs`
  starts a spawned future, the single repeating task polls its result.
  File I/O is small and cached in memory.
- **R4 Budget everything.** No handler or task does unbounded work; loops over files, players or
  jobs are sliced with an operation count and a time check.
- **R5 Do not register expensive events** (`player-move-event`, `packet-*-event`,
  `server-tick-*`) unless a plan says so. **Exactly one repeating task**; delayed work is a queue
  inside it (`run_later(ticks, Job)`), not `schedule_delayed_task` (closures leak).
- **R6 Persistence is atomic.** Write `file.tmp`, then rename. A file that fails to parse is
  never overwritten: rename it to `*.corrupt-<unix time>` and log an error. (This fixes the Java
  quirk of silently replacing a corrupt player file; see PARITY.)
- **R7 User-visible strings are verbatim** from the locale files (spec07), rendered through the
  project's MiniMessage renderer.
- **R8 Players may be Bedrock or gone.** `player.as_java()` can be `None`; handles are fetched
  fresh by UUID, never cached across ticks.
- **R9 Secrets.** The MineSkin API key and database passwords are never logged and never sent
  anywhere but to the service they belong to.
- **R10 Stay inside your task.** No unrelated refactors; no new dependencies beyond the ones the
  plan names (every dependency must build for `wasm32-wasip3` and be GPL-3.0 compatible).
- **R11 Never kill processes by name** (`pkill pumpkin` would take down other servers); track
  PIDs. The `pumpkin` binary starts a server on any flag, including `--help`.
- **R12 No files under `/tmp`.**
