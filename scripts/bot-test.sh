#!/usr/bin/env bash
# In-game integration tests with a headless bot player (tools/skins-bot, docs/BOT_TESTING.md).
#   scripts/bot-test.sh [options] [scenario...]
#     scenario   name or path of a .scn file (default: every tools/skins-bot/scenarios/*.scn)
#     --no-build reuse the last plugin wasm and bot binary
#     -v         echo the bot transcript live to stderr
#     A scenario <name>.scn may have a companion <name>.bot2: a second bot "<BOT_NAME>2" plays it
#     at the same time (synchronise through chat: `console tellraw @a "TOKEN"` / `expect_chat`).
#     Header lines of a scenario:
#       # config: pumpkin.selfRefresh=TRANSFER   plugin config key (dotted = nested YAML, value as is)
#       # file: <name>=<path>                    fixture copied into the plugin data folder
#       # plugins: path/to/extra.wasm            extra plugin copied next to ours
#       # address: <text>                        handshake server address of the bot (BOT_HANDSHAKE_ADDRESS)
#       # allow-log: <text>                      server log lines containing <text> are not plugin errors
#       # stub: on                               documents that the scenario depends on the stub's answers.
#       # stub-mode: <host>=<mode>               switches one host of the stub to a mode BEFORE the server starts
#                                                (for what happens at start-up; `stub <host> <mode>` does it later).
#     Every scenario runs with tools/stub/stub.py on BOT_STUB_PORT (default 25643) and every web service
#     of the plugin mapped to it (test-only host map fixture), so no scenario contacts a real service;
#     the stub is stopped by PID after the scenario.
#     `pumpkin.transferPort` is always set to BOT_PORT (a TRANSFER must come back to this server).
#   env: BOT_PORT (default 25642), BOT_NAME (default SkinsBot), BOT_RUST_LOG (server log filter)
#
# Per scenario: copies the working tree to target/bot-src, builds the plugin there (target/bot-plugin),
# builds the bot (target/bot-build), makes a fresh throwaway server in target/bot-server/ (binary and
# pumpkin.toml from run/, port BOT_PORT, offline mode, fresh world), runs the scenario, stops it.
# Results: target/bot-server/results/<scenario>.{report,transcript,server.log}. Exit code non-zero
# if any assertion failed or the server log has plugin errors. Never touches run/ except reading it.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
OUT="$ROOT/target/bot-server"
RESULTS="$OUT/results"
SRC_COPY="$ROOT/target/bot-src"
PLUGIN_TARGET="$ROOT/target/bot-plugin"
BOT_TARGET="$ROOT/target/bot-build"
SCN_DIR="$ROOT/tools/skins-bot/scenarios"
PORT="${BOT_PORT:-25642}"
NAME="${BOT_NAME:-SkinsBot}"
SERVER_RUST_LOG="${BOT_RUST_LOG:-info,pumpkin_wasm_host_common=debug}"
HOST_TRIPLE="$(rustc -vV | sed -n 's/^host: //p')"
BOT_BIN="$BOT_TARGET/$HOST_TRIPLE/release/skins-bot"
WASM="$PLUGIN_TARGET/wasm32-wasip3/release/pumpkin_skins.wasm"

build=1; verbose=(); scenarios=()
for a in "$@"; do
  case "$a" in
    --no-build) build=0 ;;
    -v) verbose=(-v) ;;
    -h|--help) sed -n '2,20p' "$0"; exit 0 ;;
    *) scenarios+=("$a") ;;
  esac
