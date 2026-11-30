#!/usr/bin/env bash
# Records a CPU profile while the command-overhead workload drives the example app, with samply.
# samply follows child processes, so the profile has the app (and its agent threads) and the client.
# The profile is viewed locally with the Firefox Profiler UI that samply serves; nothing is uploaded.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
usage() {
  echo "Usage: scripts/profile.sh [commands] [-o FILE]"
  echo "Builds wry-minimal in release mode with line tables, runs [commands] (default 2000) protocol"
  echo "commands under samply and saves the profile (default .playwright-webview/profile.json.gz)."
  echo "View it with: samply load FILE"
}
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { usage; exit 0; }
cd_root
require_cmd samply "Install it with: cargo install --locked samply"
if [[ "$(os_name)" == linux ]] && (( $(cat /proc/sys/kernel/perf_event_paranoid) > 1 )); then
  die "samply needs kernel.perf_event_paranoid <= 1 (now $(cat /proc/sys/kernel/perf_event_paranoid)); until the next reboot: echo 1 | sudo tee /proc/sys/kernel/perf_event_paranoid"
fi
n=2000; out="$REPO_ROOT/.playwright-webview/profile.json.gz"
while [[ $# -gt 0 ]]; do
  case "$1" in
    -o) out="$2"; shift 2 ;;
    *) n="$1"; shift ;;
  esac
done
mkdir -p "$(dirname "$out")"
CARGO_PROFILE_RELEASE_DEBUG=line-tables-only CARGO_PROFILE_RELEASE_STRIP=none \
  cargo build --release -q -p wry-minimal --features playwright-webview/allow-release-builds
log "recording $n commands"
cd examples/e2e
with_display samply record --save-only -o "$out" -- node ../../scripts/lib/command-overhead.mjs "$(target_dir)/release/wry-minimal" "$n"
ok "profile saved to $out; view it with: samply load $out"
