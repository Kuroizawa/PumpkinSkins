# Plan 01 — scaffold, core model, config, messages

Read first: `AGENTS.md`, both skills, `docs/port/PARITY.md` (D1–D6, D14).
Specs: `docs/port/java-spec/01-api-and-model.md` (spec01), `03-connections.md` §3 (validation),
`04-config.md` (spec04, all of it), `05-core-misc.md` §5–§6 (utils, exceptions),
`07-subjects-permissions-messages.md` (spec07, all of it).
Java sources: `.reference/skinsrestorer/` (read the cited files when a spec is unclear; port the
JUnit tests of the classes you port: `find .reference/skinsrestorer -path '*src/test*'`).

This step has **no gameplay**: at its end the plugin loads on the server and logs one line, and
`skins-core` holds the tested pure logic that later steps build on.

## A. Scaffold
A1. Cargo workspace: root package `pumpkin-skins` (`crate-type = ["cdylib"]`, edition 2024,
    version `0.1.0`, `license = "GPL-3.0-only"`), member `crates/skins-core` (lib). Root depends
    on `pumpkin-plugin-api = { git = "https://github.com/Pumpkin-MC/Pumpkin", tag = "0.2.2+26.3-26.60" }`
    and `tracing`. Release profile: `lto = true, opt-level = 3, codegen-units = 1, panic = "abort",
    strip = true`. Both crate roots carry the deny-lints of rule R1. Model the files on
    `~/Documents/Github/WorldInAJar` (`Cargo.toml`, `src/lib.rs` registration,
    `.cargo/config.toml` if present, `rust-toolchain` if present) — read them, do not edit them.
A2. `src/lib.rs`: plugin metadata name `PumpkinSkins`, description, authors, permissions
    `["http.outbound", "fs.read.data", "fs.write.data"]`; `on_load` logs
    `PumpkinSkins <version> enabled` (tracing `info!`), `on_unload` logs `PumpkinSkins <version> unloaded`.
    Nothing else yet.
A3. `scripts/dev.sh` with `test` (native `cargo test --release -p skins-core` — note the workspace
    default target may be wasm: run the core tests for the **host** target explicitly, the way
    WorldInAJar's `scripts/dev.sh test` does), `build` (release wasm), `deploy` (copy the wasm to
    `run/plugins/`), `smoke <seconds>` (boot `run/pumpkin` headless with a console FIFO, feed
    `SMOKE_COMMANDS`, stop it, fail on `ERROR`/panic/trap lines that mention the plugin). Copy the
    approach from WorldInAJar's script. The server binary is NOT in this repo: the script uses
    `run/pumpkin` and, if it is missing, copies it from
    `~/Documents/Github/WorldInAJar/run/pumpkin` (and a default `run/` configuration with
    `ask_permission_confirmation = false`, offline mode, a port from `SMOKE_PORT`, default 25640).
    Rules R11/R12 apply: track the PID, never `pkill`, nothing under `/tmp`.
A4. `README.md` (what it is, GPL-3.0, credit and link to SkinsRestorer, status "work in progress").

## B. Core: property and texture model (spec01 §2, §3)
B1. `SkinProperty { value, signature }`, `SkinVariant { Classic, Slim }`, `SkinType`,
    `SkinIdentifier`, `InputDataResult`, `MojangSkinDataResult`, `MineSkinResponse`, and the other
    API data types of spec01 §2 / spec02 §2 with the exact field names and enum spellings used in
    JSON.
B2. Textures JSON: decode the base64 `value` with a **padding-tolerant** decoder (spec01, fact:
    the bundled `steve` skin has no padding), parse the profile JSON, expose timestamp (ms),
    profile id, profile name, skin URL, variant (`metadata.model == "slim"`), texture hash (the
    last path segment of the URL) exactly like `PropertyUtils` (spec01 §2). Port its tests.
B3. Exceptions of spec01 §3 / spec05 §6 as one error enum that keeps, per variant, the message
    key and arguments the Java exception carries (later steps turn it into chat messages).
B4. The event model of spec01 §6 as plain data (`SkinApplyEvent { player, property, cancelled }`).

## C. Core: validation and utilities (spec03 §3, spec05 §5)
C1. Username validation regex semantics (incl. the empty-string quirk), URL validation, the
    allowed-domain `startsWith` check, `sanitizeSkinInput` (incl. the dead NameMC branch: keep the
    behaviour), skin-name rules used by custom skins.
