#!/usr/bin/env bash
# Removes build output. The test VMs in VM_DIR (default ~/vms) are kept unless --vms is given.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { echo "Usage: scripts/clean.sh [--vms]"; echo "--vms also deletes the quickemu VMs in VM_DIR (asks first)."; exit 0; }
cd_root
cargo clean
rm -rf node_modules */node_modules packages/*/node_modules packages/*/dist site/build site/.svelte-kit examples/e2e/test-results .playwright-webview
if [[ "${1:-}" == "--vms" ]]; then
  vm_dir="${VM_DIR:-$HOME/vms}"
  shopt -s nullglob; targets=("$vm_dir"/macos-* "$vm_dir"/windows-* "$vm_dir/known_hosts")
  if (( ${#targets[@]} )); then
    du -sh "${targets[@]}" 2>/dev/null || true
    read -r -p "Delete these VMs for good? Type yes: " answer
    [[ "$answer" == yes ]] && rm -rf "${targets[@]}" && ok "VMs deleted" || warn "VMs kept"
  fi
fi
ok "clean"
