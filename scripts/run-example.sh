#!/usr/bin/env bash
# Builds and starts an example app with the agent on and prints its endpoint.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { echo "Usage: scripts/run-example.sh [wry-minimal]"; exit 0; }
cd_root
name="${1:-wry-minimal}"
cargo build -p "$name"
PLAYWRIGHT_WEBVIEW=1 exec "$(target_dir)/debug/$name"
