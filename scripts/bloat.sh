#!/usr/bin/env bash
# Shows what the agent adds to a binary: the largest crates and functions (cargo bloat) and the
# generic functions that expand into the most LLVM IR (cargo llvm-lines). Use it when budget.sh
# reports growth, to find the cause before trimming.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
usage() {
  echo "Usage: scripts/bloat.sh [crates|functions|lines] [count]"
  echo "  crates     size per crate in the release example app with the agent on (default)"
  echo "  functions  largest functions"
  echo "  lines      LLVM IR lines per generic function in the playwright-webview crate"
  echo "count: rows to show (default 25)."
}
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { usage; exit 0; }
cd_root
what="${1:-crates}"; n="${2:-25}"
features="playwright-webview/automation,playwright-webview/allow-release-builds"
[[ "$(os_name)" == linux ]] && features="$features,playwright-webview/webkitgtk"
case "$what" in
  crates|functions)
    require_cmd cargo-bloat "Install it with: cargo install --locked cargo-bloat"
    flag=--crates; [[ "$what" == functions ]] && flag=""
    # wry-minimal with the agent on is the binary budget.sh measures, so the numbers line up with it.
    # The agent's share is the playwright_webview and playwright_webview_bridge rows.
    # shellcheck disable=SC2086
    cargo bloat --release -p wry-minimal --bin wry-minimal --features playwright-webview/allow-release-builds $flag -n "$n"
    ;;
  lines)
    require_cmd cargo-llvm-lines "Install it with: cargo install --locked cargo-llvm-lines"
    cargo llvm-lines --release -p playwright-webview --lib --features "$features" | head -n "$((n + 2))"
    ;;
  *) usage; die "unknown view '$what'" ;;
esac
