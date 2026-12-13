# Bot testing

`tools/skins-bot` is a headless Java-protocol client (a copy of the WorldInAJar bot, extended with
player-info add/remove decoding, the Transfer packet and the steps `expect_skin`,
`expect_player_info_remove`, `expect_no_player_info_remove`, `follow_transfer`). It speaks Minecraft
26.4 (protocol 778) through Pumpkin's own protocol crates at the server release we run
(`0.3.0+26.4-26.70`); on 26.4 compression is switched on only after the login acknowledgement.

    BOT_PORT=25642 scripts/bot-test.sh [--no-build] [-v] [scenario...]

Each scenario gets a fresh throwaway server in `target/bot-server/` (offline mode, port `BOT_PORT`).
`# config: api.fetchRecommendedSkins=false` header lines become nested YAML in the plugin's
`config.yml`; `pumpkin.transferPort` keeps its default 0 (the server's own port, since 1.1.0) unless a scenario sets
it. `pumpkin.selfRefresh` defaults to `RESPAWN` (since 1.1.1; the transfer scenarios set `TRANSFER`): scenarios
that do not want the own refresh set `# config: pumpkin.selfRefresh=NOTICE`. A `<name>.bot2` file is played by a
second bot `SkinsBot2` at the same time; both sync through chat (`console tellraw @a "TOKEN"` /
`expect_chat TOKEN`). Skins are injected offline with `skinsdebug setraw <player> <value> [signature]`.
Every scenario runs against the local stub (below); none contacts a real service.

Scenarios: `login_stored_skin`, `set_refresh_others` (+bot2), `other_world_hygiene` (+bot2),
`self_transfer`, `unsigned_value` (+bot2), `set_notch_signed` (+bot2).

Plan 04 (commands): `skin_set_custom` (+bot2), `skin_clear`, `skin_cooldown`, `skin_permissions`,
`skin_undo_history_favourite`, `skin_url_denied`, `sr_info_drop`, `skull_give` (checks the `profile`
component of the head), `skin_selector`, `commands_disabled`. `# config:` header keys may be nested
to any depth. `skin_clear`, `skin_selector` and `sr_info_drop` do a name lookup (answered by the stub).

Plan 05 (GUI): the window steps `expect_window <title> [timeout]`, `expect_window_slot <slot> <text|empty>`
(the text is a substring of the item description: key, name, lore, `profile=[textures=...]`, `glint`),
`click_window <slot> [button] [mode]` (mode 1 = shift, 2 = hotbar swap, 3 = middle, 4 = drop, 5 = drag
with button 0/1/2 and slot -999 for start/end, 6 = double click), `close_window` (Esc: sends Close
Container) and `expect_no_window` (a Close Container from the server arrived). Scenarios: `gui_open`,
`gui_select` (+bot2), `gui_pages` (76 custom skins), `gui_page_bug` (the kept page-boundary bug,
recommendations fixture `gui_recs_30.json`), `gui_recommendations`, `gui_favourite`, `gui_history`,
`gui_clear` (name lookup, stub), `gui_no_steal`, `gui_permission_locked` (+bot2, per-skin permissions),
`gui_disabled`. Custom skins are seeded with `skinsdebug setraw` (which itself creates the custom skin
`raw_<name>`, so it shows up in the GUI) + `sr createcustom` + `sr setcustomname`; the recommendations
feed is kept offline with `api.fetchRecommendedSkins=false` or `advanced.noConnections=true`.
The stale-close issue measured on API v0.1 (`docs/port/findings/gui_stale_close.scn.txt`) is fixed in 1.1.0 and
in the suite as `gui_close_server`.

## Plugin-to-plugin scenarios (plan 06)

`# plugins:` header entries under `examples/` are built on demand by `scripts/bot-test.sh`
(`api_ipc.scn` uses `examples/skins-api-consumer`). In `console` lines JSON needs `\"` for quotes
and `} }` instead of `}}` (the parser rejects doubled braces). `offline_warning.scn` checks the
offline-mode warning on join; scenarios that assert on chat silence disable it with
`# config: login.offlineModeWarning.enabled=false`.

## Plan 06: commands, network failures, load, reload, proxy, update check

Further header lines: `# address: <text>` (the handshake address the bot sends; a text that is no host name makes
TRANSFER fall back to NOTICE), `# allow-log: <text>` (server log lines containing it are not plugin errors),
`# stub: on` (see below).

New steps: `tab_complete <text>` (`<sp>` = a trailing space) and `expect_suggestions <text|!text>...` (every entry must,
or with `!` must not, be among the suggestions of the last completion; `=none` = empty list), `swarm <count> <spread-s> <hold-s> [prefix]` +
`expect_swarm <min> [timeout]` (extra bots log in), `payload <channel> <hex|@file>` / `expect_payload` /
`expect_no_payload` (plugin messages; the bot plays a proxy), `expect_log_count <text> <min>`, `expect_log_max <prefix>
<max>` (a number after the prefix in the server log is at most max), `set_config <leaf>=<value>`, `expect_file`,
`expect_no_file`, `expect_file_contains`, `stub <mode>` / `stub <host> <mode>` / `stub reset`, `stub_mark`,
`expect_stub`, `expect_no_stub`, `expect_stub_count`. A companion `<name>.phase2` is played after a clean stop and a
restart of the server on the same data folder.

Scenarios: `cmd_url_stub` (`/skin search|edit|upload|url|set <url>`, `/skull url`, `/sr createcustom <name> <url>`,
`/sr setcustomname`, `/sr applyskin`), `cmd_purgeolddata` (seeded player files, only the old ones go),
`cmd_random`, `cmd_random_none`, `tab_complete` (`/skin`, `/sr`, `/skull`), `self_transfer` (default config),
`self_notice`, `self_transfer_nohost`, `net_failures`, `net_midrequest`, `load_50_logins`, `reload_restart`
(+ `.phase2`), `proxy_mode`, `proxy_marker_file`, `proxy_off`, `update_check`, `update_check_off`, and since 1.1.2 `update_check_none`, `update_check_lagging`,
`update_check_fail`, `update_check_noautoupdate` (the marketplace's answers: newer, none, a lagging listing, an unknown plugin;
`noautoupdate.txt`).

The header `# stub-mode: <host>=<mode>` sets a stub mode before the server boots (for what happens at start-up, like the
update check). Besides the generic modes the stub has some that only `market.pumpkinmc.org` knows: `current` (no update),
`lagging` (`update_available: true` with a version older than the plugin's), `unknownplugin` (the real 404 with its
plain-text body), `badrequest` (400), `nofields` (`{}`). Its log lines carry the query string of that host.

## Plan 07 (API v0.2, 1.1.0)

New steps: `expect_self_refresh <substring> [timeout]` (after the last `mark`: a player-info REMOVE of the bot itself,
then an ADD of the bot whose `textures` value contains the substring, then a Respawn, in this order) and
`expect_xp <level> [timeout]` (a Set Experience packet with that level after the last `mark`). `{port}` in a step is
the server port. A player head in a chat message (vanilla's `player` object) is shown as
` [head:<textures value> signed=<bool>]` after the message text, so `expect_chat` can match it.

Scenarios: `self_respawn` (+bot2, `pumpkin.selfRefresh: RESPAWN`), `xp_after_trip`, `gui_close_server`,
`self_transfer_ownport` (`transferPort: 0`), `chat_head`, `chat_head_off`.

### The local stub and the test-only host map (never talks to a real service)

`tools/stub/stub.py` answers every web service the plugin contacts (Mojang, Eclipse, Ely.by, MineSkin, the
recommendations feed, the Pumpkin Marketplace's `check-update`). `scripts/bot-test.sh` starts it on `127.0.0.1:BOT_STUB_PORT` (default 25643)
for **every** scenario (since 1.1.0; `# stub: on` only documents that a scenario depends on the stub's answers)
and stops it by PID afterwards. Like the real services, it knows no account for the names `nobody*` and the test
bots `SkinsBot*`. It answers per host in a "mode" (`ok 500 429 429nr 404
204 empty truncated wrongtype garbage redirect big slow hang drop`), switched by the `stub` step.

To reach it the HTTP driver has a **test-only host map** (`src/http.rs`, `parse_hostmap`). It is off unless the plugin's
data folder contains the file `DEBUG-HTTP-HOSTMAP-TEST-ONLY.txt` (lines `host=port`), which nothing but the harness
writes; the plugin logs a `TEST ONLY` warning when it finds it. A mapped host is requested as plain HTTP from
`127.0.0.1:<port>` only (path `/<host>/<path>`), never from another address, and an unmapped host is unaffected.
Do not create that file in a production data folder.

Real-network checks are only the selftest's read-only `mojang_https_get` and `mojang_profile_lookup`
(`skinsdebug selftest`), which SKIP on transport errors. The update check has none: since 1.1.2 the selftest's
`update_check_decision` uses canned answers, and nothing in the tests or scenarios contacts `market.pumpkinmc.org`. The scenarios that looked names up
at Mojang up to 1.0.2 (`set_notch_signed`, `skin_clear`, `skin_selector`, `sr_info_drop`, `gui_clear`) get the
stub's answers. Uploads (MineSkin) are only ever sent to the stub.
