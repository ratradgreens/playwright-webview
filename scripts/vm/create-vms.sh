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
[[ -f "$VM_KEY" ]] || ssh-keygen -q -t ed25519 -N "" -C pwwv-test-vm -f "$VM_KEY"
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
  [[ "$os" == windows ]] && windows_ssh "$name"
  check "$os" || return 1
  ok "$name created; next: scripts/vm/start-vm.sh $os (SHOW=1 for the first boot)"
}
# ISO9660 turns "-" into "_", so the file names on the disc use "_".
# Adds a first-logon step to quickget's unattended install that turns on the OpenSSH server and
# authorizes VM_KEY, so provision-windows.sh needs no clicks in the VM. Only affects a VM not yet booted.
windows_ssh() {
  local dir="$1/unattended" xml="$1/unattended/autounattend.xml"
  [[ -f "$xml" ]] || { warn "$xml not found; turn on SSH by hand (docs/testing-vms.md)"; return; }
  cp "$VM_KEY.pub" "$dir/pwwv_key.pub"
  cat > "$dir/pwwv_ssh.ps1" <<'PS1'
# Runs once at first logon from the unattended disc: OpenSSH server plus the host's test-VM key.
$ErrorActionPreference = 'Continue'
Add-WindowsCapability -Online -Name OpenSSH.Server~~~~0.0.1.0
Set-Service sshd -StartupType Automatic
Start-Service sshd
$keys = 'C:\ProgramData\ssh\administrators_authorized_keys'
Get-Content (Join-Path $PSScriptRoot 'pwwv_key.pub') | Set-Content -Encoding ascii $keys
icacls $keys /inheritance:r /grant 'Administrators:F' /grant 'SYSTEM:F'
PS1
  if ! grep -q pwwv_ssh.ps1 "$xml"; then
    local step='        <SynchronousCommand wcm:action="add">\n          <CommandLine>powershell -NoProfile -ExecutionPolicy Bypass -File F:\\pwwv_ssh.ps1</CommandLine>\n          <Description>Turn on the OpenSSH server for playwright-webview tests</Description>\n          <Order>20</Order>\n        </SynchronousCommand>'
    sed -i "s|      </FirstLogonCommands>|$step\n      </FirstLogonCommands>|" "$xml"
  fi
  box_db enter "$VM_BOX" -- mkisofs -quiet -l -o "$VM_DIR/$1/unattended.iso" "$VM_DIR/$dir/" 2>/dev/null ||
    mkisofs -quiet -l -o "$1/unattended.iso" "$dir/"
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
