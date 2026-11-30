#!/usr/bin/env bash
# Builds the npm package, packs it and checks its contents and size against budgets.json.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { echo "Usage: scripts/pack-check.sh"; exit 0; }
cd_root
npm run --silent build -w packages/node
out="$(mktemp -d)"; trap 'rm -rf "$out"' EXIT
(cd packages/node && npm pack --silent --pack-destination "$out" >/dev/null)
tgz="$(ls "$out"/*.tgz)"
size=$(wc -c < "$tgz"); limit=$(node -p "require('./budgets.json').npmTarballBytes")
tar tzf "$tgz" | sed 's/^/  /'
tar tzf "$tgz" | grep -qE 'package/(src|test)/' && die "tarball contains sources or tests"
tar tzf "$tgz" | grep -qE '\.node$' && die "tarball contains a native binary; those belong in the platform packages"
node -e "const p=require('./packages/node/package.json'); if (p.dependencies && Object.keys(p.dependencies).length) { console.error('runtime dependencies are not allowed'); process.exit(1) } if (p.scripts && (p.scripts.postinstall || p.scripts.install || p.scripts.preinstall)) { console.error('install scripts are not allowed'); process.exit(1) }"
[[ $size -le $limit ]] || die "tarball is $size bytes, over the $limit byte budget"
ok "npm tarball $size bytes (limit $limit)"
