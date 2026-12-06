# Plan 05 — the skins GUI and the recommendations feed

Read first: `AGENTS.md`, both skills (Pumpkin skill: `references/items-gui-commands-permissions.md`
completely — inventory/GUI API, click events, item components, what cannot be cancelled),
`docs/port/PARITY.md` (decisions on the GUI, the kept page bug, "Open questions"),
`docs/EXPERIMENTS.md`.
Specs: `docs/port/java-spec/08-gui.md` (**all of it** is the specification of this step; §3, §4,
§5.3–§5.4, §6 and §9 are normative; §8 is advice), `06-commands.md` (the GUI entry points:
`/skins`, `/skin menu|gui`, the commands the click actions run), `07-…` (messages, permissions
for per-skin entries), `03-connections.md` (the shared HTTP client rules the feed uses).
Existing code: `crates/skins-core/src/commands/*` (the `OpenGui` effect and the handlers the
click actions must reuse), `src/commands.rs` (executor), `src/jobs.rs`, `src/http.rs`,
`src/complete.rs`, storage in core.

## A. Core (`crates/skins-core/src/gui/`, `…/connections/recommendations.rs`)
A1. Data model of spec08 §2: `PageType`, `ClickEventType`, `SRInventory` (rows, title, slot →
    item), item description (material, display name, lore, skull hash/property, enchant glow),
    actions (§2.4) and entries (§2.5) — platform-neutral.
A2. Page assembly exactly as §3: the data sources and their order/indices/enabled flags (§3.1),
    `getGUIPage` incl. the offset/limit arithmetic and the **page bug that PARITY says to keep**
    (§3.2, §9), entry decoration (§3.5: lore lines, favourite star, "selected" marking,
    permission-locked entries), history and favourites sources (§3.4).
A3. Layout exactly as §4 (`SharedGUI.createGUIPage`): slot numbers, filler panes, navigation
    buttons and when each is present, page-type buttons, titles and every message key.
A4. Click handling (§5.3–§5.4): which click types do what per slot kind, the action list a click
    produces, and `GUIActionListener.handle` as a pure function returning the same effects the
    command handlers return (set skin, clear, favourite toggle, open page, close) — reuse the
    step-04 handlers, do not duplicate their logic.
A5. Recommendations (§3.3): `RecommendationsState` as a sans-IO machine over the existing
    `HttpStep`/`HttpEvent` types: the start-up sequence (disabled flag, `recommendations.json`
    load, validity rules, error/warning texts), the fetch, the refresh schedule and its timing,
    writing the file, the count and the id→skin lookup, `sr-recommendation-<id>` storage
    behaviour. Same log messages as Java.
A6. Tests: page arithmetic for every page type incl. the kept bug (named test quoting §9),
    layout snapshot tests (slot → item kind) for first/middle/last/empty pages, decoration
    cases, each click path, the recommendations machine (file present/invalid/missing, non-200,
    disabled, schedule).

## B. Plugin
B1. Renderer `src/gui.rs`: `SRInventory` → a Pumpkin inventory window with the API the skill
    documents (chest of the right row count, title component, items with name/lore/profile
    component as the `/skull` code already builds; glow as Java does it or the closest
    component). Open it for the `OpenGui` effect — remove the temporary "GUI arrives in the next
    step" notice.
B2. Clicks: handle the inventory click event; the player must never be able to take, move,
    shift-click, hotbar-swap, drag or drop an item of the GUI, nor put own items in. Check what
    the pinned API lets a plugin cancel; where a click cannot be cancelled, restore the window
    (re-send contents / cursor) the same tick and list it as a deviation. Track open GUIs per
    player (page, type) in plugin state; forget on close, quit and plugin unload.
B3. Run the click's effects through the existing executor (same cooldown/permission path as the
    commands, as Java does — see §5.4 for which checks apply to GUI actions).
B4. Recommendations: start the machine at plugin start, drive it from the job system and the
    tick timer, persist `recommendations.json` in the data folder; `/sr reload` behaviour as
    Java (does it restart the feed? follow the spec).
B5. Bedrock/forms branch of §1 if present: keep the decision code path, unreachable when
    Bedrock players cannot be detected; list it.

## C. Tests on the server
C1. Bot: extend `tools/skins-bot` if needed with `expect_window <title-substring> <rows>`,
    `expect_window_slot <slot> <item> [name-substring]`, `click_window <slot> [left|right|shift]`,
    `close_window`, `expect_no_window` (look at what the harness already has first).
C2. Scenarios (offline, custom skins seeded through the console):
    `gui_open` (`/skins` opens, title, filler and navigation slots as §4),
    `gui_select` (click a custom skin head → window closes as Java does, chat message, bot2 sees
    the new skin value),
    `gui_pages` (enough custom skins for 3 pages; next/previous; the kept bug is observable as
    the spec describes),
    `gui_favourite` (the click type that toggles favourite; favourites page shows it),
    `gui_history` (history page after two sets),
    `gui_clear` (the clear/reset button),
    `gui_no_steal` (shift-click, drag, hotbar swap and drop on a GUI item leave the player's
    inventory empty and the window intact),
    `gui_permission_locked` (non-op with per-skin permissions on: entry shown/hidden as Java),
    `gui_disabled` (`commands.disableGUICommand=true`).
C3. Selftest: page assembly on the live storage; recommendations machine start with the feed
    disabled and with a seeded `recommendations.json`.

## D. Acceptance
D1. `scripts/dev.sh test`, build, both clippy runs: green / zero warnings.
D2. `SMOKE_COMMANDS=$'skinsdebug selftest' scripts/dev.sh smoke 20` → `fail=0`.
D3. All bot scenarios (old and new) green (`BOT_PORT=25642 scripts/bot-test.sh`).
D4. Final report: per requirement; deviations; what only a real client can confirm.
