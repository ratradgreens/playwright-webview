#!/usr/bin/env bash
# Copies this checkout into a running VM (without target/, node_modules/ and .git/) and runs a test
# suite there over SSH. The copy goes to ~/pwwv in the VM and is replaced on each run.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
usage() {
  echo "Usage: scripts/vm/test-in-vm.sh <macos|windows> [suite]"
  echo "suite: any scripts/test.sh suite (default: all). The VM must be running and provisioned."
}
[[ "${1:-}" == "-h" || "${1:-}" == "--help" || $# -lt 1 ]] && { usage; exit 0; }
os="$1"; suite="${2:-all}"
cd_root
vm_ssh "$os" true || die "cannot reach the $os VM over SSH; start it with scripts/vm/start-vm.sh $os"
log "copying the checkout to the $os VM"
# tar over SSH works on both guests (Windows ships tar; rsync is not there by default).
tar -czf - --exclude=./target --exclude='./**/node_modules' --exclude=./node_modules --exclude=./.git \
  --exclude=./.playwright-webview --exclude=./site/build --exclude=./site/.svelte-kit . |
  vm_ssh "$os" 'rm -rf pwwv && mkdir -p pwwv && tar -xzf - -C pwwv'
log "running scripts/test.sh $suite in the $os VM"
vm_ssh "$os" "cd pwwv && export PATH=\"\$HOME/.cargo/bin:\$PATH\" && scripts/setup.sh && scripts/test.sh $suite"
ok "$suite passed in the $os VM"
