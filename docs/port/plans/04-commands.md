# Plan 04 — commands: `/skin`, `/sr`, `/skull`

Read first: `AGENTS.md`, both skills (Pumpkin skill: `references/items-gui-commands-permissions.md`
completely — command tree API, argument types and their traps, suggestions, permissions),
`docs/port/PARITY.md` (D2, D3, D7, D8, D13, D14 and "Config keys on Pumpkin"),
`docs/EXPERIMENTS.md`.
Specs: `docs/port/java-spec/06-commands.md` (**all of it** — it is the specification of this
step; §2.2 "Execution pipeline order (port this exactly)" and §7 "Parsing and dispatch details a
re-implementation must match" are normative), `07-subjects-permissions-messages.md` §1–§2,
`09-platform-login-apply.md` §6–§7 (skulls, sound), `03-connections.md` §9–§10 (status, dump).
Existing code: core (config, messages, storage, connections, refresh) and plugin (`src/`:
boot, state, tick, jobs, http, apply, listener, msg/text, debugcmd, selftest).

## A. Core: command logic without the host (`crates/skins-core/src/commands/`)
A1. A tokenizer/dispatcher that reproduces Cloud's behaviour as specified in spec06 §2 and §7:
    literal-beats-argument, aliases, quoted strings, greedy vs single arguments, the short forms
    `/skin <skinName> [<selector>]`, optional trailing arguments, the exact error messages of
    spec06 §2.4 (invalid syntax, invalid argument, no permission, wrong sender type), and
    suggestion lists per position (spec06 §3.4, §5.4 and each command's section).
    Input: sender description (console / player uuid+name / permissions lookup closure), raw
    argument string. Output: `Parsed { command: CommandId, args }` or the error to show.
    The Pumpkin command tree (C1) only feeds raw text into this; **all** parsing decisions live
    here so they are unit-testable against the spec's tables.
A2. Player selector (spec06 §5): parse and resolve against an injected list of online players
    (name, uuid), incl. `UUIDUtils.tryParseUniqueId` forms, the `@a`-style selectors exactly as
    Java supports them, permission for targeting others, error texts.
A3. Permissions (PARITY D3; spec06 §6, spec07 §2): one table `Permission { node (PumpkinSkins:…),
    java_node (skinsrestorer.…), default: Everyone|Op|None }` covering every node incl. the
    dynamic `skin.<name>` family; `canSetSkin` in the exact check order of spec06 (4.9): per-skin
    permission with the consent string, disabled skins + bypass, URL permission, allowed-domain
    `startsWith`.
A4. Cooldowns (spec06 §2.6): groups, when the success / error cooldown is written, bypass,
    console exemption — as a pure decision function over the existing cooldown store.
A5. Help generation (spec06 §3): root help, query help, the custom `/skin` help, with the exact
    layout Cloud's `MinecraftHelp` produces as described in §3.3 (as close as the description
    allows; list what was approximated).
A6. Every command of spec06 §4.1–§4.37 as a **handler state machine** in core where it is pure
    (decide → storage/connection machine → messages), returning effects for the plugin to
    perform: `Send(message, placeholders)`, `Apply(player, property)`, `Sound(player)`,
    `GiveHead(player, …)`, `OpenGui(…)`, `Store…`. Same message keys, same order, same error
    mapping as Java. Commands: `/skin` (help, short set, clear|reset, random, search, edit,
    upload, set|select, url, update|refresh, undo|revert, history, favourite, favourites,
    menu|gui, notification), `/skins`, `/sr` (help, reload, docs permissions, status,
    drop|remove player|skin, info|props|lookup player|skin, applyskin, createcustom,
    setcustomname, purgeolddata, dump), `/skull` (help, short form, random, get|give, url).
A7. Tests: a table-driven test per command section of spec06 §4 (inputs → effects/messages),
    the dispatch quirks of §7 and §9 each as a named test, selector tests, permission-default
    tests, cooldown tests.

## B. Plugin glue
B1. Register `/skin`, `/skins`, `/sr` (alias `skinsrestorer`), `/skull` honouring
    `commands.disableSkinCommand` / `disableSkullCommand` / `disableGUICommand` (read at start,
    spec06 §4.0) and the proxy-mode restriction (spec06 §4.32: only `/sr` help/status/dump when
    the plugin runs as a proxy backend — keep the code path, it is unreachable until proxy mode
    exists). Use the argument shapes the skill says are safe (greedy string root argument +
    core parsing; suggestions through the API the skill documents). Aliases as real aliases.
B2. Register every permission node with its default (skill: unregistered nodes are false even
    for ops). Dynamic `skin.<name>` nodes: register on demand for custom skins that exist and for
    names in config lists, and document the limitation (a node cannot be granted before it is
    registered, if that is what the API implies — verify in the skill/WIT).
B3. Effect executor: runs the core effects with host calls: messages in the sender's locale,
    apply (existing `apply.rs`), sound (existing), `/skull` head item (profile component bytes
    as feasibility §5; give to inventory, drop if full exactly as Java does — spec06 §4.36),
    `/sr reload` (re-read config + locales, same things Java reloads and nothing more),
    `/sr status` and `/sr dump` through the HTTP jobs, `/sr purgeolddata` as a budgeted job.
B4. `/skins`, `/skin menu|gui` and anything that opens the GUI: effect `OpenGui` is emitted by
    core; the executor answers with a temporary plain message "GUI arrives in the next step"
    (English, not from the locale files) until step 06 replaces it.
B5. `skinsdebug` stays (console-only) but `set/clear/apply` now call the same core handlers.
B6. All command work that needs the network answers asynchronously through the job system; a
    player who left before the answer gets nothing; console keeps working.

## C. Tests on the server
C1. Selftest additions: permission table registered; a console `/sr status` (NETWORK → SKIP on
    transport failure) and `/sr reload`; `/skin` help renders.
C2. Bot scenarios (`tools/skins-bot/scenarios/`, offline variants with `skinsdebug setraw` where
    the network would be needed): `skin_set_custom` (createcustom via console, `/skin set`,
    chat messages verbatim, other bot sees the new value), `skin_clear`, `skin_cooldown`
    (second command within the cooldown is refused with the Java message; op bypass),
    `skin_permissions` (non-op: `/sr reload` refused with the Java text; `/skin set` on another
    player refused), `skin_undo_history_favourite`, `skin_url_denied` (URL without permission /
    domain not allowed), `sr_info_drop`, `skull_give` (head item with the profile component in
    the inventory), `skin_selector` (name, uuid, undashed uuid, unknown player error text),
    `commands_disabled` (config `commands.disableSkinCommand=true` → unknown command).

## D. Acceptance
D1. `scripts/dev.sh test`, build, both clippy runs: green / zero warnings.
D2. `SMOKE_COMMANDS=$'skinsdebug selftest' scripts/dev.sh smoke 20` → `fail=0`.
D3. All bot scenarios (old and new) green (`BOT_PORT=25642`).
D4. Final report: per requirement; a table of all commands (spec06 §4.38) with "ported /
    approximated (what) / deferred (why)"; deviations; what a real client must confirm.
