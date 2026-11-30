#!/usr/bin/env bash
# Regenerate Rust protocol types from the pinned Playwright spec.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
usage() { echo "Usage: scripts/gen-protocol.sh"; echo "Regenerates crates/playwright-webview-protocol/src/generated.rs from third_party/playwright/spec."; }
[[ "${1:-}" == "--help" || "${1:-}" == "-h" ]] && { usage; exit 0; }
cd_root
require_cmd node "Install Node 24 (scripts/setup.sh)."
[[ -d node_modules/yaml ]] || npm ci --ignore-scripts
node scripts/gen-protocol.mjs
cargo fmt -p playwright-webview-protocol 2>/dev/null || true
