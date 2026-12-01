#!/usr/bin/env bash
# First-time setup, safe to run again: system packages (asks first), Rust components, Node and npm
# packages, the profiling and coverage tools (asks first), and the git hooks. On Fedora atomic hosts
# (Bluefin, Silverblue) it creates the development distrobox instead of installing system packages.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
usage() {
  echo "Usage: scripts/setup.sh [--yes] [--no-tools]"
  echo "  --yes       do not ask before installing system packages and cargo tools"
  echo "  --no-tools  skip cargo-llvm-cov, cargo-bloat, cargo-fuzz, cargo-watch and samply (minutes to build)"
}
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { usage; exit 0; }
yes=0; tools=1
for a in "$@"; do case "$a" in --yes) yes=1 ;; --no-tools) tools=0 ;; *) usage; die "unknown option '$a'" ;; esac; done
ask() { (( yes )) && return 0; read -r -p "$1 [y/N] " a; [[ "$a" == y* ]]; }
cd_root

if [[ "$(os_name)" == linux && -e /run/ostree-booted && -z "${CONTAINER_ID:-}" ]]; then
  log "Fedora atomic host: system packages go in a distrobox"
  scripts/dev-container.sh create
  scripts/hooks.sh
  ok "next: scripts/dev-container.sh run scripts/setup.sh"
  exit 0
fi

require_cmd cargo "Install Rust from https://rustup.rs."
require_cmd node "Install Node.js 24 (20 is the minimum): https://nodejs.org"
node_major="$(node -p 'process.versions.node.split(".")[0]')"
(( node_major >= 20 )) || die "Node $node_major is too old; install Node 24 (20 is the minimum)"
(( node_major >= 24 )) || warn "Node $node_major works; CI uses 24"

if [[ "$(os_name)" == linux ]] && ! pkg-config --exists webkit2gtk-4.1 2>/dev/null; then
  pkgs=""; inst=""
  if command -v apt-get >/dev/null; then pkgs="libwebkit2gtk-4.1-dev libgtk-3-dev xvfb"; inst="sudo apt-get install -y"
  elif command -v dnf >/dev/null; then pkgs="webkit2gtk4.1-devel gtk3-devel xorg-x11-server-Xvfb"; inst="sudo dnf install -y"
  elif command -v pacman >/dev/null; then pkgs="webkit2gtk-4.1 gtk3 xorg-server-xvfb"; inst="sudo pacman -S --needed"
  fi
  if [[ -z "$pkgs" ]]; then warn "install the WebKitGTK 4.1 development files with your package manager"
  elif ask "Install $pkgs with '$inst'?"; then $inst $pkgs
  else warn "skipped system packages"; fi
fi

rustup component add rustfmt clippy 2>/dev/null || true
npm ci --ignore-scripts
(cd examples/e2e && npx playwright --version >/dev/null)

if (( tools )); then
  missing=()
  for t in cargo-llvm-cov cargo-bloat cargo-fuzz cargo-watch samply; do command -v "$t" >/dev/null || missing+=("$t"); done
  if (( ${#missing[@]} )) && ask "Build ${missing[*]} with cargo install (several minutes)?"; then
    cargo install --locked "${missing[@]}"
  fi
fi

[[ -d .git ]] && scripts/hooks.sh
ok "setup done. Next: scripts/doctor.sh, then scripts/test.sh"
