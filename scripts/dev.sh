#!/usr/bin/env bash
# Rebuilds the injected script and the example on change and reruns the e2e specs.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { echo "Usage: scripts/dev.sh [playwright args...]"; echo "Needs cargo-watch (cargo install cargo-watch)."; exit 0; }
cd_root
require_cmd cargo-watch "Install with: cargo install cargo-watch"
exec cargo watch -w crates -w injected/src -w examples -s "npm run --silent build -w injected && scripts/test.sh e2e $*"
