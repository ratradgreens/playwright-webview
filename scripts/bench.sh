#!/usr/bin/env bash
# Measures the agent's own time per protocol command in a release build (the 1 ms p50 budget).
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { echo "Usage: scripts/bench.sh [commands]"; echo "Builds wry-minimal in release mode and prints per-command agent overhead (p50, p95) and client round-trip as JSON."; exit 0; }
cd_root
cargo build --release -q -p wry-minimal --features playwright-webview/allow-release-builds
cd examples/e2e
with_display node ../../scripts/lib/command-overhead.mjs "$(target_dir)/release/wry-minimal" "${1:-200}"
