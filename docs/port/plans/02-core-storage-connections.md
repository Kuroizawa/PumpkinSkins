# Plan 02 — core: storage, lookup chains, connection codecs

Read first: `AGENTS.md`, both skills, `docs/port/PARITY.md` (D6, D7, D10, D14), plan 01 (what
exists already in `crates/skins-core`: model, validation, uuid, utils, codec, config, messages).
Specs: `docs/port/java-spec/02-storage.md` (spec02, all), `03-connections.md` (spec03, all),
`08-gui.md` §2–§3 (page assembly), `06-commands.md` §2.6 (cooldowns), `01-api-and-model.md` §5, §7.
Java sources under `.reference/skinsrestorer/` are the tie-breaker; port the JUnit tests of the
classes you port.

Everything in this step is **pure** (`crates/skins-core`, no Pumpkin dependency, no real file
system or network): I/O is behind small traits so step 03 can plug in `std::fs` and `wasi:http`.
No change to `src/` except what is needed to keep it compiling.

## A. File-format storage (spec02 §2–§3, §6)
A1. Trait `Fs` (read file → bytes/none, write file atomically, delete, list directory with names,
    rename, create dirs, exists) + `MemFs` for tests. All paths relative to the data folder.
A2. `FileAdapter` over `Fs` implementing the whole `StorageAdapter` contract of spec02 §6 with
    the exact folder layout and file names of §3.2 (URL hash names, raw-case cache names,
    lower-casing rules incl. the documented locale quirk: use ASCII/`Locale.ROOT` lower-casing
    and note it), the exact JSON of §3.3–§3.5 (compact, field order, nulls omitted, `dataVersion`,
    enums by name) — byte-for-byte: every file type gets a golden test whose expected string is
    written out from the spec's example.
A3. Startup migrations of §3.1 and §3.6 (`Skins`→`skins` rename dance, legacy `.skin`/`.player`
    files, old formats) exactly, each with a `MemFs` test.
A4. Deviation fixed by rule R6 (PARITY D6): a file that fails to parse is renamed to
    `<name>.corrupt-<unix seconds>` and treated as absent (Java silently replaces it); the adapter
    takes the clock as a parameter so this is testable.
A5. In-memory cache layer: after first read a file's parsed value is kept; writes update cache
    and go to `Fs` immediately (step 03 may debounce). Listing operations used by the GUI and by
    `/sr purgeolddata` must not re-read every file on every call (keep an index built once and
    maintained on writes/deletes; bounded work per call: expose paged/iterative APIs where spec02
    iterates all files).
A6. Cooldown storage (spec02 §3 cooldown files, spec06 §2.6): get/set/cleanup with the clock as
    parameter; expiry semantics exactly as Java.

## B. Storage logic (spec02 §7–§11)
B1. `SkinStorage` (`SkinStorageImpl`): `findSkinData` lookup order (URL index → hardcoded → custom
    → name cache + player skin; the hardcoded-hides-custom quirk), `findOrCreateSkinData` as a
    **resumable state machine** (see C), set/get/remove for every skin type, `updatePlayerSkinData`
    with the "keep old data when the fetched timestamp is not newer" rule, expiry
    (`skinExpiresAfter` minutes), `purgeOldSkins`, custom-skin display names, everything else in
    spec02 §7.
B2. `PlayerStorage` (`PlayerStorageImpl`): the full resolution chain of spec02 §8
    (`getSkinForPlayer`, `getSkinIdOfPlayer`, default skins incl. random re-pick with an injected
    RNG, `applyForPremium`, `alwaysApplyPremium`, Bedrock = Floodgate branch), history (push,
    undo, max size), favourites (toggle, list), exactly with the quirks of spec02 §12.
B3. `CacheStorage` (spec02 §9): name→UUID cache with the seconds-vs-minutes quirk (`0` = never
    expires), tests for both.
B4. `HardcodedSkins` (spec02 §10, spec03 §7): embed
    `.reference/skinsrestorer/shared/src/main/resources/hardcoded_skins.json` (copy it into the
    crate), same lookup rules.
B5. `GUIStorage` / `GUIUtils` page assembly (spec02 §11, spec08 §2–§3) as pure functions over the
    storage, **including the page-boundary bug** (PARITY D10): reproduce Java exactly and add a
    test that documents the bug with the numbers from spec08 §9.

## C. Connections as pure state machines (spec03)
The plugin cannot block (rule R3). Every lookup is a state machine driven by the caller:
`step(input) -> Step::{Request(HttpRequest), Done(Result)}` where `HttpRequest { method, url,
headers, body, timeout_ms }` and the caller later feeds `HttpResponse { status, headers, body }`
or a transport error. No I/O in core.
C1. HTTP rules of spec03 §2: HTTPS only, user agent `SkinsRestorer/<version> (PUMPKIN)`, accept /
    content-type headers, timeouts (5 s Mojang/Ely/Eclipse, 90 s MineSkin), `advanced.noConnections`
    → the same exception Java throws, response classification.
C2. Mojang API (spec03 §4): name→UUID chain (Ely.by if enabled → Mojang bulk → legacy bulk →
    Eclipse), profile chain (Ely.by → session server `?unsigned=false` → Eclipse), "not found ends
    the chain, only errors move on", exact URL formats, JSON parsing of every provider's response
    (golden tests from the spec's examples), hardcoded/UUID short cuts.
C3. Batch UUID lookup (spec03 §5): 1-second window or 10 names, caller timeout 1 minute, as a
    pure scheduler over an injected clock. The Java batching has bugs that can cache names as
    "not found" (spec03 §12): **fix those** (PARITY D14 allows fixing races/data corruption) and
    list each fix in the report; everything else identical.
C4. MineSkin (spec03 §6): request body for URL and for upload, API-key rule (`""` and `"key"` =
    none), response and error-code parsing, retry rules (max 5, only `rate_limit`,
    `failed_to_create_id`, `skin_change_failed`), rate-limit backoff from headers/body via the
    existing `RateLimitBackoff`, the max-5-concurrent rule as a counter the driver consults, the
    URL-index rule (written only when no variant was requested).
C5. Recommended skins (spec03 §8): list URL, 6 h refresh, `recommendations.json` cache format,
    shuffle with injected RNG, `sr-recommendation-<id>` custom-skin naming.
C6. Service checker (spec03 §9) and dump payload builder (spec03 §10, with secrets redacted,
    rule R9) as request builders + result aggregators.
C7. `findOrCreateSkinData(input, variant)` end-to-end machine combining B1 + C2 + C4 exactly as
    Java (`SkinStorageImpl.findOrCreateSkinData`, spec02 §7): input classification
    (URL / hardcoded / custom / player name / UUID), which errors map to which message, when the
    cache and the URL index are written.

## D. Acceptance
D1. `scripts/dev.sh test` green, with: golden tests for every file type; a test per quirk listed
    in spec02 §12 and spec03 §12 (named after the quirk); state-machine tests that play scripted
    HTTP responses for every branch of C2 and C4 (success, not found, error → next provider,
    retry, rate limit, give up).
D2. `scripts/dev.sh build` + `cargo clippy --release --all-targets` (wasm) and
    `cargo clippy --release -p skins-core --target x86_64-unknown-linux-gnu --all-targets`: zero warnings.
D3. `scripts/dev.sh smoke 12` still OK.
D4. Final report per requirement number, list of quirks reproduced / bugs fixed, deviations,
    open questions for step 03.
