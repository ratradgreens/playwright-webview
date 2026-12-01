#!/usr/bin/env bash
# A distrobox with everything needed to build and test on Linux, for hosts where system packages are not
# installed directly (Fedora atomic, Bluefin, Silverblue). Home is shared with the host, so the checkout,
# ~/.cargo and ~/.rustup are the same inside and out.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
BOX="${PWWV_BOX:-playwright-webview}"
IMAGE="${PWWV_BOX_IMAGE:-docker.io/library/node:24-bookworm}"
PACKAGES="build-essential pkg-config libwebkit2gtk-4.1-dev libgtk-3-dev xvfb xauth python3-venv rsync"
usage() {
  cat <<USAGE
Usage: scripts/dev-container.sh [create|enter|run CMD...|status|rm]
  create   create the distrobox '$BOX' from $IMAGE with: $PACKAGES
  enter    open a shell in it (creates it first if needed)
  run      run a command in it from the repository root, e.g. scripts/dev-container.sh run scripts/test.sh
  status   show whether it exists
  rm       remove it (the checkout and ~/.cargo are untouched)
PWWV_BOX and PWWV_BOX_IMAGE change the name and the image.
USAGE
}
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { usage; exit 0; }
# Inside another distrobox, reach the host's distrobox through distrobox-host-exec.
db() { if command -v distrobox >/dev/null; then distrobox "$@"; elif command -v distrobox-host-exec >/dev/null; then distrobox-host-exec distrobox "$@"; else die "distrobox not found. Install it: https://distrobox.it (preinstalled on Bluefin)"; fi; }
exists() { db list --no-color 2>/dev/null | awk -F'|' '{gsub(/ /,"",$2); print $2}' | grep -qx "$BOX"; }
create() {
  if exists; then ok "distrobox '$BOX' exists"; return; fi
  log "creating distrobox '$BOX' from $IMAGE"
  db create --yes --name "$BOX" --image "$IMAGE" --additional-packages "$PACKAGES"
  # The first enter runs distrobox's own setup (packages included).
  db enter "$BOX" -- sh -c 'pkg-config --modversion webkit2gtk-4.1 >/dev/null && node --version >/dev/null'
  ok "distrobox '$BOX' ready: scripts/dev-container.sh enter"
}
cd_root
# The image's Node comes first: a node wrapper in the shared home would otherwise win. Its own target
# directory: WebKitGTK and glibc differ from the host's, so sharing target/ would make each side
# rebuild the other's -sys crates.
ENV="PATH=/usr/local/bin:\$HOME/.cargo/bin:\$PATH CARGO_TARGET_DIR=$REPO_ROOT/target/dev-container"
case "${1:-enter}" in
  create) create ;;
  enter) create; db enter "$BOX" -- bash -lc "cd '$REPO_ROOT' && export $ENV && exec bash" ;;
  run) shift; [[ $# -gt 0 ]] || die "run needs a command"; create
    db enter "$BOX" -- bash -lc "cd '$REPO_ROOT' && export $ENV && $(printf '%q ' "$@")" ;;
  status) exists && ok "distrobox '$BOX' exists" || warn "distrobox '$BOX' does not exist; create it with: scripts/dev-container.sh create" ;;
  rm) exists && db rm --force "$BOX" && ok "removed '$BOX'" || ok "nothing to remove" ;;
  *) usage; die "unknown command '$1'" ;;
esac
