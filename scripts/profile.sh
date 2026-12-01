#!/usr/bin/env bash
# Records a CPU profile while the command-overhead workload drives the example app, with samply.
# samply follows child processes, so the profile has the app (and its agent threads) and the client.
# The profile is viewed locally with the Firefox Profiler UI that samply serves; nothing is uploaded.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
usage() {
  echo "Usage: scripts/profile.sh [commands|attach|soak] [count] [-o FILE]"
  echo "Builds wry-minimal in release mode with line tables, runs a scenario under samply and saves the"
  echo "profile (default .playwright-webview/profile.json.gz). View it with: samply load FILE"
  echo "  commands [n]  n protocol commands, default 2000 (default scenario)"
  echo "  attach        5 app starts with attach() and the first evaluate"
  echo "  soak [min]    the soak loop for min minutes, default 1"
}
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { usage; exit 0; }
cd_root
require_cmd samply "Install it with: cargo install --locked samply"
scenario=commands; n=""; out="$REPO_ROOT/.playwright-webview/profile.json.gz"
while [[ $# -gt 0 ]]; do
  case "$1" in
    -o) out="$2"; shift 2 ;;
    commands|attach|soak) scenario="$1"; shift ;;
    [0-9]*) n="$1"; shift ;;
    *) usage; die "unknown argument '$1'" ;;
  esac
done
if [[ "$(os_name)" == linux ]] && (( $(cat /proc/sys/kernel/perf_event_paranoid) > 1 )); then
  die "samply needs kernel.perf_event_paranoid <= 1 (now $(cat /proc/sys/kernel/perf_event_paranoid)); until the next reboot: echo 1 | sudo tee /proc/sys/kernel/perf_event_paranoid"
fi
mkdir -p "$(dirname "$out")"
CARGO_PROFILE_RELEASE_DEBUG=line-tables-only CARGO_PROFILE_RELEASE_STRIP=none \
  cargo build --release -q -p wry-minimal --features playwright-webview/allow-release-builds
app="$(target_dir)/release/wry-minimal"
case "$scenario" in
  commands) cmd=(node ../../scripts/lib/command-overhead.mjs "$app" "${n:-2000}") ;;
  attach) cmd=(node ../../scripts/lib/attach-latency.mjs "$app") ;;
  soak) cmd=(node ../../scripts/lib/soak.mjs "$app" "${n:-1}") ;;
esac
log "recording: $scenario"
cd examples/e2e
with_display samply record --save-only -o "$out" -- "${cmd[@]}"
ok "profile saved to $out; view it with: samply load $out"
