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
