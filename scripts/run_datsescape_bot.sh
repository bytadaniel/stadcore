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
  exec python3 "$ROOT_DIR/bots/datsescape/bot.py" \
    --host "http://127.0.0.1:8081" \
    --token "${DATS_TOKEN:-local-bot}" \
    --output "${BOT_OUTPUT:-$ROOT_DIR/tmp/local_datsescape.jsonl}" \
    "$@"
fi

TOKEN="${DATS_TOKEN:-${DATS_TEST_TOKEN:-}}"

exec python3 "$ROOT_DIR/bots/datsescape/bot.py" \
  --host "${ARENA_HOST:-https://games.datsteam.dev}" \
  --token "$TOKEN" \
  --output "${BOT_OUTPUT:-$ROOT_DIR/samples/recordings/datsescape_bot.jsonl}" \
  "$@"
