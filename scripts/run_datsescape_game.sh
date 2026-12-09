#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIND="${ARENA_BIND:-127.0.0.1:8081}"
TICK_MS="${ARENA_TICK_MS:-1000}"
ROUND_MINUTES="${ARENA_ROUND_MINUTES:-20}"
SEED="${ARENA_SEED:-datsescape-local}"

exec cargo run --manifest-path "$ROOT_DIR/lib/arena-server/Cargo.toml" -- \
  --game datsescape \
  --seed "$SEED" \
  --bind "$BIND" \
  --tick-ms "$TICK_MS" \
  --round-minutes "$ROUND_MINUTES" \
  --auto-start \
  "$@"
