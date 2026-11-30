#!/usr/bin/env bash
# Downloads and creates the macOS and Windows test VMs with quickget, in VM_DIR (default ~/vms).
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
usage() {
  echo "Usage: scripts/vm/create-vms.sh [macos|windows|all]"
  echo "Creates VM_DIR/<name>.conf and its disk with quickget. Needs about 150 GB free for both."
  echo "Then start one with scripts/vm/start-vm.sh <os> and follow docs/testing-vms.md."
}
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { usage; exit 0; }
need_quickemu
require_cmd quickget "quickget comes with quickemu."
which="${1:-all}"
mkdir -p "$VM_DIR"
free_gb=$(df -Pk "$VM_DIR" | awk 'NR==2 {print int($4 / 1048576)}')
need=150; [[ "$which" != all ]] && need=80
(( free_gb >= need )) || die "$VM_DIR has ${free_gb} GB free; about ${need} GB are needed"
[[ -r /dev/kvm ]] || warn "/dev/kvm is not readable; VMs will be very slow without KVM"
cd "$VM_DIR"
create() {
  local os="$1" name; name="$(vm_name "$os")"
  if [[ -f "$name.conf" ]]; then ok "$name already exists in $VM_DIR"; return; fi
  log "creating $name in $VM_DIR (this downloads several GB)"
  case "$os" in
    macos) quickget macos "${MACOS_RELEASE:-sonoma}" ;;
    windows) quickget windows "${WINDOWS_RELEASE:-11}" ;;
  esac
  ok "$name created; next: scripts/vm/start-vm.sh $os (SHOW=1 for the first boot)"
}
case "$which" in
  macos|windows) create "$which" ;;
  all) create macos; create windows ;;
  *) usage; die "unknown VM '$which'" ;;
esac
