#!/usr/bin/env bash
# Benchmarks. micro (default): criterion benches of the agent's message handling, compared with the
# saved baseline. agent: the agent's own time per protocol command in a release build of the example
# app with a real webview (the 1 ms p50 budget), printed as JSON.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
usage() {
  echo "Usage: scripts/bench.sh [micro [--save-baseline]] | agent [commands]"
  echo "  micro            cargo bench (benches/benches/messages.rs) against the baseline 'main';"
  echo "                   the first run, or --save-baseline, records it in target/criterion"
  echo "  agent [n]        n commands (default 200) through wry-minimal; prints p50/p95 JSON"
}
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { usage; exit 0; }
cd_root
mode="${1:-micro}"; [[ $# -gt 0 ]] && shift
case "$mode" in
  micro)
    f="playwright-webview/bench"; [[ "$(os_name)" == linux ]] && f="$f,playwright-webview/webkitgtk"
    if [[ "${1:-}" == --save-baseline || ! -d "$(target_dir)/criterion/decode click/main" ]]; then
      log "recording the baseline 'main'"; cargo bench -q -p playwright-webview-benches --features "$f" -- --save-baseline main
    else
      log "comparing with the baseline 'main' (record a new one with --save-baseline)"
      cargo bench -q -p playwright-webview-benches --features "$f" -- --baseline main
    fi
    ;;
  agent)
    cargo build --release -q -p wry-minimal --features playwright-webview/allow-release-builds
    cd examples/e2e
    with_display node ../../scripts/lib/command-overhead.mjs "$(target_dir)/release/wry-minimal" "${1:-200}"
    ;;
  [0-9]*) exec "$0" agent "$mode" ;; # old form: scripts/bench.sh 200
  *) usage; die "unknown mode '$mode'" ;;
esac
