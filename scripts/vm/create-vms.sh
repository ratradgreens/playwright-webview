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
which="${1:-all}"
mkdir -p "$VM_DIR"
free_gb=$(df -Pk "$VM_DIR" | awk 'NR==2 {print int($4 / 1048576)}')
need=150; [[ "$which" != all ]] && need=80
(( free_gb >= need )) || die "$VM_DIR has ${free_gb} GB free; about ${need} GB are needed"
[[ -r /dev/kvm ]] || warn "/dev/kvm is not readable; VMs will be very slow without KVM"
cd "$VM_DIR"
WINDOWS_RELEASE="${WINDOWS_RELEASE:-11}"
create() {
  local os="$1" name; name="$(vm_name "$os")"
  if [[ -f "$name.conf" ]]; then check "$os" && ok "$name already exists in $VM_DIR"; return; fi
  log "creating $name in $VM_DIR (this downloads several GB)"
  case "$os" in
    macos)
      quickget macos "${MACOS_RELEASE:-sonoma}"
      # quickget asks OSX-KVM for OVMF_CODE.fd, which upstream renamed to OVMF_CODE_4M.fd; it then
      # saves GitHub's 404 page as the firmware.
      big "$name/OVMF_CODE.fd" 1048576 || curl -fsSL -o "$name/OVMF_CODE.fd" https://github.com/kholia/OSX-KVM/raw/master/OVMF_CODE_4M.fd ;;
    windows) quickget windows "$WINDOWS_RELEASE" ;;
  esac
  check "$os" || return 1
  ok "$name created; next: scripts/vm/start-vm.sh $os (SHOW=1 for the first boot)"
}
# quickget exits 0 even when a download was refused, so look at what it left behind.
big() { [[ -f "$1" ]] && (( $(stat -c %s "$1" 2>/dev/null || stat -f %z "$1") > ${2:-104857600} )); }
check() {
  local os="$1" name; name="$(vm_name "$os")"
  case "$os" in
    macos)
      big "$name/RecoveryImage.img" || { warn "$name: the macOS recovery image is missing; run again"; return 1; }
      big "$name/OVMF_CODE.fd" 1048576 || { warn "$name: OVMF_CODE.fd is not firmware; fetch https://github.com/kholia/OSX-KVM/raw/master/OVMF_CODE_4M.fd as $VM_DIR/$name/OVMF_CODE.fd"; return 1; } ;;
    windows)
      local bad=0
      big "$name/windows-$WINDOWS_RELEASE.iso" 1073741824 || { warn "$name: no Windows ISO. Microsoft refuses scripted downloads from some addresses: download the ISO in a browser from https://www.microsoft.com/software-download/windows11 and save it as $VM_DIR/$name/windows-$WINDOWS_RELEASE.iso"; bad=1; }
      big "$name/virtio-win.iso" || { warn "$name: virtio-win.iso is not a disk image (the mirror answered with a web page). Download it in a browser from https://fedorapeople.org/groups/virt/virtio-win/direct-downloads/stable-virtio/virtio-win.iso into $VM_DIR/$name/"; bad=1; }
      return $bad ;;
  esac
}
case "$which" in
  macos|windows) create "$which" ;;
  all) create macos; create windows ;;
  *) usage; die "unknown VM '$which'" ;;
esac
