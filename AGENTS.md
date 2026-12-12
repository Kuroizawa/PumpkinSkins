# AGENTS.md

PumpkinSkins — a skin plugin for **Pumpkin MC** (Rust/WASM): a port of SkinsRestorer
(`.reference/skinsrestorer`, Java, GPL-3.0, commit `162ed40`; read-only reference, never edit it).
This project is GPL-3.0 as well.

## Read first, every task
1. `.agents/skills/skins-port-workflow/SKILL.md` — how to work in this repo (mandatory rules).
2. `.agents/skills/pumpkin-plugin-dev/SKILL.md` — the Pumpkin plugin API. Do not guess API names;
   they are documented there and in `.reference/pumpkin-0.3` (pinned source, plugin API v0.2).
   (The skill was written for another plugin: its API facts apply, its project-specific examples
   do not.)
3. `docs/port/PARITY.md` — what is ported, the architecture decisions (D1…) and the step order.
4. `docs/port/research/pumpkin-skins-feasibility.md` — what Pumpkin can and cannot do for skins;
   `docs/port/research/api-v0.2-migration.md` — what changed with plugin API v0.2 (async,
   wasip3, the workaround inventory).
5. The plan file you were given in `docs/port/plans/` — it is the specification of your task.

## Layout
- `crates/skins-core/` — pure logic, **no Pumpkin dependency**, natively unit-tested.
- `src/` — the plugin (cdylib, `wasm32-wasip3`, Rust 1.100.1 pinned in `rust-toolchain.toml`), thin
  glue over `skins-core`. `wit/` — vendored `wasi:http`/`wasi:clocks` 0.3 WIT for the HTTP bindings.
- `docs/port/java-spec/` — exhaustive behavioural specs of SkinsRestorer (with `File.java:line`).
- `.reference/pumpkin-0.3` (tag `0.3.0+26.4-26.70`, commit `6f6321a`: the API crate we compile
  against and the server release we run), `.reference/skinsrestorer`. Kept for comparison with
  1.0.x: `.reference/pumpkin` (tag `0.2.2+26.3-26.60`, API v0.1) and `.reference/pumpkin-master`
  (commit `f8a6960`).
- `run/` — local test server (git-ignored; `run/pumpkin` is the release binary of
  `0.3.0+26.4-26.70`, checked by sha256). `scripts/dev.sh` — test / build / deploy / smoke.

## Commands
- `scripts/dev.sh test` — native unit tests (`skins-core`)
- `scripts/dev.sh build` — release wasm (always `--release`; never `cargo clean`)
- `SMOKE_COMMANDS=$'skinsdebug selftest' scripts/dev.sh smoke 25` — boot the server headless, run
  console commands, fail on plugin errors
- `scripts/bot-test.sh` — the in-game scenarios with the headless bot (`docs/BOT_TESTING.md`); every
  scenario talks only to the local stub `tools/stub/stub.py`

Never write any file under `/tmp` (it is RAM on this machine): scratch goes to
`~/.cache/pumpkinskins-scratch/` or `target/`.
Do not commit or push; leave finished work in the working tree for review.
