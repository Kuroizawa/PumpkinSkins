#!/usr/bin/env bash
# Development helper for the PumpkinSkins Pumpkin plugin.
#   scripts/dev.sh test          - native unit tests of the pure crate (skins-core), release profile
#   scripts/dev.sh build         - release build of the wasm plugin
#   scripts/dev.sh deploy        - build + copy the wasm into run/plugins/
#   scripts/dev.sh smoke [secs]  - deploy, boot the server headless on $SMOKE_PORT (default 25640),
#                                  feed console commands from $SMOKE_COMMANDS (newline separated),
#                                  wait, feed $SMOKE_LATE_COMMANDS, stop, and fail if the log
#                                  contains plugin errors/panics.
#   scripts/dev.sh run           - deploy + run the server interactively (needs a TTY)
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
# Keep the builder's home directory out of the binary (panic messages embed source paths).
export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=~"
RUN="$ROOT/run"
WASM="$ROOT/target/wasm32-wasip3/release/pumpkin_skins.wasm"
HOST_TARGET="$(rustc -vV | sed -n 's/^host: //p')"
# The server: the Pumpkin release the plugin API v0.2 build targets (asset pumpkin-X64-Linux).
PUMPKIN_RELEASE="0.3.0+26.4-26.70"
PUMPKIN_SHA256="2faa9a85fe88d8d11769e2d9fd470ca16a649e9d96ca4efbc4be7f8ca9751739"

ensure_run_env() {
  local port="${1:-${SMOKE_PORT:-25640}}"
  mkdir -p "$RUN/plugins"
  if [ ! -x "$RUN/pumpkin" ]; then
    echo "ERROR: $RUN/pumpkin is missing. Download the asset pumpkin-X64-Linux of the Pumpkin release" >&2
    echo "       $PUMPKIN_RELEASE (https://github.com/Pumpkin-MC/Pumpkin/releases) to run/pumpkin" >&2
    echo "       (sha256 $PUMPKIN_SHA256) and make it executable." >&2
    exit 1
  fi
  if ! printf '%s  %s\n' "$PUMPKIN_SHA256" "$RUN/pumpkin" | sha256sum -c --status 2>/dev/null; then
    echo "WARNING: run/pumpkin is not the $PUMPKIN_RELEASE release binary (sha256 differs)" >&2
  fi
  if [ ! -f "$RUN/pumpkin.toml" ]; then
    cat > "$RUN/pumpkin.toml" <<TOML
seed = "1794815997870799855"
default_difficulty = "Normal"
op_permission_level = 4
allow_nether = false
allow_end = false
hardcore = false
tps = 20.0
default_gamemode = "Survival"
force_gamemode = false
scrub_ips = true
use_favicon = true
default_level_name = "world"
allow_chat_reports = false
white_list = false
enforce_whitelist = false
accepts_transfers = true
allow_flight = false
spawn_protection = 0
initial_enabled_packs = ["vanilla"]
initial_disabled_packs = []

[logging]
enabled = true
level = "info"
threads = false
thread_ids = false
target = false
color = true
timestamp = true
timestamp_format = "[hour]:[minute]:[second]"
file = "latest.log"

[world]
lighting = "default"
autosave_ticks = 6000

[world.chunk]
type = "pump"

[networking.query]
enabled = false
address = "0.0.0.0:${port}"

[networking.management]
enabled = false
address = "127.0.0.1:25585"
secret = ""
allowed_origins = []
status_heartbeat_interval = 0

[networking.lan_broadcast]
enabled = false

[networking.java]
enabled = true
address = "0.0.0.0:${port}"
encryption = false
online_mode = false
max_players = 100
view_distance = 8
simulation_distance = 6
keep_alive_time = 15
motd = "PumpkinSkins test server"

[networking.bedrock]
enabled = false
online_mode = false
max_players = 100
view_distance = 8
simulation_distance = 6
motd = "PumpkinSkins test server"

[commands]
use_console = true
use_tty = false
log_console = true
broadcast_console_to_ops = true
default_op_level = 0

[player_data]
save_player_data = true
save_player_cron_interval = 300

[plugins]
enabled = true
hot_reload = false
ask_permission_confirmation = false
allow_unsigned = true
allowed_permissions = []
blocked_permissions = []
inherit_env = false
loopback_only = false
verify_signatures = false

[update_checker]
enabled = false
notify_ops_on_join = false
connect_timeout = 5000
read_timeout = 5000

[telemetry]
enabled = false
endpoint = "https://market.pumpkinmc.org/api/v1/rest/telemetry/heartbeat"
interval_secs = 300
public = false
TOML
  else
    # Keep Java listener address synced with SMOKE_PORT without touching other settings.
    python3 -c '
import re, sys
path, port = sys.argv[1], sys.argv[2]
with open(path, "r", encoding="utf-8") as f:
    text = f.read()
def repl(m):
    return re.sub(r"address\s*=\s*\"[^\"]+\"", f"address = \"0.0.0.0:{port}\"", m.group(0), count=1)
new_text = re.sub(r"\[networking\.java\][^\[]*", repl, text, count=1)
if new_text != text:
    with open(path, "w", encoding="utf-8") as f:
        f.write(new_text)
' "$RUN/pumpkin.toml" "$port"
  fi
}

