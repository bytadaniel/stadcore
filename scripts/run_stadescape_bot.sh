#!/usr/bin/env bash
set -euo pipefail
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
exec python3 "$ROOT_DIR/console/bots/datsescape/bot.py" \
  --host "${STADESCAPE_HOST:-http://127.0.0.1:8081}" \
  --token "${STADESCAPE_TOKEN:-local-bot}" \
  --output "${STADESCAPE_BOT_OUTPUT:-$ROOT_DIR/logs/stadescape/bot/stadescape.jsonl}" \
  "$@"
