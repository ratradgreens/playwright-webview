#!/usr/bin/env bash
# One-time first publish of 0.1.0 of every package, so trusted publishing can be configured for each.
# Run after `cargo login` and `npm login`. Idempotent: versions already on the registry are skipped.
# Order: crates (protocol, bridge, agent), npm platform packages, npm main package.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { echo "Usage: scripts/bootstrap-publish.sh [--dry-run]"; echo "Publishes 0.1.0 of the three crates and the seven npm packages, skipping any already published. See docs/publishing.md."; exit 0; }
dry=""; [[ "${1:-}" == "--dry-run" ]] && dry="--dry-run"
cd_root
v=0.1.0
node scripts/lib/versions.mjs check "$v" || die "bootstrap publishes $v only; the manifests are at another version"
[[ -z "$(git status --porcelain)" ]] || die "the working tree has changes; commit them first"
require_cmd curl "Install curl."
if [[ -z "$dry" ]]; then npm whoami >/dev/null 2>&1 || die "not logged in to npm: run npm login"; fi
ua="playwright-webview-bootstrap (https://github.com/ratradgreens/playwright-webview)"
on_crates() { [[ "$(curl -s -o /dev/null -w '%{http_code}' -A "$ua" "https://crates.io/api/v1/crates/$1/$v")" == 200 ]]; }
on_npm() { npm view "$1@$v" version >/dev/null 2>&1; }

for c in playwright-webview-protocol playwright-webview-bridge playwright-webview; do
  if on_crates "$c"; then ok "crates.io $c $v already published"; continue; fi
  log "crates.io: $c $v ${dry}"
  cargo publish $dry --locked -p "$c"
done

tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
mkdir -p "$tmp/addons"
if [[ "$(os_name)" == linux ]]; then
  cargo build -q --release --locked -p playwright-webview-node
  cp "$(target_dir)/release/libplaywright_webview_node.so" "$tmp/addons/playwright-webview.linux-$(arch_name)-gnu.node"
fi
node scripts/lib/platform-packages.mjs "$v" "$tmp/addons" "$tmp/npm" --allow-missing
for d in "$tmp"/npm/*/; do
  name=$(node -p "require('$d/package.json').name")
  if on_npm "$name"; then ok "npm $name $v already published"; continue; fi
  log "npm: $name $v ${dry}"
  (cd "$d" && npm publish $dry --access public)
done

if on_npm playwright-webview; then ok "npm playwright-webview $v already published"; else
  log "npm: playwright-webview $v ${dry}"
  npm run -s build -w packages/node
  (cd packages/node && npm publish $dry --access public)
fi
ok "bootstrap finished. Next: configure trusted publishing (docs/publishing.md)."
