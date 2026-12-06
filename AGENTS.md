# AGENTS.md

PumpkinSkins — a skin plugin for **Pumpkin MC** (Rust/WASM): a port of SkinsRestorer
(`.reference/skinsrestorer`, Java, GPL-3.0, commit `162ed40`; read-only reference, never edit it).
This project is GPL-3.0 as well.

## Read first, every task
1. `.agents/skills/skins-port-workflow/SKILL.md` — how to work in this repo (mandatory rules).
2. `.agents/skills/pumpkin-plugin-dev/SKILL.md` — the Pumpkin plugin API. Do not guess API names;
   they are documented there and in `.reference/pumpkin` (pinned source). (The skill was written
   for another plugin: its API facts apply, its project-specific examples do not.)
3. `docs/port/PARITY.md` — what is ported, the architecture decisions (D1…) and the step order.
4. `docs/port/research/pumpkin-skins-feasibility.md` — what Pumpkin can and cannot do for skins.
5. The plan file you were given in `docs/port/plans/` — it is the specification of your task.

## Layout
- `crates/skins-core/` — pure logic, **no Pumpkin dependency**, natively unit-tested.
- `src/` — the plugin (cdylib, `wasm32-wasip2`), thin glue over `skins-core`.
- `docs/port/java-spec/` — exhaustive behavioural specs of SkinsRestorer (with `File.java:line`).
- `.reference/pumpkin` (tag `0.2.2+26.3-26.60`, the API crate we compile against),
  `.reference/pumpkin-master` (commit `f8a6960`, the server we run), `.reference/skinsrestorer`.
- `run/` — local test server (git-ignored). `scripts/dev.sh` — test / build / deploy / smoke.

## Commands
- `scripts/dev.sh test` — native unit tests (`skins-core`)
- `scripts/dev.sh build` — release wasm (always `--release`; never `cargo clean`)
- `scripts/dev.sh smoke 15` — boot the server headless, run console commands, fail on plugin errors

Never write any file under `/tmp` (it is RAM on this machine): scratch goes to
`~/.cache/pumpkinskins-scratch/` or `target/`.
Do not commit or push; leave finished work in the working tree for review.
