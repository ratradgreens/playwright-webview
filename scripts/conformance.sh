#!/usr/bin/env bash
# Runs the end-to-end specs and updates this platform's column of docs/platform-support.md from the
# results. The JSON report is kept in .playwright-webview/conformance-<os>.json.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
usage() {
  echo "Usage: scripts/conformance.sh [--check]"
  echo "  --check  fail instead of writing when docs/platform-support.md would change (CI)"
}
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { usage; exit 0; }
cd_root
# PWWV_ANDROID=1 drives examples/android-minimal on the adb device (see examples/e2e/tests/app.ts).
if [[ "${PWWV_ANDROID:-}" == 1 ]]; then os=android; else os="$(os_name)"; fi
out="$REPO_ROOT/.playwright-webview/conformance-$os.json"
mkdir -p "$(dirname "$out")"
log "running the e2e specs on $os"
status=0
rm -f "$REPO_ROOT/.playwright-webview/conformance.json"
scripts/test.sh e2e --config playwright.conformance.config.ts || status=$?
[[ -s "$REPO_ROOT/.playwright-webview/conformance.json" ]] || die "no JSON report was written"
mv "$REPO_ROOT/.playwright-webview/conformance.json" "$out"
log "updating docs/platform-support.md"
node scripts/lib/conformance.mjs "$out" "$os" "${1:-}" || status=$?
[[ $status -eq 0 ]] && ok "conformance on $os" || warn "conformance on $os has failures (report: $out)"
exit $status
