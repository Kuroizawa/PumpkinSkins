# PumpkinSkins

**Status:** Work in progress.

PumpkinSkins is a skin management plugin for [Pumpkin MC](https://github.com/Pumpkin-MC/Pumpkin)
written in Rust and compiled to WebAssembly (`wasm32-wasip2`).

## Credit & Licence

PumpkinSkins is a port of [SkinsRestorer](https://github.com/SkinsRestorer/SkinsRestorer)
(by the SkinsRestorer Team, licensed under GPL-3.0) to Pumpkin MC's plugin API.

This project is licensed under the **GNU General Public License v3.0** (`GPL-3.0-only`).
See [LICENSE](LICENSE) for the full licence text.

## Development

- `scripts/dev.sh test` — run native unit tests for `skins-core`
- `scripts/dev.sh build` — build the release WASM plugin (`target/wasm32-wasip2/release/pumpkin_skins.wasm`)
- `scripts/dev.sh deploy` — build and copy the plugin into `run/plugins/`
- `scripts/dev.sh smoke [seconds]` — boot a headless local Pumpkin server on `SMOKE_PORT` (default `25640`) and verify the plugin loads cleanly