done
if [ ${#scenarios[@]} -eq 0 ]; then
  for f in "$SCN_DIR"/*.scn; do scenarios+=("$f"); done
fi

SERVER_PID=""; BOT_PID=""; BOT2_PID=""; STUB_PID=""
STUB_PORT="${BOT_STUB_PORT:-25643}"
STUB_LOG="$OUT/stub.log"
stop_stub() {
  [ -z "$STUB_PID" ] && return 0
  kill "$STUB_PID" 2>/dev/null || true
  wait "$STUB_PID" 2>/dev/null || true
  STUB_PID=""
}
cleanup() {
  local rc=$?
  stop_stub
  if [ -n "$BOT_PID" ] && kill -0 "$BOT_PID" 2>/dev/null; then kill "$BOT_PID" 2>/dev/null || true; fi
  if [ -n "$BOT2_PID" ] && kill -0 "$BOT2_PID" 2>/dev/null; then kill "$BOT2_PID" 2>/dev/null || true; fi
  stop_server
  exec 3>&- 2>/dev/null || true
  exit $rc
}
trap cleanup EXIT
trap 'exit 130' INT TERM

stop_server() {
  [ -z "$SERVER_PID" ] && return 0
  if kill -0 "$SERVER_PID" 2>/dev/null; then
    { echo "stop" >&3; } 2>/dev/null || true
    for _ in $(seq 1 40); do kill -0 "$SERVER_PID" 2>/dev/null || break; sleep 0.25; done
    kill -INT "$SERVER_PID" 2>/dev/null || true
    for _ in $(seq 1 20); do kill -0 "$SERVER_PID" 2>/dev/null || break; sleep 0.25; done
    kill -9 "$SERVER_PID" 2>/dev/null || true
  fi
  wait "$SERVER_PID" 2>/dev/null || true
  SERVER_PID=""
}

port_busy() { ss -Hltn "sport = :$1" 2>/dev/null | grep -q .; }

# ---------------------------------------------------------------- build
# A failing build is fatal and loud: the whole cargo output goes to target/bot-*-build.log, its
# tail is printed and the script exits with status 2 (nothing is run against a stale binary).
build_or_die() {  # build_or_die <label> <log> <command...>
  local label="$1" log="$2"; shift 2
  if ! "$@" > "$log" 2>&1; then
    echo "BUILD FAILED: $label (full log: ${log#"$ROOT"/})"
    grep -v -e 'future version of Rust' -e 'future-incompat' "$log" | tail -40
    exit 2
  fi
  echo "   $label: ok ($(grep -E '^warning: `' "$log" | tail -1 | sed 's/^warning: //' || true))"
}
if [ "$build" = 1 ]; then
  echo "== building plugin from the working tree (private copy: target/bot-src)"
  mkdir -p "$SRC_COPY" "$PLUGIN_TARGET" "$BOT_TARGET"
  # Sync by content, without preserving modification times: a changed file gets a fresh mtime
  # (cargo's fingerprint sees it as newer than the last build, also after a revert to an older
  # file), an unchanged file keeps its old one (no needless rebuild).
  # (files deleted in the working tree but still tracked are skipped: rsync would fail on them)
  ( cd "$ROOT" && git ls-files -co --exclude-standard -z \
      | grep -zv -e '^playtest/' -e '^run/' -e '^tools/' -e '^target/' \
      | while IFS= read -r -d '' f; do [ -e "$f" ] && printf '%s\0' "$f"; done \
      | rsync -rlc --delete --from0 --files-from=- ./ "$SRC_COPY/" ) \
    || { echo "BUILD FAILED: could not copy the working tree to target/bot-src"; exit 2; }
  rm -f "$WASM"
  build_or_die "plugin" "$ROOT/target/bot-plugin-build.log" \
    bash -c "cd '$SRC_COPY' && CARGO_TARGET_DIR='$PLUGIN_TARGET' cargo build --release"
  [ -f "$WASM" ] || { echo "BUILD FAILED: cargo succeeded but produced no $WASM"; exit 2; }
  echo "== building skins-bot"
  rm -f "$BOT_BIN"
  build_or_die "skins-bot" "$ROOT/target/bot-bot-build.log" \
    bash -c "cd '$ROOT/tools/skins-bot' && CARGO_TARGET_DIR='$BOT_TARGET' cargo build --release --target '$HOST_TRIPLE'"
  [ -x "$BOT_BIN" ] || { echo "BUILD FAILED: cargo succeeded but produced no $BOT_BIN"; exit 2; }
fi
[ -f "$WASM" ] || { echo "no plugin wasm at $WASM (run without --no-build)"; exit 2; }
[ -x "$BOT_BIN" ] || { echo "no bot binary at $BOT_BIN (run without --no-build)"; exit 2; }
[ -x "$ROOT/run/pumpkin" ] || { echo "run/pumpkin missing (the Pumpkin 0.3.0+26.4-26.70 release binary, see scripts/dev.sh)"; exit 2; }

# ---------------------------------------------------------------- server dir
# `# config: dotted.key=value` header lines of a scenario -> the plugin's config.yml (written
# before the server starts, so the plugin loads it; keys not named keep their defaults, so a
# transfer goes to the server's own port, pumpkin.transferPort 0).
write_scenario_config() {
  local scn="$1" dir="$OUT/plugins/data/PumpkinSkins" lines
  lines="$(grep -E '^#[[:space:]]*config:' "$scn" | sed -E 's/^#[[:space:]]*config:[[:space:]]*//' || true)"
  mkdir -p "$dir"
  # dotted key -> nested YAML (any depth); the plugin completes every missing key.
  printf '%s\n' "$lines" | awk -F= 'NF>=2 {
      key=$1; val=substr($0, length($1)+2); print key "\t" val }' \
    | sort -s -t "$(printf '\t')" -k1,1 \
    | awk -F'\t' '{
        n=split($1, p, "."); changed=0;
        for (i=1; i<n; i++) {
          if (changed || p[i] != prev[i]) {
            changed=1; ind=""; for (k=1; k<i; k++) ind=ind "    ";
            print ind p[i] ":"
          }
        }
        ind=""; for (k=1; k<n; k++) ind=ind "    ";
        print ind p[n] ": " $2;
        for (i=1; i<=n; i++) prev[i]=p[i];
        for (i=n; i<=8; i++) if (i>=n) prev[i]="";
      }' > "$dir/config.yml"
  echo "   scenario config -> plugins/data/PumpkinSkins/config.yml: $(tr '\n' ' ' < "$dir/config.yml")"
}

