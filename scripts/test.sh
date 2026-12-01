#!/usr/bin/env bash
# Runs one test suite, or all of them, and prints a one-line result per suite. Every suite builds
# what it needs first. --os macos|windows runs the suite in that quickemu VM instead.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
usage() {
  cat <<'USAGE'
Usage: scripts/test.sh [suite] [--os linux|macos|windows] [playwright args...]

Suites:
  unit         cargo test for the workspace
  injected     in-page script: DOM-free units in vitest, DOM tests in the real webview
  node         tests of the npm package
  e2e          every Playwright spec against examples/wry-minimal (default)
  conformance  examples/e2e/tests/conformance.spec.ts
  failure      examples/e2e/tests/failure.spec.ts
  security     examples/e2e/tests/security.spec.ts
  clients      the JavaScript, Python and Rust client smoke tests (scripts/clients-smoke.sh)
  all          unit, injected, node, then e2e; keeps going after a failure

--os macos|windows copies the checkout into that VM and runs the suite there (scripts/vm/test-in-vm.sh).
Other arguments go to `playwright test`, for example: scripts/test.sh e2e -g "drag"
USAGE
}
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { usage; exit 0; }
cd_root
what=e2e; target_os=""; pw=()
[[ $# -gt 0 && "$1" != -* ]] && { what="$1"; shift; }
while [[ $# -gt 0 ]]; do
  case "$1" in
    --os) target_os="${2:-}"; shift 2 ;;
    *) pw+=("$1"); shift ;;
  esac
done
case "$what" in unit|injected|node|e2e|conformance|failure|security|clients|all) ;; *) usage; die "unknown suite '$what'" ;; esac
if [[ -n "$target_os" && "$target_os" != "$(os_name)" ]]; then
  [[ "$target_os" == macos || "$target_os" == windows ]] || die "--os must be linux, macos or windows"
  exec scripts/vm/test-in-vm.sh "$target_os" "$what"
fi

npm_deps() { [[ -d node_modules/@playwright/test ]] || npm ci --ignore-scripts; }

unit() {
  local f="playwright-webview/automation"
  [[ "$(os_name)" == linux ]] && f="$f,playwright-webview/webkitgtk,playwright-webview/wry"
  cargo test --workspace --features "$f"
}
injected_units() { npm_deps; npm test --silent -w injected; }
injected() { injected_units && e2e tests/injected.spec.ts; }
node_pkg() { npm_deps; npm run --silent build -w packages/node >/dev/null; npm test --silent -w packages/node; }
e2e() {
  npm_deps
  npm run --silent build -w packages/node >/dev/null
  node injected/build.mjs --tests >/dev/null
  cargo build -p wry-minimal
  local exe=""; [[ "$(os_name)" == windows ]] && exe=.exe
  export APP_BIN="${APP_BIN:-$(target_dir)/debug/wry-minimal$exe}"
  # The specs close the apps they start; no global pkill, which would also end other running apps.
  (cd examples/e2e && with_display npx playwright test "$@")
}

summary=(); failed=0
run() { # name command...
  local name="$1"; shift
  log "$name"
  local start=$SECONDS status=0
  "$@" || status=$?
  local line; line="$(printf '%-12s %s (%ss)' "$name" "$([[ $status -eq 0 ]] && echo passed || echo "FAILED, exit $status")" $((SECONDS - start)))"
  summary+=("$line"); [[ $status -eq 0 ]] || failed=1
}

case "$what" in
  unit) run unit unit ;;
  injected) run injected injected ;;
  node) run node node_pkg ;;
  e2e) run e2e e2e "${pw[@]}" ;;
  conformance|failure|security) run "$what" e2e "tests/$what.spec.ts" "${pw[@]}" ;;
  clients) run clients scripts/clients-smoke.sh ;;
  all) run unit unit; run injected injected_units; run node node_pkg; run e2e e2e "${pw[@]}" ;;
  *) usage; die "unknown suite '$what'" ;;
esac
echo; for l in "${summary[@]}"; do echo "  $l"; done
exit $failed
