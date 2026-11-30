#!/usr/bin/env bash
# Removes build output. VM images under vm/ are kept unless --vms is given.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { echo "Usage: scripts/clean.sh [--vms]"; exit 0; }
cd_root
cargo clean
rm -rf node_modules */node_modules packages/*/node_modules packages/*/dist site/build site/.svelte-kit examples/e2e/test-results .playwright-webview
[[ "${1:-}" == "--vms" ]] && rm -rf vm/images
ok "clean"
