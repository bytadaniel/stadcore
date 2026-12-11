#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

if [[ -f "$ROOT_DIR/.env" ]]; then
  set -a
  # shellcheck disable=SC1091
  source "$ROOT_DIR/.env"
  set +a
fi

if [[ "${1:-}" == "local" || "${1:-}" == "--local" ]]; then
  shift
  exec python3 "$ROOT_DIR/console/bots/snake3d/bot.py" \
    --host "http://127.0.0.1:8081" \
    --token "${DATS_TOKEN:-local-bot}" \
    --output "${BOT_OUTPUT:-$ROOT_DIR/tmp/local_snake3d.jsonl}" \
    --collect-suspicious \
    --suspicious-radius 12 \
    "$@"
fi

TOKEN="${DATS_TOKEN:-${DATS_TEST_TOKEN:-}}"

exec python3 "$ROOT_DIR/console/bots/snake3d/bot.py" \
  --host "${ARENA_HOST:-https://games.datsteam.dev}" \
  --token "$TOKEN" \
  --output "${BOT_OUTPUT:-$ROOT_DIR/samples/recordings/snake3d_pybot_1.jsonl}" \
  --collect-suspicious \
  --suspicious-radius 12 \
  "$@"