# `# file: name=path` header lines: fixture files copied into the plugin's data folder.
write_scenario_files() {
  local scn="$1" dir="$OUT/plugins/data/PumpkinSkins" line name src
  { grep -E '^#[[:space:]]*file:' "$scn" || true; } | sed -E 's/^#[[:space:]]*file:[[:space:]]*//' | while IFS= read -r line; do
    name="${line%%=*}"; src="$(dirname "$scn")/${line#*=}"
    [ -f "$src" ] || { echo "scenario fixture not found: $src"; exit 2; }
    mkdir -p "$dir/$(dirname "$name")"
    cp "$src" "$dir/$name"
    echo "   scenario file -> plugins/data/PumpkinSkins/$name (from ${line#*=})"
  done
}

# `# stub: on`: the host map fixture (every service the plugin contacts -> the local stub).
# Always on: the scenarios talk only to the local stub (no test traffic to the real services).
scenario_uses_stub() { return 0; }
write_stub_hostmap() {
  local dir="$OUT/plugins/data/PumpkinSkins" h
  mkdir -p "$dir"
  : > "$dir/DEBUG-HTTP-HOSTMAP-TEST-ONLY.txt"
  for h in api.minecraftservices.com api.mojang.com sessionserver.mojang.com eclipse.skinsrestorer.net \
           account.ely.by skinsystem.ely.by api.mineskin.org axolotl.skinsrestorer.net \
           cool-skins.skinsrestorer.net market.pumpkinmc.org; do
    echo "$h=$STUB_PORT" >> "$dir/DEBUG-HTTP-HOSTMAP-TEST-ONLY.txt"
  done
  echo "   stub host map -> $dir/DEBUG-HTTP-HOSTMAP-TEST-ONLY.txt (127.0.0.1:$STUB_PORT)"
}
# `# stub-mode: host=mode` header lines: the stub's mode for a host, set before the server boots.
apply_stub_modes() {
  local scn="$1" line
  { grep -E '^#[[:space:]]*stub-mode:' "$scn" || true; } | sed -E 's/^#[[:space:]]*stub-mode:[[:space:]]*//' | while IFS= read -r line; do
    curl -fsS --max-time 5 "http://127.0.0.1:$STUB_PORT/__mode/${line%%=*}/${line#*=}" > /dev/null \
      || { echo "FAIL could not set the stub mode $line"; exit 2; }
    echo "   stub mode ${line%%=*} -> ${line#*=}"
  done
}
start_stub() {
  port_busy "$STUB_PORT" && { echo "FAIL stub port $STUB_PORT is in use"; return 1; }
  : > "$STUB_LOG"
  python3 "$ROOT/tools/stub/stub.py" --port "$STUB_PORT" --log "$STUB_LOG" > "$OUT/stub.out" 2>&1 &
  STUB_PID=$!
  for _ in $(seq 1 40); do port_busy "$STUB_PORT" && return 0; sleep 0.1; done
  echo "FAIL the stub did not start"; return 1
}

