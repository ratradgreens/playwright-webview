#!/usr/bin/env bash
# What CI runs on one OS: format, clippy, every test suite, the support table check, the release-build
# gate, the budgets and the package contents. --quick runs the fast part only (no app, no release build).
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
usage() {
  echo "Usage: scripts/check.sh [--quick]"
  echo "  default  rustfmt, clippy, unit/injected/node tests, e2e with the support table check,"
  echo "           compile-fail gate, budget.sh, pack-check.sh, docs wording (what CI runs)"
  echo "  --quick  rustfmt, clippy, unit tests, injected and npm package checks, docs wording"
}
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { usage; exit 0; }
quick=0; [[ "${1:-}" == "--quick" ]] && quick=1
cd_root
features() { [[ "$(os_name)" == linux ]] && echo "playwright-webview/automation,playwright-webview/webkitgtk,playwright-webview/wry" || echo "playwright-webview/automation"; }
[[ -d node_modules/@playwright/test ]] || npm ci --ignore-scripts

log "rustfmt"; cargo fmt --all --check
log "clippy"; cargo clippy --workspace --all-targets --features "$(features)" -- -D warnings
log "clippy, automation off"; cargo clippy -p playwright-webview -- -D warnings
log "unit tests"; cargo test --workspace --features "$(features)"
# The built script is committed: a rebuild must not change it (in CI, nor in a working tree before a commit).
asset=crates/playwright-webview/assets/injected.min.js
before="$(git hash-object "$asset")"
log "injected script"; npm run --silent build -w injected; (cd injected && npx tsc --noEmit -p .); npm test --silent -w injected
[[ "$(git hash-object "$asset")" == "$before" ]] || die "$asset was out of date with injected/src; it is rebuilt now, commit it."
log "npm package"; npm run --silent build -w packages/node >/dev/null; npm run --silent typecheck -w packages/node; npm test --silent -w packages/node
log "docs wording"; scripts/lib/wording.sh
if (( quick )); then ok "quick check passed"; exit 0; fi

if [[ "$(os_name)" == linux ]]; then
  log "e2e and the support table"; scripts/conformance.sh --check
  log "release-build gate"; cargo test -q -p playwright-webview-compile-fail -- --ignored
  log "budgets"; scripts/budget.sh
  log "npm and crate contents"; scripts/pack-check.sh
else
  warn "e2e, budgets and package checks run on Linux only in this phase"
fi
ok "check passed"