cmd="${1:-}"; shift || true
case "$cmd" in
  test)
    cd "$ROOT" && cargo test --release -p skins-core --target "$HOST_TARGET" "$@"
    ;;
  build)
    cd "$ROOT" && cargo build --release
    ;;
  deploy)
    cd "$ROOT" && cargo build --release
    mkdir -p "$RUN/plugins" && cp "$WASM" "$RUN/plugins/pumpkin_skins.wasm"
    echo "deployed $(stat -c %s "$WASM") bytes -> run/plugins/pumpkin_skins.wasm"
    ;;
  smoke)
    secs="${1:-12}"
    port="${SMOKE_PORT:-25640}"
    "$0" deploy
    ensure_run_env "$port"
    cd "$RUN"
    log="$RUN/smoke.log"
    fifo="$RUN/.smoke.fifo"
    rm -f "$fifo"
    mkfifo "$fifo"

    server_pid=""
    feeder_pid=""
    cleanup() {
      if [ -n "$feeder_pid" ] && kill -0 "$feeder_pid" 2>/dev/null; then
        kill "$feeder_pid" 2>/dev/null || true
      fi
      if [ -n "$server_pid" ] && kill -0 "$server_pid" 2>/dev/null; then
        kill -INT "$server_pid" 2>/dev/null || true
        for _ in 1 2 3 4 5; do
          kill -0 "$server_pid" 2>/dev/null || break
          sleep 1
        done
        if kill -0 "$server_pid" 2>/dev/null; then
          kill -TERM "$server_pid" 2>/dev/null || true
        fi
      fi
      rm -f "$fifo"
    }
    trap cleanup EXIT

    ./pumpkin < "$fifo" > "$log" 2>&1 &
    server_pid=$!

    (
      sleep 4
      if [ -n "${SMOKE_COMMANDS:-}" ]; then
        printf '%s\n' "$SMOKE_COMMANDS"
      fi
      sleep "$secs"
      if [ -n "${SMOKE_LATE_COMMANDS:-}" ]; then
        printf '%s\n' "$SMOKE_LATE_COMMANDS"
      fi
      sleep 1
      printf 'stop\n'
      sleep 5
    ) > "$fifo" &
    feeder_pid=$!

    deadline=$(( $(date +%s) + secs + 30 ))
    while kill -0 "$server_pid" 2>/dev/null; do
      if [ "$(date +%s)" -ge "$deadline" ]; then
        kill -INT "$server_pid" 2>/dev/null || true
        sleep 2
        if kill -0 "$server_pid" 2>/dev/null; then
          kill -TERM "$server_pid" 2>/dev/null || true
        fi
        break
      fi
      sleep 1
    done
    wait "$server_pid" 2>/dev/null || true
    wait "$feeder_pid" 2>/dev/null || true
    server_pid=""
    feeder_pid=""
    rm -f "$fifo"

    sed -i 's/\x1b\[[0-9;]*m//g' "$log"
    grep -E 'PumpkinSkins|pumpkin_skins' "$log" || true
    version="$(sed -n 's/^version = "\(.*\)"$/\1/p' "$ROOT/Cargo.toml" | head -1)"
    if ! grep -q "PumpkinSkins ${version} enabled" "$log"; then
      echo "SMOKE FAIL: expected 'PumpkinSkins ${version} enabled' in run/smoke.log"
      tail -40 "$log"
      exit 1
    fi
    if grep -E -i 'panicked|wasm trap|wasm backtrace|unreachable|SELFTEST FAIL' "$log"; then
      echo "SMOKE FAIL: panic/trap in run/smoke.log"
      exit 1
    fi
    if grep -E ' ERROR ' "$log" | grep -E -i 'PumpkinSkins|pumpkin_skins|plugin'; then
      echo "SMOKE FAIL: plugin ERROR in run/smoke.log"
      exit 1
    fi
    echo "SMOKE OK (port ${port}, full log: run/smoke.log)"
    ;;
  run)
    port="${SMOKE_PORT:-25640}"
    "$0" deploy
    ensure_run_env "$port"
    cd "$RUN" && exec ./pumpkin
    ;;
  *)
    sed -n '2,10p' "$0"; exit 2
    ;;
esac
