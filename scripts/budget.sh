#!/usr/bin/env bash
# Measures the size and speed budgets from budgets.json and fails when one is exceeded.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { echo "Usage: scripts/budget.sh [--skip-size]"; echo "Builds release binaries with and without automation, measures the injected script, attach latency and command overhead."; exit 0; }
cd_root
b() { node -p "require('./budgets.json').$1"; }
fail=0
check() { # name value limit unit
  if awk "BEGIN{exit !($2 <= $3)}"; then ok "$1: $2 $4 (limit $3)"; else warn "$1: $2 $4 over limit $3"; fail=1; fi
}
inj=crates/playwright-webview/assets/injected.min.js
check "injected script" "$(wc -c < "$inj")" "$(b injectedBytes)" bytes
check "injected script gzip" "$(gzip -9c "$inj" | wc -c)" "$(b injectedGzipBytes)" bytes

if [[ "${1:-}" != "--skip-size" ]]; then
  export CARGO_PROFILE_RELEASE_STRIP=true
  t="$(target_dir)/release/wry-minimal"
  cargo build --release -q -p wry-minimal --no-default-features; off=$(wc -c < "$t")
  cargo build --release -q -p wry-minimal --features playwright-webview/allow-release-builds; on=$(wc -c < "$t")
  check "added size, automation on" "$((on - off))" "$(b addedBytesOn)" bytes
  # Automation off: compare the total size of every code and data symbol. File sizes can differ by
  # a few bytes of section alignment when link order changes, which is not code.
  symbytes() { nm -S -t d "$1" | awk 'NF==4 {s += $2} END {print s}'; }
  probe="$(target_dir)/release/size-probe"
  CARGO_PROFILE_RELEASE_STRIP=false cargo build --release -q -p size-probe; probe_off=$(symbytes "$probe")
  CARGO_PROFILE_RELEASE_STRIP=false cargo build --release -q -p size-probe --features attach; probe_attach=$(symbytes "$probe")
  check "added size, automation off" "$((probe_attach - probe_off))" "$(b addedBytesOff)" bytes
fi

cargo build -q -p wry-minimal
lat=$(cd examples/e2e && with_display node ../../scripts/lib/attach-latency.mjs "$(target_dir)/debug/wry-minimal")
check "attach() to ready" "$(node -p "($lat).attach")" "$(b attachMs)" ms
log "client connect $(node -p "($lat).connect") ms, first evaluate after app start $(node -p "($lat).firstEvaluate") ms (includes WebKit start-up)"
bench=$(scripts/bench.sh 200 | tail -1)
check "command overhead p50" "$(node -p "($bench).overheadP50")" "$(b commandOverheadP50Ms)" ms
log "command overhead p95 $(node -p "($bench).overheadP95") ms, client round-trip p50 $(node -p "($bench).roundTripP50") ms"
[[ $fail == 0 ]] || exit 1
