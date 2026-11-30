#!/usr/bin/env bash
# Stops a test VM: a clean shutdown over SSH, or quickemu --kill with --force.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
[[ "${1:-}" == "-h" || "${1:-}" == "--help" || $# -lt 1 ]] && { echo "Usage: scripts/vm/stop-vm.sh <macos|windows> [--force]"; exit 0; }
need_quickemu
os="$1"; name="$(vm_name "$os")"
cd "$VM_DIR"
if [[ "${2:-}" == --force ]]; then quickemu --vm "$name.conf" --kill; ok "$name killed"; exit 0; fi
case "$os" in
  macos) vm_ssh macos 'sudo -n shutdown -h now' || die "clean shutdown failed; use --force" ;;
  windows) vm_ssh windows 'shutdown.exe /s /t 0' || die "clean shutdown failed; use --force" ;;
esac
ok "$name is shutting down"
