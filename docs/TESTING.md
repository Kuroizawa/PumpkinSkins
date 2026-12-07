# Testing

Automated: `scripts/dev.sh test` (core unit tests), `scripts/dev.sh build`, clippy,
`SMOKE_COMMANDS=$'skinsdebug selftest' scripts/dev.sh smoke 20`,
`BOT_PORT=25642 scripts/bot-test.sh [scenario]` (see `docs/BOT_TESTING.md`). Scratch files go to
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
- [ ] The update check banner and the `OUTDATED` admin message against the real GitHub release endpoint.
