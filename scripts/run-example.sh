#!/usr/bin/env bash
# Builds and starts an example app with the agent on and prints its endpoint.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
usage() {
  echo "Usage: scripts/run-example.sh [--release] [example]"
  echo "Runs examples/<example> (default wry-minimal) with PLAYWRIGHT_WEBVIEW=1."
  echo "  --release  build with allow-release-builds, for measuring"
}
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { usage; exit 0; }
cd_root
profile=debug; name=wry-minimal
for a in "$@"; do case "$a" in --release) profile=release ;; -*) usage; die "unknown option '$a'" ;; *) name="$a" ;; esac; done
if [[ "$profile" == release ]]; then cargo build -q --release -p "$name" --features playwright-webview/allow-release-builds
else cargo build -q -p "$name"; fi
export PLAYWRIGHT_WEBVIEW=1
# exec, so the app replaces this script and scripts/dev.sh can stop it on the next change.
if [[ "$(os_name)" == linux && -z "${DISPLAY:-}" && -z "${WAYLAND_DISPLAY:-}" ]]; then
  exec xvfb-run -a -s "-screen 0 1280x800x24" "$(target_dir)/$profile/$name"
fi
exec "$(target_dir)/$profile/$name"
