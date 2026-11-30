#!/usr/bin/env bash
# Runs the publish steps of release.yml locally with --dry-run: version check, host addon build,
# platform packages, main package and crates. Nothing is uploaded.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { echo "Usage: scripts/release-dry-run.sh"; echo "Dry run of npm and crates.io publishing for the current version."; exit 0; }
cd_root
v=$(node scripts/lib/versions.mjs get)
node scripts/lib/versions.mjs check "$v"
tmp=$(mktemp -d); trap 'rm -rf "$tmp"; git checkout -q -- packages/node/package.json' EXIT

log "host addon"
id=""
if [[ "$(os_name)" == linux ]]; then
  cargo build -q --release --locked -p playwright-webview-node
  id="linux-$(arch_name)-gnu"
  mkdir -p "$tmp/addons" && cp "$(target_dir)/release/libplaywright_webview_node.so" "$tmp/addons/playwright-webview.$id.node"
fi
log "platform packages (only $id has an addon here)"
node scripts/lib/platform-packages.mjs "$v" "$tmp/addons" "$tmp/npm" --allow-missing --wire-main
for d in "$tmp"/npm/*/; do (cd "$d" && npm publish --dry-run --access public 2>&1 | grep -E 'name:|version:|package size|total files') ; done
log "main package"
npm run -s build -w packages/node
(cd packages/node && npm publish --dry-run --access public 2>&1 | grep -E 'name:|version:|package size|total files')
log "crates"
cargo publish --dry-run --locked -p playwright-webview-protocol -p playwright-webview-bridge -p playwright-webview 2>&1 | grep -E 'Packaged|Uploading|warning: aborting|error' || true
ok "dry run of $v finished"
