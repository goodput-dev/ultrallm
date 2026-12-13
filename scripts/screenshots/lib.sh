# Shared helpers for the screenshot scripts. Sourced, not executed.
#
# Needs: a release build of ultrallm (target/release/ultrallm, or ULTRALLM_BIN), a
# release build of simllm (SIMLLM_BIN, default ../simllm/target/release/simllm),
# curl, jq, script(1), python3 and a headless Chromium (see termshot.py).
# Ports: simllm on ULTRALLM_SHOT_SIMLLM_PORT (59081), ultrallm on ULTRALLM_SHOT_PORT (59400).
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BIN="${ULTRALLM_BIN:-$ROOT/target/release/ultrallm}"
SIMLLM_BIN="${SIMLLM_BIN:-$ROOT/../simllm/target/release/simllm}"
SIMLLM_CONFIG="${SIMLLM_CONFIG:-$ROOT/../simllm/examples/demo/simllm.yaml}"
ASSETS="$ROOT/docs/assets"
WORK="${SHOT_WORK:-$(mktemp -d)}"
SIM_PORT="${ULTRALLM_SHOT_SIMLLM_PORT:-59081}"
PORT="${ULTRALLM_SHOT_PORT:-59400}"
PIDS=()
mkdir -p "$ASSETS" "$WORK"

export SIMLLM_URL="http://127.0.0.1:$SIM_PORT/v1"
export MASTER_KEY="sk-master-demo-$(head -c 12 /dev/urandom | od -An -tx1 | tr -d ' \n')"
export JWT_SECRET="$(head -c 48 /dev/urandom | od -An -tx1 | tr -d ' \n')"
export DATABASE_URL="sqlite://$WORK/ultrallm.db?mode=rwc"
export ULTRALLM_CONFIG="$WORK/config.yaml"
cp "$ROOT/scripts/screenshots/ultrallm.yaml" "$ULTRALLM_CONFIG"

cleanup() {
  for pid in "${PIDS[@]}"; do
    pkill -P "$pid" 2>/dev/null || true   # the server under script(1)
    kill "$pid" 2>/dev/null || true
    wait "$pid" 2>/dev/null || true
  done
  [ -n "${SHOT_KEEP:-}" ] || rm -rf "$WORK"
}
trap cleanup EXIT

# prompt "cmd" -> a coloured "$ cmd" line, matching termshot's own prompt style
prompt() { printf '\033[92m$ \033[0m\033[1m%s\033[0m\n' "$*"; }

wait_http() {
  for _ in $(seq 300); do
    curl -fs "$1" >/dev/null 2>&1 && return 0
    sleep 0.1
  done
  echo "nothing answered on $1" >&2
  exit 1
}

start_simllm() {
  "$SIMLLM_BIN" serve --config "$SIMLLM_CONFIG" --listen "127.0.0.1:$SIM_PORT" \
    --storage "$WORK/simllm" >"$WORK/simllm.log" 2>&1 &
  PIDS+=($!)
  wait_http "http://127.0.0.1:$SIM_PORT/health"
}

# start_ultrallm LOGFILE: runs the gateway under a pty, so its log keeps colours
start_ultrallm() {
  local log="$1"
  (cd "$WORK" && exec env RUST_LOG="${RUST_LOG:-info}" script -qefc "$BIN server --config $ULTRALLM_CONFIG --host 127.0.0.1 --port $PORT" "$log") >/dev/null 2>&1 &
  PIDS+=($!)
  wait_http "http://127.0.0.1:$PORT/health"
}

# server_log LOGFILE: the server output without script(1) framing
server_log() { sed -E -e 's/\r$//' -e 's/^\x1b\[2m[0-9T:.-]+Z\x1b\[0m //' "$1" | grep -v -e '^Script '; }

shot() { python3 "$ROOT/scripts/screenshots/termshot.py" "$@"; }

# mask_keys: shorten every sk-... key in stdin to its first 7 and last 4 characters,
# so captures never show a usable key.
mask_keys() { sed -E 's#(sk-[A-Za-z0-9_+/=-]{4})[A-Za-z0-9_+/=-]{8,}([A-Za-z0-9_+/=-]{4})#\1…\2#g'; }
