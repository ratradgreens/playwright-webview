#!/usr/bin/env bash
# Fast checks before a push: format, lint, unit tests, in-page script build and size, docs wording.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { echo "Usage: scripts/check.sh"; echo "Runs rustfmt, clippy, cargo test, the injected build and the docs word check."; exit 0; }
cd_root
features() { [[ "$(os_name)" == linux ]] && echo "playwright-webview/automation,playwright-webview/webkitgtk,playwright-webview/wry" || echo "playwright-webview/automation"; }

log "rustfmt"; cargo fmt --all --check
log "clippy"; cargo clippy --workspace --all-targets --features "$(features)" -- -D warnings
log "clippy, automation off"; cargo clippy -p playwright-webview -- -D warnings
log "unit tests"; cargo test --workspace --features "$(features)"
log "injected script"; npm run --silent build -w injected; (cd injected && npx tsc --noEmit -p .); npm test --silent -w injected
git diff --quiet -- crates/playwright-webview/assets/injected.min.js || die "assets/injected.min.js is out of date: commit the rebuilt file."
log "npm package"; npm run --silent build -w packages/node >/dev/null; npm run --silent typecheck -w packages/node; npm test --silent -w packages/node
log "docs wording"; scripts/lib/wording.sh
ok "check passed"
