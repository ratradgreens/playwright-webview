#!/usr/bin/env bash
# Installs the build tools in the Windows VM over SSH: Git (whose bash becomes the SSH shell), Rust,
# Node LTS and the MSVC build tools. Before this, in the VM (SHOW=1), in an admin PowerShell:
#   Add-WindowsCapability -Online -Name OpenSSH.Server~~~~0.0.1.0
#   Start-Service sshd; Set-Service sshd -StartupType Automatic
# then copy your public key to C:\ProgramData\ssh\administrators_authorized_keys (see docs/testing-vms.md).
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { echo "Usage: scripts/vm/provision-windows.sh"; echo "Run once after the first boot; safe to run again."; exit 0; }
# The default SSH shell is cmd.exe until Git is installed, so this step is plain PowerShell.
vm_ssh windows 'powershell -NoProfile -Command "& {
  $ErrorActionPreference = ''Stop''
  $a = ''--silent'', ''--accept-source-agreements'', ''--accept-package-agreements''
  winget install @a --id Git.Git
  winget install @a --id Rustlang.Rustup
  winget install @a --id OpenJS.NodeJS.LTS
  winget install @a --id Microsoft.VisualStudio.2022.BuildTools --override ''--quiet --wait --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended''
  New-ItemProperty -Path HKLM:\SOFTWARE\OpenSSH -Name DefaultShell -Value ''C:\Program Files\Git\bin\bash.exe'' -PropertyType String -Force | Out-Null
}"'
vm_ssh windows 'rustup default stable >/dev/null && rustup component add clippy rustfmt >/dev/null; echo "node $(node --version), $(rustc --version)"'
ok "Windows VM provisioned; its SSH shell is now Git Bash"
