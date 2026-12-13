# Testing

Automated: `scripts/dev.sh test` (core unit tests), `scripts/dev.sh build`, clippy,
`SMOKE_COMMANDS=$'skinsdebug selftest' scripts/dev.sh smoke 25`,
`BOT_PORT=25642 scripts/bot-test.sh [scenario]` (see `docs/BOT_TESTING.md`). The server is the Pumpkin
release `0.3.0+26.4-26.70` in `run/pumpkin` (plugin API v0.2, Minecraft 26.4). Scratch files go to
`~/.cache/pumpkinskins-scratch/` or `target/`, never `/tmp`.

Real-client checklist (the bot sees packets, not pixels): see the list at the end of
`docs/EXPERIMENTS.md`, plus:

- [ ] `/skins` heads show textures from unsigned profile properties.
- [ ] Applying a skin while riding a boat or horse: the player is remounted afterwards.
- [ ] Offline-mode warning appears once on join for an admin and is dismissable.
- [ ] A Bedrock player joins and keeps its own skin; a stored skin applies.
- [ ] Reload and restart keep skins, history, favourites and cooldowns.
- [ ] `/skin set` with a MineSkin URL on a real server (network).
- [ ] Behind a real Velocity or BungeeCord proxy running SkinsRestorer with `server.proxyMode.detection: ENABLED`:
  `/skin` on the proxy applies the skin on the backend, `/skins` opens the proxy's GUI and its clicks work, the
  skull command gives a head (the bot proves the protocol, not the real proxy).
- [ ] The update check banner and the `OUTDATED` admin message against the real Pumpkin Marketplace (`market.pumpkinmc.org`; the tests and scenarios only use the local stub).
- [ ] (1.1.0) A click in `/skins` that closes the menu: the own inventory can be used at once (the bot proves the
  server side, `gui_close_server`).
- [x] (1.1.0, confirmed with a 26.4 client on 2026-12-13: skin shown, chat not marked) `pumpkin.selfRefresh: RESPAWN`: after `/skin set` the player sees the new skin on themself without
  a reconnect (F5 and first-person arm), stays where they stood, the tab list still shows them once, and their own
  chat messages are not marked as not secure (the bot proves packet order and content, `self_respawn`). It is the
  default since 1.1.1.
- [ ] (1.1.0) The XP bar is right after a skin refresh (round trip), `xp_after_trip` proves the packet.
- [ ] (1.1.0) `advanced.playerHeadChatObjects: true`: "Your skin changed." shows the skin's head (`chat_head`
  proves the component on the wire).
