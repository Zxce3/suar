#!/usr/bin/env bash
# Builds Suar, starts demo, empty and not-yet-installed instances, and runs the given command
# with DEMO, EMPTY, FRESH (URLs) and CHROME_PORT set. Default command: screenshot every page.
#   scripts/ui/run.sh                      # screenshots into docs/ui/after
#   scripts/ui/run.sh shots docs/ui/before
#   COUNT=50 scripts/ui/run.sh bash        # poke around with 50 servers
set -euo pipefail
root="$(cd "$(dirname "$0")/../.." && pwd)"
cd "$root"
cargo build --quiet
bin="$root/target/debug/suar"
[ -x "$bin" ] || bin="$(cargo metadata --format-version 1 --no-deps | python3 -I -c 'import json,sys;print(json.load(sys.stdin)["target_directory"])')/debug/suar"
work="$(mktemp -d)"
pids=()
trap 'kill "${pids[@]}" 2>/dev/null || true; wait 2>/dev/null || true; rm -rf "$work" 2>/dev/null || true' EXIT

start() { # name port
    SUAR_DATA_DIR="$work/$1" "$bin" serve --listen="127.0.0.1:$2" >"$work/$1.log" 2>&1 &
    pids+=($!)
}
for name in demo empty; do
    printf 'demo-password-1\n' | SUAR_DATA_DIR="$work/$name" "$bin" install --email=admin@example.com >/dev/null
done
python3 -I scripts/ui/seed.py "$work/demo" --count "${COUNT:-8}"
export DEMO=http://127.0.0.1:18501 EMPTY=http://127.0.0.1:18502 FRESH=http://127.0.0.1:18503 CHROME_PORT=18504 SUAR_BIN="$bin"
start demo 18501
start empty 18502
start fresh 18503
sleep 1
python3 -I scripts/ui/seed.py "$DEMO" --feed --count "${COUNT:-8}" &
pids+=($!)
google-chrome --headless=new --disable-gpu --no-first-run --hide-scrollbars --user-data-dir="$work/chrome" \
    --remote-debugging-port="$CHROME_PORT" about:blank >"$work/chrome.log" 2>&1 &
pids+=($!)
for _ in $(seq 50); do curl -fs "http://127.0.0.1:$CHROME_PORT/json/version" >/dev/null && break; python3 -I -c 'import time;time.sleep(0.2)'; done

if [ "${1:-shots}" = shots ]; then
    node scripts/ui/shots.mjs "${2:-docs/ui/after}" "$DEMO" "$EMPTY" "$FRESH" "$CHROME_PORT"
else
    "$@"
fi
