#!/usr/bin/env bash
# Installs what a contributor needs: system packages (asks first), Rust components, npm packages.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { echo "Usage: scripts/setup.sh [--yes]"; echo "Installs build dependencies for this OS. --yes skips the prompt for system packages."; exit 0; }
cd_root
require_cmd cargo "Install Rust from https://rustup.rs."
require_cmd node "Install Node.js 20 or newer."
if [[ "$(os_name)" == linux ]]; then
  pkgs=""
  if command -v apt-get >/dev/null; then pkgs="libwebkit2gtk-4.1-dev libgtk-3-dev xvfb"; inst="sudo apt-get install -y"
  elif command -v dnf >/dev/null; then pkgs="webkit2gtk4.1-devel gtk3-devel xorg-x11-server-Xvfb"; inst="sudo dnf install -y"
  elif command -v pacman >/dev/null; then pkgs="webkit2gtk-4.1 gtk3 xorg-server-xvfb"; inst="sudo pacman -S --needed"
  fi
  if [[ -n "$pkgs" ]] && ! pkg-config --exists webkit2gtk-4.1 2>/dev/null; then
    if [[ "${1:-}" == "--yes" ]]; then $inst $pkgs; else
      read -r -p "Install $pkgs with '$inst'? [y/N] " a; [[ "$a" == y* ]] && $inst $pkgs || warn "skipped system packages"
    fi
  fi
fi
rustup component add rustfmt clippy 2>/dev/null || true
npm ci --ignore-scripts
(cd examples/e2e && npx playwright --version >/dev/null)
ok "setup done. Next: scripts/doctor.sh, then scripts/test.sh"
