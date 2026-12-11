#!/usr/bin/env bash
# Compatibility launcher: the local clone's identity is stadescape.
set -euo pipefail
exec bash "$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/run_stadescape_game.sh" "$@"
