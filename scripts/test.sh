#!/usr/bin/env bash
# End-to-end tests: builds the example app and runs the Playwright specs against it.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
usage() { echo "Usage: scripts/test.sh [all|e2e|unit] [playwright args...]"; echo "Default: e2e. 'all' runs unit tests first."; }
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { usage; exit 0; }
cd_root
what="${1:-e2e}"; [[ $# -gt 0 ]] && shift
if [[ "$what" == all || "$what" == unit ]]; then
  [[ "$(os_name)" == linux ]] && f="playwright-webview/automation,playwright-webview/webkitgtk,playwright-webview/wry" || f="playwright-webview/automation"
  cargo test --workspace --features "$f"
  [[ "$what" == unit ]] && exit 0
fi
[[ -d node_modules/@playwright/test ]] || npm ci --ignore-scripts
log "building the npm package and examples/wry-minimal"
npm run --silent build -w packages/node >/dev/null
cargo build -p wry-minimal
export APP_BIN="${APP_BIN:-$(target_dir)/debug/wry-minimal}"
log "running e2e against $APP_BIN"
status=0
(cd examples/e2e && with_display npx playwright test "$@") || status=$?
pkill -x wry-minimal 2>/dev/null || true
exit $status
