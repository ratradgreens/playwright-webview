#!/usr/bin/env bash
# Shared settings for scripts/vm/*.sh. Source it; do not run it.
# shellcheck disable=SC2034
source "$(dirname "${BASH_SOURCE[0]}")/../lib/common.sh"
VM_DIR="${VM_DIR:-$HOME/vms}"

# vm_name <os> -> the quickget name, which is also the .conf and directory name in VM_DIR.
vm_name() {
  case "$1" in
    macos) echo "macos-${MACOS_RELEASE:-sonoma}" ;;
    windows) echo "windows-${WINDOWS_RELEASE:-11}" ;;
    *) die "unknown VM '$1' (expected macos or windows)" ;;
  esac
}
# Each VM has its own forwarded SSH port so both can run at once.
vm_port() { case "$1" in macos) echo "${MACOS_SSH_PORT:-22220}" ;; windows) echo "${WINDOWS_SSH_PORT:-22221}" ;; esac; }
# quickget's unattended Windows install creates the user Quickemu; on macOS you create the user.
vm_user() { case "$1" in macos) echo "${MACOS_USER:-$USER}" ;; windows) echo "${WINDOWS_USER:-Quickemu}" ;; esac; }
# A key only for the test VMs; create-vms.sh makes it and the Windows install authorizes it.
VM_KEY="$VM_DIR/vm_ed25519"
vm_ssh() {
  local os="$1"; shift
  local key=(); [[ -f "$VM_KEY" ]] && key=(-i "$VM_KEY")
  ssh "${key[@]}" -p "$(vm_port "$os")" -o StrictHostKeyChecking=accept-new -o UserKnownHostsFile="$VM_DIR/known_hosts" \
    -o ConnectTimeout=10 "$(vm_user "$os")@127.0.0.1" "$@"
}
# Hosts without a quickemu package (Fedora atomic, Bluefin) run it from a distrobox: scripts/vm/vm-box.sh.
VM_BOX="${VM_BOX:-pwwv-vms}"
box_db() { if command -v distrobox >/dev/null 2>&1; then distrobox "$@"; else distrobox-host-exec distrobox "$@"; fi; }
box_exists() { box_db list --no-color 2>/dev/null | awk -F'|' '{gsub(/ /,"",$2); print $2}' | grep -qx "$VM_BOX"; }
if ! command -v quickemu >/dev/null 2>&1; then
  quickemu() { box_db enter "$VM_BOX" -- quickemu "$@"; }
  quickget() { box_db enter "$VM_BOX" -- quickget "$@"; }
fi
need_quickemu() {
  command -v quickemu >/dev/null 2>&1 && [[ "$(type -t quickemu)" == file ]] && return
  box_exists || die "quickemu not found. Install your distribution's package, or run scripts/vm/vm-box.sh create (a distrobox with it)."
}
