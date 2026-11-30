#!/usr/bin/env bash
# Runs one test suite, or all of them. Every suite builds what it needs first.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
usage() {
  cat <<'EOF'
Usage: scripts/test.sh [suite] [playwright args...]

Suites:
  unit         cargo test for the workspace
  injected     unit tests of the in-page script (vitest + happy-dom)
  node         tests of the npm package (node --test)
  e2e          every Playwright spec against examples/wry-minimal (default)
  conformance  examples/e2e/tests/conformance.spec.ts
  failure      examples/e2e/tests/failure.spec.ts
  security     examples/e2e/tests/security.spec.ts
  clients      the JavaScript, Python and Rust client smoke tests (scripts/clients-smoke.sh)
  all          unit, injected, node, then e2e

Arguments after the suite go to `playwright test`, for example: scripts/test.sh e2e -g "drag"
EOF
}
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { usage; exit 0; }
cd_root
what="${1:-e2e}"; [[ $# -gt 0 ]] && shift

npm_deps() { [[ -d node_modules/@playwright/test ]] || npm ci --ignore-scripts; }

unit() {
  log "unit: cargo test"
  local f="playwright-webview/automation"
  [[ "$(os_name)" == linux ]] && f="$f,playwright-webview/webkitgtk,playwright-webview/wry"
  cargo test --workspace --features "$f"
}

injected() { npm_deps; log "injected: vitest"; npm test --silent -w injected; }

node_pkg() { npm_deps; log "node: package tests"; npm run --silent build -w packages/node >/dev/null; npm test --silent -w packages/node; }

e2e() {
  npm_deps
  log "building the npm package and examples/wry-minimal"
  npm run --silent build -w packages/node >/dev/null
  cargo build -p wry-minimal
  export APP_BIN="${APP_BIN:-$(target_dir)/debug/wry-minimal}"
  log "e2e against $APP_BIN"
  # The specs close the apps they start; no global pkill, which would also end other running apps.
  (cd examples/e2e && with_display npx playwright test "$@")
}

case "$what" in
  unit) unit ;;
  injected) injected ;;
  node) node_pkg ;;
  e2e) e2e "$@" ;;
  conformance|failure|security) e2e "tests/$what.spec.ts" "$@" ;;
  clients) exec scripts/clients-smoke.sh ;;
  all) unit; injected; node_pkg; e2e "$@" ;;
  *) usage; die "unknown suite '$what'" ;;
esac
