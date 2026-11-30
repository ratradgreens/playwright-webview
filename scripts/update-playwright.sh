#!/usr/bin/env bash
# Moves the pinned Playwright version: fetches the spec, regenerates types, updates pins and docs.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
[[ $# -ne 1 || "$1" == -h || "$1" == --help ]] && { echo "Usage: scripts/update-playwright.sh <version>   e.g. 1.66.0"; exit 0; }
cd_root
v="$1"; old="$PLAYWRIGHT_VERSION"
tmp="$(mktemp -d)"; trap 'rm -rf "$tmp"' EXIT
log "fetching playwright-core@$v protocol spec"
(cd "$tmp" && npm pack --silent "playwright-core@$v" >/dev/null && tar xzf playwright-core-*.tgz)
src="$tmp/package/lib/protocol"; [[ -d "$src" ]] || src="$(dirname "$(find "$tmp/package" -name 'protocol.yml' | head -1)")"
[[ -f "$src/protocol.yml" ]] || die "protocol.yml not found in playwright-core@$v; copy the spec into third_party/playwright/spec by hand"
cp "$src"/*.yml third_party/playwright/spec/ && echo "$v" > third_party/playwright/VERSION
old_mm="${old%.*}"; new_mm="${v%.*}"
sed -i.bak "s/\"$old\"/\"$v\"/g" examples/e2e/package.json packages/node/package.json && rm -f examples/e2e/package.json.bak packages/node/package.json.bak
sed -i.bak "s/$old/$v/g; s/$old_mm\.x/$new_mm.x/g" README.md docs/compatibility.md && rm -f README.md.bak docs/compatibility.md.bak
scripts/gen-protocol.sh
npm install --ignore-scripts
ok "now on Playwright $v. Run scripts/check.sh and scripts/test.sh all"