C2. `UUIDUtils.tryParseUniqueId` incl. the lenient Java `UUID.fromString` forms (`1-2-3-4-5`) and
    undashed 32-hex; UUID formatting (dashed lower-case, undashed); offline UUID
    (`OfflinePlayer:<name>` MD5, version 3) and MD5 name-UUID from bytes (needed for heads).
C3. `hashSha256ToHex`, time helpers and every other helper in spec05 §5 that is pure.
C4. Java `DataOutput`/`DataInput` codec helpers: big-endian ints/longs/shorts, booleans and
    **modified UTF-8** `writeUTF`/`readUTF` (spec05 §4) with tests for NUL, supplementary
    characters and the 65535-byte limit. (Used in step 07; cheap to get right now.)

## D. Core: configuration (spec04, complete)
D1. A typed `Config` covering **all 77 keys** with the exact paths and defaults of spec04 §3–§10.
D2. `Config::parse(yaml_text) -> (Config, ParseReport)`: missing key or wrong type → default
    (spec04 §1.3), integer clamps, enum parsing rules, list handling, `LocaleProperty` (§1.4).
    `ParseReport` says whether the file must be rewritten (missing/invalid keys or migration).
D3. Post-load corrections of spec04 §9.1 as a separate pure function (they are **not** written
    back to the file, as in Java).
D4. Migration: v14 layout, database type, new GUI layout (spec04 §12) — pure function on the
    parsed YAML tree, with a test per moved key.
D5. `Config::render() -> String`: the full `config.yml` with header/footer and the per-key
    comments of spec04 §2 and §11 (hand-written template; values inserted with correct YAML
    quoting). `parse(render(default)) == default` and `render(parse(x))` keeps every valid value.
D6. The extra section `pumpkin:` (PARITY D8): `selfRefresh` (`TRANSFER`|`NOTICE`, default
    `NOTICE` for now), `transferHost` (string, default `""` = use the address the player
    connected with), `transferPort` (int 1..65535, default 25565), `limboWorld` (string, default
    `pumpkinskins_limbo`). Commented in the template; unknown to SkinsRestorer, ignored by it.
D7. YAML library: `yaml-rust2` (pure Rust, builds for wasip2). No `serde_yaml`.

## E. Core: messages (spec07 §3–§8)
E1. `Message` enum with all 190 keys in file order, each with its JSON key, parent
    (`SUCCESS_GENERIC`/`ERROR_GENERIC`/none) and prefix flag exactly as spec07 §3/§7.
E2. Locale repository: load `locale.json` + `locale_<tag>.json` texts (the 60 shipped files are
    embedded with `include_str!` from a copy under `crates/skins-core/locales/` — copy them
    unchanged from `.reference/skinsrestorer/shared/src/main/resources/locales/`), custom
    overrides layered on top, lookup language+region → language → English per key, tag
    normalisation, empty string = message suppressed (spec07 §5, §10).
E3. MiniMessage renderer: parse a MiniMessage string into a `Component` tree (text, colour
    named/hex, bold/italic/underlined/strikethrough/obfuscated, `reset`, `click:<action>:<value>`,
    `hover:show_text:<mm>`, `newline`/`br`, `insertion`, closing tags and `</tag>` auto-close
    rules, escapes `\<`; unknown tags are kept as literal text) with tag resolvers for the
    placeholders the catalogue uses (spec07 §4: unparsed vs parsed vs component placeholders —
    reproduce which placeholders are inserted raw and which are parsed). **First scan all 60
    locale files and list every tag that occurs**; every occurring tag must render. Gradients /
    rainbow / transitions: implement if any shipped locale uses them, otherwise render the inner
    text uncoloured.
E4. The rendering pipeline of spec07 §4: message → parent chain (`<message>` insertion, style
    inheritance) → prefix (`PREFIX_FORMAT`, `messages.disablePrefix`) → `Component`. Output type
    is core's own `Component` (step 03 converts it to a Pumpkin `TextComponent`); also provide
    `Component::to_plain()` and `Component::to_legacy()` (§ codes) for console output and tests.
E5. Tests: every English key renders without leftover `<…>` tags when given its placeholders
    (table-driven from spec07 §7); the four known empty translations are suppressed; a custom
    override wins; parent/prefix nesting for one success, one error and one prefix-less key
    (expected trees written by hand from spec07 §4 examples).

## F. Acceptance
F1. `scripts/dev.sh test` green; at least: all ported Java tests + the tests named above.
F2. `scripts/dev.sh build` and `cargo clippy --release --all-targets` with zero warnings.
F3. `scripts/dev.sh smoke 12` boots the server with the plugin and finds
    `PumpkinSkins 0.1.0 enabled` in the log and no plugin error.
F4. Final report per requirement number, deviations, open questions.
