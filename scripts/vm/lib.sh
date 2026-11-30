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
vm_ssh() {
  local os="$1"; shift
  ssh -p "$(vm_port "$os")" -o StrictHostKeyChecking=accept-new -o UserKnownHostsFile="$VM_DIR/known_hosts" \
    -o ConnectTimeout=10 "$(vm_user "$os")@127.0.0.1" "$@"
}
need_quickemu() { require_cmd quickemu "Install quickemu: https://github.com/quickemu-project/quickemu#installation (on Bluefin: brew install quickemu)."; }
