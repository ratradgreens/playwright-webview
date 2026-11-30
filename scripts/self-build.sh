#!/usr/bin/env bash
# Checks the path a user takes on a platform with no prebuilt addon: install the packed npm package
# without any platform package, build the addon with `npx playwright-webview build`, and drive a page.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { echo "Usage: scripts/self-build.sh"; echo "Packs packages/node, installs it in .playwright-webview/self-build and builds the addon from this checkout."; exit 0; }
cd_root
[[ -d node_modules/@playwright/test ]] || npm ci --ignore-scripts
pin="$(node -p "require('./node_modules/@playwright/test/package.json').version")"
work="$REPO_ROOT/.playwright-webview/self-build"
rm -rf "$work"; mkdir -p "$work"
log "packing packages/node"
npm run --silent build -w packages/node >/dev/null
tarball="$(cd packages/node && npm pack --silent --pack-destination "$work" | tail -1)"
# The consumer sits inside the checkout, so `build` compiles this source instead of cloning a tag.
cd "$work"
echo '{ "name": "self-build-consumer", "private": true, "type": "module" }' > package.json
log "installing $tarball without optional platform packages"
npm install --silent --no-audit --no-fund --omit=optional "./$tarball" "playwright-core@$pin"
[[ ! -d node_modules/@ratradgreens ]] || die "a platform package was installed; the check needs none"
log "npx playwright-webview build"
npx --no-install playwright-webview build
cp "$REPO_ROOT/scripts/lib/self-build-smoke.mjs" smoke.mjs
with_display node smoke.mjs
ok "self-build"
