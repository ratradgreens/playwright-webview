#!/usr/bin/env bash
# A distrobox with quickemu, quickget and an SSH client, for hosts without a quickemu package (Fedora atomic
# such as Bluefin). The VM scripts use it automatically when quickemu is not on PATH. VMs stay in VM_DIR.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
usage() {
  echo "Usage: scripts/vm/vm-box.sh create|enter|status|rm"
  echo "  create  make the box ($VM_BOX, ubuntu:26.04) and install quickemu (needs /dev/kvm)"
  echo "  enter   open a shell in it"
  echo "  status  show whether it exists and the quickemu version"
  echo "  rm      remove the box (VMs in VM_DIR are kept)"
}
cmd="${1:-}"
case "$cmd" in
  create)
    [[ -e /dev/kvm ]] || die "/dev/kvm is missing; turn on virtualisation in the firmware"
    if box_exists; then ok "box $VM_BOX exists"; else
      box_db create --yes --name "$VM_BOX" --image docker.io/library/ubuntu:26.04 --additional-packages "quickemu openssh-client rsync"
    fi
    box_db enter "$VM_BOX" -- quickemu --version
    ok "quickemu ready in $VM_BOX; the scripts in scripts/vm use it when quickemu is not on PATH"
    ;;
  enter) box_db enter "$VM_BOX" ;;
  status) if box_exists; then box_db enter "$VM_BOX" -- quickemu --version; else echo "no box $VM_BOX (create it with scripts/vm/vm-box.sh create)"; fi ;;
  rm) box_db rm --force "$VM_BOX"; ok "removed $VM_BOX; VMs in $VM_DIR are kept" ;;
  -h|--help|"") usage ;;
  *) usage; die "unknown command '$cmd'" ;;
esac