# A `# plugins:` entry below examples/ is built on demand (an example consumer plugin of the API).
prepare_scenario_plugins() {
  local scn="$1" list p dir
  list="$({ grep -E '^#[[:space:]]*plugins:' "$scn" || true; } | sed -E 's/^#[[:space:]]*plugins:[[:space:]]*//')"
  for p in $list; do
    case "$p" in examples/*) ;; *) continue ;; esac
    dir="$ROOT/$(echo "$p" | cut -d/ -f1-2)"
    [ "$build" = 1 ] || [ ! -f "$ROOT/$p" ] || continue
    echo "== building the example plugin ${dir#"$ROOT"/}"
    if ! ( cd "$dir" && cargo build --release > "$ROOT/target/example-build.log" 2>&1 ); then
      echo "BUILD FAILED: example plugin (log: target/example-build.log)"; tail -20 "$ROOT/target/example-build.log"; return 1
    fi
  done
  return 0
}

copy_scenario_plugins() {
  local scn="$1" list p
  list="$({ grep -E '^#[[:space:]]*plugins:' "$scn" || true; } | sed -E 's/^#[[:space:]]*plugins:[[:space:]]*//') ${BOT_PLUGINS:-}"
  for p in $list; do
    case "$p" in /*) ;; *) p="$ROOT/$p" ;; esac
    [ -f "$p" ] || { echo "scenario plugin not found: $p"; exit 2; }
    cp "$p" "$OUT/plugins/$(basename "$p")"
    echo "   scenario plugin -> plugins/$(basename "$p")"
  done
}

prepare_server() {
  rm -rf "$OUT/world" "$OUT/plugins" "$OUT/data" "$OUT/logs" "$OUT/server.log" "$OUT/console"
  mkdir -p "$OUT/plugins" "$RESULTS"
  if ! cmp -s "$ROOT/run/pumpkin" "$OUT/pumpkin" 2>/dev/null; then cp "$ROOT/run/pumpkin" "$OUT/pumpkin"; fi
  cp "$WASM" "$OUT/plugins/pumpkin_skins.wasm"
  copy_scenario_plugins "$1"
  write_scenario_config "$1"
  write_scenario_files "$1"
  if scenario_uses_stub "$1"; then write_stub_hostmap; fi
  # Section-aware rewrite of run/pumpkin.toml.
  awk -v port="$PORT" '
    /^\[/ { sec=$0 }
    sec=="" && /^allow_flight *=/      { print "allow_flight = true"; next }
    sec=="" && /^spawn_protection *=/  { print "spawn_protection = 0"; next }
    sec=="[networking.java]" && /^address *=/     { print "address = \"127.0.0.1:" port "\""; next }
    sec=="[networking.java]" && /^online_mode *=/ { print "online_mode = false"; next }
    sec=="[networking.java]" && /^encryption *=/  { print "encryption = false"; next }
    sec=="[networking.java]" && /^view_distance *=/ { print "view_distance = 6"; next }
    sec=="[networking.java.authentication]" && /^enabled *=/ { print "enabled = false"; next }
    sec=="[networking.bedrock]" && /^enabled *=/  { print "enabled = false"; next }
    sec=="[networking.query]" && /^enabled *=/    { print "enabled = false"; next }
    sec=="[networking.management]" && /^enabled *=/ { print "enabled = false"; next }
    sec=="[networking.lan_broadcast]" && /^enabled *=/ { print "enabled = false"; next }
    sec=="[logging]" && /^color *=/ { print "color = false"; next }
    sec=="[logging]" && /^file *=/  { print "file = \"\""; next }
    sec=="[commands]" && /^use_tty *=/ { print "use_tty = false"; next }
    sec=="[update_checker]" && /^enabled *=/ { print "enabled = false"; next }
    sec=="[telemetry]" && /^enabled *=/ { print "enabled = false"; next }
    { print }
  ' "$ROOT/run/pumpkin.toml" > "$OUT/pumpkin.toml"
  grep -q '^address = "127.0.0.1:'"$PORT"'"' "$OUT/pumpkin.toml" || { echo "could not set the port in pumpkin.toml"; exit 2; }
  grep -q '^online_mode = false' "$OUT/pumpkin.toml" || { echo "could not set offline mode"; exit 2; }
}

start_server() {
  local running_before
  running_before="$(grep -c 'Server is now running' "$OUT/server.log" 2>/dev/null || true)"
  [ "${1:-}" = "append" ] || running_before=0
  [ -p "$OUT/console" ] || mkfifo "$OUT/console"
  # fd 3 keeps a writer open on the fifo so the server never reads EOF from stdin.
  exec 3<>"$OUT/console"
  if [ "${1:-}" = "append" ]; then   # phase 2 of a restart scenario keeps the same log
    ( cd "$OUT" && RUST_LOG="$SERVER_RUST_LOG" exec ./pumpkin < "$OUT/console" >> "$OUT/server.log" 2>&1 ) &
  else
    ( cd "$OUT" && RUST_LOG="$SERVER_RUST_LOG" exec ./pumpkin < "$OUT/console" > "$OUT/server.log" 2>&1 ) &
  fi
  SERVER_PID=$!
  for _ in $(seq 1 240); do
    if [ "$(grep -c 'Server is now running' "$OUT/server.log" 2>/dev/null || true)" -gt "$running_before" ]; then return 0; fi
    kill -0 "$SERVER_PID" 2>/dev/null || break
    sleep 0.25
  done
  echo "server did not start; tail of server.log:"; tail -20 "$OUT/server.log"; return 1
}

# ---------------------------------------------------------------- run
total_fail=0; skipped=0
for scn in "${scenarios[@]}"; do
  [ -f "$scn" ] || scn="$SCN_DIR/${scn%.scn}.scn"
  [ -f "$scn" ] || { echo "no such scenario: $scn"; total_fail=1; continue; }
  base="$(basename "$scn" .scn)"
  echo "== scenario $base"
  if ! prepare_scenario_plugins "$scn"; then
    echo "== $base: SKIPPED (a plugin this scenario needs could not be built; see above)"
    skipped=$((skipped + 1))
    continue
  fi
  if port_busy "$PORT"; then echo "FAIL port $PORT is already in use (another bot-test run?)"; total_fail=1; break; fi
  prepare_server "$scn"
  # `# address: <text>`: the server address the bot puts into its handshake (default: the host).
  addr="$(grep -E '^#[[:space:]]*address:' "$scn" | head -1 | sed -E 's/^#[[:space:]]*address:[[:space:]]*//' || true)"
  if [ -n "$addr" ]; then export BOT_HANDSHAKE_ADDRESS="$addr"; else unset BOT_HANDSHAKE_ADDRESS; fi
  stub_args=()
  if scenario_uses_stub "$scn"; then
    if ! start_stub; then total_fail=1; continue; fi
    apply_stub_modes "$scn" || { total_fail=1; stop_stub; continue; }
    stub_args=(--stub-port "$STUB_PORT" --stub-log "$STUB_LOG")
  fi
  if ! start_server; then total_fail=1; stop_server; continue; fi
  set +e
  "$BOT_BIN" --scenario "$scn" --port "$PORT" --name "$NAME" \
    --console "$OUT/console" --server-log "$OUT/server.log" \
    --transcript "$RESULTS/$base.transcript" --report "$RESULTS/$base.report" "${stub_args[@]}" "${verbose[@]}" &
  BOT_PID=$!
  second="${scn%.scn}.bot2"
  if [ -f "$second" ]; then
    sleep 1   # the first bot is in the world before the second one joins
    "$BOT_BIN" --scenario "$second" --port "$PORT" --name "${NAME}2" \
      --console "$OUT/console" --server-log "$OUT/server.log" \
      --transcript "$RESULTS/$base.bot2.transcript" --report "$RESULTS/$base.bot2.report" \
      > "$RESULTS/$base.bot2.out" 2>&1 &
    BOT2_PID=$!
  fi
  wait "$BOT_PID"; rc=$?
  BOT_PID=""
  # A companion <name>.phase2 scenario is played after a clean stop and a restart of the server on
  # the SAME data folder (persistence across a restart; the server log continues).
  phase2="${scn%.scn}.phase2"
  if [ -f "$phase2" ] && [ "$rc" -eq 0 ]; then
    echo "-- restarting the server (data folder kept), phase 2: $(basename "$phase2")"
    stop_server
    exec 3>&- 2>/dev/null || true
    if start_server append; then
      "$BOT_BIN" --scenario "$phase2" --port "$PORT" --name "$NAME" \
        --console "$OUT/console" --server-log "$OUT/server.log" \
        --transcript "$RESULTS/$base.phase2.transcript" --report "$RESULTS/$base.phase2.report" "${stub_args[@]}" "${verbose[@]}"
      rc=$?
    else
      rc=1
    fi
  fi
  if [ -n "$BOT2_PID" ]; then
    wait "$BOT2_PID"; rc2=$?
    BOT2_PID=""
    echo "-- second bot (${NAME}2), companion scenario $(basename "$second")"
    sed 's/^/[bot2] /' "$RESULTS/$base.bot2.out"
    if [ "$rc2" -ne 0 ]; then rc=1; fi
  fi
  set -e
  stop_server
  stop_stub
  exec 3>&- 2>/dev/null || true
  sed -i 's/\x1b\[[0-9;]*m//g' "$OUT/server.log"
  # Plugin errors are failures even when every assertion passed.
  # (The host warnings "Failed to send packet batch / flush packets ... Writing packet failed:
  # Broken pipe (os error 32)" are expected when a scenario quits right after a join; they are
  # not a plugin problem. GourdPerms logs "No such file or directory" once on its very first
  # start, when it reads a config.toml it has not written yet: its own message, filtered too.)
  allow_args=(-e 'Writing packet failed: Broken pipe')
  while IFS= read -r allowed; do
    [ -n "$allowed" ] && allow_args+=(-e "$allowed")
  done < <({ grep -E '^#[[:space:]]*allow-log:' "$scn" || true; } | sed -E 's/^#[[:space:]]*allow-log:[[:space:]]*//')
  if grep -E -i 'panicked|wasm trap|wasm backtrace|store failed| ERROR ' "$OUT/server.log" \
      | grep -v -F "${allow_args[@]}" \
      > "$RESULTS/$base.errors" \
      && [ -s "$RESULTS/$base.errors" ]; then
    echo "FAIL server log has errors (target/bot-server/results/$base.errors):"
    cut -c1-240 "$RESULTS/$base.errors" | head -10
    rc=1
  else
    echo "PASS server log has no ERROR/panic/trap lines"
    rm -f "$RESULTS/$base.errors"
  fi
  cp "$OUT/server.log" "$RESULTS/$base.server.log"
  if [ "$rc" -ne 0 ]; then total_fail=1; echo "== $base: FAILED (exit $rc)"; else echo "== $base: OK"; fi
  echo "   transcript: target/bot-server/results/$base.transcript  server log: target/bot-server/results/$base.server.log"
done
[ "$skipped" -eq 0 ] || echo "== SKIPPED scenarios: $skipped (not counted as failures; see the SKIP lines above)"
exit $total_fail
