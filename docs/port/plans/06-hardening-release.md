# Plan 06 — hardening, open deviations, API for other plugins, release 1.0.0

Read first: `AGENTS.md`, both skills, `docs/port/PARITY.md` (all decisions, "Open questions",
"Config keys on Pumpkin"), `docs/EXPERIMENTS.md`, `docs/BOT_TESTING.md`,
`docs/port/findings/`, `docs/port/research/pumpkin-skins-feasibility.md`.
Specs: `01-api-and-model.md` (the public API surface), `05-core-misc.md`,
`09-platform-login-apply.md` (login, proxy mode, plugin messages), `04-config.md`.

## A. Close the deviations earlier steps left open
For each: re-check against the pinned API (`.reference/`) whether a route exists now that the
whole plugin is there; implement it, or write the proof (file:line) into PARITY as N/A.
A1. `login.noSkinIfLoginCanceled` is not checked (step 03).
A2. Dismount keys are no-ops (no vehicle API) — look once more for any passenger/vehicle call.
A3. The limbo world is not marked never-saved — find how to keep it off disk or clean it up on
    start and stop without ever touching a world that is not ours.
A4. Bedrock players: not detected at pre-login; no window close for them in the GUI. Decide per
    case what Java (Floodgate branch) would do and get as close as the API allows.
A5. GUI close (finding `gui_stale_close`): the owner decides between keeping the close packet,
    not closing, or moving to the v0.2 API. Until then keep the current behaviour. Research
    only: write into PARITY exactly what a move to v0.2 would change (which WIT functions the
    plugin uses that differ, whether the server we run already serves v0.2 plugins) so the
    decision can be made on facts. Do not migrate.
A6. `/sr dump` platform section and `/sr status` version: fill in whatever the host exposes
    (plugin list, server version, build info through build-time env).
A7. Page assembly runs twice per GUI page: measure with 5 000 custom skins in the selftest;
    if a page takes more than 5 ms, make it single-pass with the same result.

## B. Commands that were only unit-tested
Drive each on the server with the bot or console, offline where the network is not the point,
and with the real network in a `# network:` scenario that SKIPs on transport failure:
`/skin search`, `/skin edit`, `/skin upload`, `/skin url` (upload path), `/sr dump`,
`/sr purgeolddata` (seed old player files; only the right ones are removed), `/sr applyskin`,
`/sr createcustom` from a URL, `/sr setcustomname`, `/skull url`, `/skull random`,
tab-completion (extend the bot with a `tab_complete <text>` / `expect_suggestions` step if the
protocol support is missing) for `/skin`, `/sr`, `/skull` at the positions spec06 lists.

## C. Robustness
C1. Storage under failure: every write path survives a full disk / unwritable file (inject
    through the existing memfs error injection in core tests; on the server: a read-only file)
    without corrupting the old file and with the Java log message.
C2. Corrupt and foreign files: truncated, empty, wrong-JSON and legacy-format files for every
    storage kind — same behaviour as Java (spec02), never a panic. Fuzz-style table tests.
C3. HTTP: timeouts, 429 with and without `Retry-After`, 5xx, truncated body, wrong content
    type, redirect, 10 MB body, slow drip — each for Mojang, the fallback providers and
    MineSkin; the job always ends and the player always gets an answer. Player leaves
    mid-request; `/sr reload` mid-request; plugin unload mid-request.
C4. Load: 50 bot logins in 10 s with stored skins (extend the bot harness or loop it); no tick
    over 50 ms attributable to the plugin (use the measurements the plugin can take itself),
    no lost apply, job queue returns to empty.
C5. Reload and restart: `/sr reload` with every config key changed once (the keys Java applies
    live vs those needing a restart, per spec04); server restart keeps skins, history,
    favourites, cooldown state as Java does.
C6. Review all `unwrap`/`expect`/indexing/`as` casts in `src/` and core non-test code; each
    either cannot fail (say why in a short comment) or is replaced.

## D. API for other plugins and proxy mode
D1. Spec01 lists SkinsRestorer's public API. Research what the pinned Pumpkin offers for
    plugin-to-plugin calls (service registry, events, plugin messages). If a route exists,
    expose the equivalent of `SkinApplier`, `SkinStorage`, `PlayerStorage` and the apply event
    through it with a small example consumer plugin under `examples/`; if none exists, write
    the proof into PARITY and expose the same operations as console commands with machine-
    readable output so other plugins/scripts can use them.
D2. Proxy mode (spec09): research whether Pumpkin behind Velocity/BungeeCord forwards the
    profile properties and whether a plugin can receive the `sr:messagechannel` plugin message.
    Implement backend mode if both exist; otherwise document as N/A with proof and make the
    `proxyMode` detection log the same warning Java logs when it is misconfigured.

## E. Release
E1. `README.md`: what it is, install, commands and permissions table (generated from the core
    permission table by a test so it cannot drift), config differences to SkinsRestorer
    (`pumpkin:` section), migrating a SkinsRestorer data folder (copy which directories),
    limitations, licence and attribution to SkinsRestorer (GPL-3.0).
E2. `CHANGELOG.md` 1.0.0; version 1.0.0 in every manifest; `docs/TESTING.md` with the manual
    checklist for a real client (collected from EXPERIMENTS and the step reports).
E3. A migration test: a data folder produced by real SkinsRestorer file formats (fixtures built
    from spec02 examples — players, skins of each kind, cache, history, favourites, cooldowns)
    loads, `/sr info` shows the right data, and a save produces byte-identical files.
E4. PARITY: final table of every feature — ported / approximated / N/A with proof.

## F. Acceptance
F1. `scripts/dev.sh test`, build, both clippy runs: green / zero warnings.
F2. `SMOKE_COMMANDS=$'skinsdebug selftest' scripts/dev.sh smoke 20` → `fail=0`.
F3. The complete bot suite in one run (`BOT_PORT=25642 scripts/bot-test.sh`) green.
F4. Final report: per requirement; proofs for every N/A; what only a real client can confirm.
