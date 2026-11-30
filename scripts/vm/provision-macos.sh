#!/usr/bin/env bash
# Installs the build tools in the macOS VM over SSH: Command Line Tools, Homebrew, Node 22, Rust.
# Before this, in the VM: create the user, turn on Remote Login (System Settings > General > Sharing),
# and copy your key: ssh-copy-id -p 22220 <user>@127.0.0.1
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib.sh"
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { echo "Usage: scripts/vm/provision-macos.sh"; echo "Run once after the first boot; safe to run again."; exit 0; }
vm_ssh macos 'bash -s' <<'REMOTE'
set -euo pipefail
if ! xcode-select -p >/dev/null 2>&1; then
  # Installs the Command Line Tools without the GUI prompt.
  touch /tmp/.com.apple.dt.CommandLineTools.installondemand.in-progress
  label=$(softwareupdate -l | sed -n 's/^\* Label: \(Command Line Tools.*\)$/\1/p' | tail -1)
  sudo -n softwareupdate -i "$label" --verbose
  rm -f /tmp/.com.apple.dt.CommandLineTools.installondemand.in-progress
fi
if ! command -v brew >/dev/null && [[ ! -x /opt/homebrew/bin/brew && ! -x /usr/local/bin/brew ]]; then
  NONINTERACTIVE=1 /bin/bash -c "$(curl -fsSL https://raw.githubusercontent.com/Homebrew/install/HEAD/install.sh)"
fi
eval "$([[ -x /opt/homebrew/bin/brew ]] && /opt/homebrew/bin/brew shellenv || /usr/local/bin/brew shellenv)"
brew install node@22 rustup
brew link --overwrite --force node@22
rustup-init -y --profile minimal --component clippy,rustfmt >/dev/null
grep -q 'brew shellenv' ~/.zprofile 2>/dev/null || echo 'eval "$(brew shellenv)"; . "$HOME/.cargo/env"' >> ~/.zprofile
echo "node $(node --version), $("$HOME/.cargo/bin/rustc" --version)"
REMOTE
ok "macOS VM provisioned"
