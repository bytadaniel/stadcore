#!/usr/bin/env bash
set -euo pipefail
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
exec cargo run --manifest-path "$ROOT_DIR/lib/arena-server/Cargo.toml" --bin arena-server -- \
  --game stadescape \
  --seed "${STADESCAPE_SEED:-stadescape-local}" \
  --bind "${STADESCAPE_BIND:-127.0.0.1:8081}" \
  --record-samples "$ROOT_DIR/logs/stadescape/server" \
  --auto-start \
  "$@"
