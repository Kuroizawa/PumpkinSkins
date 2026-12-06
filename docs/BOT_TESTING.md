# Bot testing

`tools/skins-bot` is a headless Java-protocol client (a copy of the WorldInAJar bot, extended with
player-info add/remove decoding, the Transfer packet and the steps `expect_skin`,
`expect_player_info_remove`, `expect_no_player_info_remove`, `follow_transfer`).

    BOT_PORT=25642 scripts/bot-test.sh [--no-build] [-v] [scenario...]

Each scenario gets a fresh throwaway server in `target/bot-server/` (offline mode, port `BOT_PORT`).
`# config: pumpkin.selfRefresh=TRANSFER` header lines become nested YAML in the plugin's
`config.yml`; `pumpkin.transferPort` is always the bot port. A `<name>.bot2` file is played by a
second bot `SkinsBot2` at the same time; both sync through chat (`console tellraw @a "TOKEN"` /
`expect_chat TOKEN`). Skins are injected offline with `skinsdebug setraw <player> <value> [signature]`;
`set_notch_signed` is the only scenario that uses the network (Mojang, name `Notch`).

Scenarios: `login_stored_skin`, `set_refresh_others` (+bot2), `other_world_hygiene` (+bot2),
`self_transfer`, `unsigned_value` (+bot2), `set_notch_signed` (+bot2).

Plan 04 (commands): `skin_set_custom` (+bot2), `skin_clear`, `skin_cooldown`, `skin_permissions`,
`skin_undo_history_favourite`, `skin_url_denied`, `sr_info_drop`, `skull_give` (checks the `profile`
component of the head), `skin_selector`, `commands_disabled`. `# config:` header keys may be nested
to any depth. `skin_clear`, `skin_selector` and `sr_info_drop` use the network (Mojang) for a name lookup.

Plan 05 (GUI): the window steps `expect_window <title> [timeout]`, `expect_window_slot <slot> <text|empty>`
(the text is a substring of the item description: key, name, lore, `profile=[textures=...]`, `glint`),
`click_window <slot> [button] [mode]` (mode 1 = shift, 2 = hotbar swap, 3 = middle, 4 = drop, 5 = drag
with button 0/1/2 and slot -999 for start/end, 6 = double click), `close_window` (Esc: sends Close
Container) and `expect_no_window` (a Close Container from the server arrived). Scenarios: `gui_open`,
`gui_select` (+bot2), `gui_pages` (76 custom skins), `gui_page_bug` (the kept page-boundary bug,
recommendations fixture `gui_recs_30.json`), `gui_recommendations`, `gui_favourite`, `gui_history`,
`gui_clear` (network: Mojang), `gui_no_steal`, `gui_permission_locked` (+bot2, per-skin permissions),
`gui_disabled`. Custom skins are seeded with `skinsdebug setraw` (which itself creates the custom skin
`raw_<name>`, so it shows up in the GUI) + `sr createcustom` + `sr setcustomname`; the recommendations
feed is kept offline with `api.fetchRecommendedSkins=false` or `advanced.noConnections=true`.
Known issue measured, not in the suite: `docs/port/findings/gui_stale_close.scn.txt`.

## Plugin-to-plugin scenarios (plan 06)

`# plugins:` header entries under `examples/` are built on demand by `scripts/bot-test.sh`
(`api_ipc.scn` uses `examples/skins-api-consumer`). In `console` lines JSON needs `\"` for quotes
and `} }` instead of `}}` (the parser rejects doubled braces). `offline_warning.scn` checks the
offline-mode warning on join; scenarios that assert on chat silence disable it with
`# config: login.offlineModeWarning.enabled=false`.
