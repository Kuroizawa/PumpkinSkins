# Step 03 experiments (feasibility section 11)

Run on the Pumpkin nightly in `run/`, with the headless bot (`scripts/bot-test.sh`) and
`skinsdebug selftest`. The bot is a protocol client: it sees packets, not pixels.

| # | Experiment | Result | Evidence |
|---|---|---|---|
| 1 | Login with a stored skin | **PASS (server side)**: the stored property is set in `PlayerLoginEvent`; the joining client's own tab entry carries it in the first player-info packet. Whether the joiner SEES it in F5 needs a real client. | `login_stored_skin`: `LOGIN-APPLY` log, `expect_skin` on the bot's own entry. |
| 2 | Transfer to the same server | **PASS**: Transfer packet to `127.0.0.1:BOT_PORT`, the bot reconnects with the transfer intent, no duplicate-login kick (offline mode; online mode untested), leave and join messages hidden, skin applied before the join. | `self_transfer`; log lines `TRANSFER ... hidden`, `transfersDone=1`. |
| 3 | World round trip | **PASS for viewers**: the viewer gets REMOVE then a fresh ADD carrying the new value; the target returns to its origin. Client survival of two quick dimension changes, XP bar, effect icons, riders: needs a real client (XP/effects are re-sent by the plugin). | `set_refresh_others`, `other_world_hygiene`, `tripsDone=1`. |
| 4 | Stale-entry hygiene | **PARTIAL**: a viewer in the overworld receives REMOVE for a target parked in the limbo world, then ADD. The "with and without our REMOVE" comparison was not run (cannot tell our packet from the world change's own). | `other_world_hygiene`. |
| 5 | wasi:http from a v0.1 guest | **PASS**: HTTPS GET and signed profile lookup against Mojang work; the pollable MUST be polled for the future to resolve (a bare `future.get()` waits forever). MineSkin not contacted (not allowed in automated tests); bodies over 64 KiB not exercised (cap is 2 MiB in the driver). | selftest `mojang_https_get OK status=404`, `mojang_profile_lookup OK signed=true`; `set_notch_signed`. |
| 6 | Signed vs unsigned | **Server side PASS**: both are delivered to viewers verbatim (`unsigned`, 408-char signed value). Whether a client renders an unsigned value or falls back to the default skin needs a real client. | `unsigned_value`, `set_notch_signed`. |
| 7 | Head in GUI | **PASS (server side), plan 05**: a 6-row `Gui` carries `player_head` items with the `profile` component (unsigned `textures` property, id = MD5 UUID of the hash), custom name, lore and `enchantment_glint_override`; the bot receives all of them. Whether the vanilla client renders the textured head from an unsigned property needs a real client. | `gui_select`, `gui_favourite` (`glint`), `gui_permission_locked` (lock texture). |

Selftest: `SELFTEST DONE ok=12 fail=0 skip=0`. Tick cost of the plugin: max 5 us in the smoke run.

## Default for `pumpkin.selfRefresh`

**`RESPAWN`** since 1.1.1 (confirmed with a real 26.4 client: the own skin is drawn after the round trip and the
player's chat is not marked as not secure). Up to 1.1.0 it was **`TRANSFER`** (owner decision). `TRANSFER` works end to end and hides the leave/join messages. Preconditions:
`accepts_transfers = true` (the Pumpkin default), a reachable host and port. The host is the address
the client connected with, or `pumpkin.transferHost`; the port is `pumpkin.transferPort` (the server
does not tell plugins the handshake port). Without a usable host a player gets the `NOTICE` refresh
and the log carries one warning. A player is not transferred twice within 60 s. Set `NOTICE` for
proxies or any setup where a transfer cannot work.

## Manual checklist for the owner (real Minecraft client)
- [ ] After login with a stored skin: F5 shows the stored skin on yourself.
- [ ] NOTICE: after `skinsdebug set`, others see the new skin at once; yourself still the old one until you reconnect, and the notice message appears.
- [ ] Default config (no `pumpkin:` keys, connected by host name and the server on 25565, or `pumpkin.transferPort` set): a skin change transfers once.
- [ ] TRANSFER: reconnects once, no flicker loop, no "duplicate login", new skin on yourself, no join/leave line in chat.
- [ ] Unsigned value: others see it, or the default skin (note which).
- [ ] Round trip: no visible glitch, XP bar and effect icons intact, riding player is handled.
- [ ] Online mode (`online_mode = true`) with TRANSFER.
- [ ] Bedrock viewer (expected: sees the original skin).
