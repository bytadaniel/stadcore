#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIND="${ARENA_BIND:-127.0.0.1:8081}"
TICK_MS="${ARENA_TICK_MS:-1000}"
ROUND_MINUTES="${ARENA_ROUND_MINUTES:-20}"
SEED="${ARENA_SEED:-snake3d-local}"

WITH_BOT=false
EXTRA_ARGS=()
for arg in "$@"; do
  if [[ "$arg" == "--with-bot" ]]; then
    WITH_BOT=true
  else
    EXTRA_ARGS+=("$arg")
  fi
done

SERVER_CMD=(
  cargo run --manifest-path "$ROOT_DIR/lib/arena-server/Cargo.toml" --
  --game snake3d
  --seed "$SEED"
  --bind "$BIND"
  --tick-ms "$TICK_MS"
  --round-minutes "$ROUND_MINUTES"
  --auto-start
)
if ((${#EXTRA_ARGS[@]} > 0)); then
  SERVER_CMD+=("${EXTRA_ARGS[@]}")
fi

if [[ "$WITH_BOT" == false ]]; then
  exec "${SERVER_CMD[@]}"
fi

"${SERVER_CMD[@]}" &
SERVER_PID=$!
trap 'kill "$SERVER_PID" 2>/dev/null || true' EXIT INT TERM

sleep 2
python3 "$ROOT_DIR/console/bots/snake3d/bot.py" \
  --host "http://$BIND" \
  --token "${DATS_TOKEN:-local-bot}" \
  --output "${BOT_OUTPUT:-$ROOT_DIR/tmp/local_snake3d.jsonl}"
