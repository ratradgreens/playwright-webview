#!/usr/bin/env bash
# Watch mode. On every change under crates/, injected/src/ or examples/wry-minimal/ it rebuilds the in-page script,
# the Rust core and the native addon, then restarts examples/wry-minimal with automation on, which
# prints its endpoint. --test reruns the e2e specs on change instead of keeping the app running.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
usage() {
  echo "Usage: scripts/dev.sh [--test [playwright args...]]"
  echo "Needs cargo-watch (cargo install --locked cargo-watch; scripts/setup.sh offers it)."
}
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { usage; exit 0; }
cd_root
require_cmd cargo-watch "Install it with: cargo install --locked cargo-watch"
build="npm run --silent build -w injected && cargo build -q -p playwright-webview-node"
# The in-page build writes assets/injected.min.js under crates/; watching it would rebuild forever.
watch=(-w crates -w injected/src -w examples/wry-minimal -i crates/playwright-webview/assets/injected.min.js)
if [[ "${1:-}" == --test ]]; then
  shift
  exec cargo watch "${watch[@]}" -w examples/e2e/tests -s "$build && scripts/test.sh e2e $(printf '%q ' "$@")"
fi
# cargo watch stops the running app before each rebuild, so there is only ever one.
exec cargo watch "${watch[@]}" -s "$build && scripts/run-example.sh"
