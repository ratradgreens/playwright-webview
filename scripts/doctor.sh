#!/usr/bin/env bash
# Reports whether this machine can build and test playwright-webview, with a fix for each problem.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { echo "Usage: scripts/doctor.sh"; exit 0; }
cd_root
fail=0
chk() { if eval "$2" >/dev/null 2>&1; then ok "$1"; else warn "$1: $3"; fail=1; fi; }
chk "cargo" "command -v cargo" "install Rust from https://rustup.rs"
chk "rustc 1.88 or newer" "rustc --version | awk '{split(\$2,v,\".\"); exit !(v[1]>1 || v[2]>=88)}'" "run rustup update"
chk "node 20 or newer" "node -e 'process.exit(+process.versions.node.split(\".\")[0] >= 20 ? 0 : 1)'" "install Node.js 20+"
chk "npm packages" "test -d node_modules/@playwright/test" "run npm ci --ignore-scripts"
chk "Playwright $PLAYWRIGHT_VERSION in examples/e2e" "grep -q '\"$PLAYWRIGHT_VERSION\"' examples/e2e/package.json" "run scripts/update-playwright.sh $PLAYWRIGHT_VERSION"
if [[ "$(os_name)" == linux ]]; then
  chk "webkit2gtk-4.1 development files" "pkg-config --exists webkit2gtk-4.1" "run scripts/setup.sh"
  chk "a display or xvfb-run" "test -n \"\${DISPLAY:-}\${WAYLAND_DISPLAY:-}\" || command -v xvfb-run" "install xvfb"
fi
[[ $fail == 0 ]] && ok "all good" || exit 1
