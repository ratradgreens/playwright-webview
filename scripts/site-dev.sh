#!/usr/bin/env bash
# Runs the documentation site locally at http://localhost:5173/playwright-webview/.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { echo "Usage: scripts/site-dev.sh [build]"; echo "Starts the SvelteKit dev server for site/, or builds it with 'build'."; exit 0; }
cd_root
cd site
[[ -d node_modules ]] || npm ci --ignore-scripts
if [[ "${1:-}" == "build" ]]; then npm run build; else npm run dev; fi
