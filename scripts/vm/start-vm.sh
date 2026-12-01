#!/usr/bin/env bash
# Starts a test VM headless (SHOW=1 opens a window) with SSH forwarded to 127.0.0.1.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
usage() {
  echo "Usage: [SHOW=1] scripts/vm/start-vm.sh <macos|windows>"
  echo "Runs quickemu without a display unless SHOW=1, and prints the ssh command."
}
[[ "${1:-}" == "-h" || "${1:-}" == "--help" || $# -lt 1 ]] && { usage; exit 0; }
need_quickemu
os="$1"; name="$(vm_name "$os")"; port="$(vm_port "$os")"
cd "$VM_DIR"
[[ -f "$name.conf" ]] || die "$VM_DIR/$name.conf not found; run scripts/vm/create-vms.sh $os first"
display=none; [[ "${SHOW:-}" == 1 ]] && display=sdl
# QMP lets scripts/vm/qmp.py take screenshots and click in a VM that has no window.
extra="-qmp unix:$VM_DIR/$name/qmp.sock,server=on,wait=off"
# macOS hangs at the Apple logo with quickemu's "-cpu host" on hybrid Intel CPUs (12th gen and
# later); QEMU uses the last -cpu given, so pass the model OSX-KVM uses. QEMU's Haswell reports
# stepping 1, which XNU rejects ("Haswell pre-C0 steppings are not supported", then a double fault
# right after the boot loader), so report 3. MACOS_CPU=host skips this.
if [[ "$os" == macos && "${MACOS_CPU:-}" != host ]] && grep -q GenuineIntel /proc/cpuinfo; then
  extra+=" -cpu ${MACOS_CPU:-Haswell-noTSX,stepping=3,kvm=on,vendor=GenuineIntel,+invtsc,vmware-cpuid-freq=on,+ssse3,+sse4.2,+popcnt,+avx,+aes,+xsave,+xsaveopt,check}"
fi
# macOS also hangs after loading the kernel while q35's ACPI PCI hotplug is on (QEMU 6.1 and later).
[[ "$os" == macos ]] && extra+=" -global ICH9-LPC.acpi-pci-hotplug-with-bridge-support=off"
# XNU reads MSRs KVM does not emulate; OSX-KVM requires ignore_msrs. Setting it needs root and lasts
# until the next reboot.
if [[ "$os" == macos && "$(cat /sys/module/kvm/parameters/ignore_msrs 2>/dev/null)" == N ]]; then
  warn "kvm ignore_msrs is off; macOS may stop at boot. Turn it on until the next reboot with:"
  warn "  echo 1 | sudo tee /sys/module/kvm/parameters/ignore_msrs"
fi
# Anything else for QEMU (later options win), for example VM_EXTRA_ARGS="-smp 4,cores=4,threads=1".
[[ -n "${VM_EXTRA_ARGS:-}" ]] && extra+=" $VM_EXTRA_ARGS"
quickemu --vm "$name.conf" --display "$display" --ssh-port "$port" --extra_args "$extra"
ok "$name is starting"
# QEMU's user-mode forward listens on every interface; say so when the LAN could reach it.
sleep 1
if command -v ss >/dev/null && ss -Hltn "sport = :$port" | awk '{print $4}' | grep -qvE '^(127\.0\.0\.1|\[::1\]):'; then
  warn "port $port is open on all interfaces; to keep it local:"
  warn "  sudo firewall-cmd --add-rich-rule='rule family=ipv4 port port=$port protocol=tcp reject' (add --permanent to keep it)"
fi
echo "ssh: ssh -p $port $(vm_user "$os")@127.0.0.1"
echo "screen: scripts/vm/qmp.py $VM_DIR/$name/qmp.sock shot screen.png (click X Y, type TEXT, key ret)"
echo "stop: scripts/vm/stop-vm.sh $os"
