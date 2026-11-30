#!/usr/bin/env bash
# Shared helpers for scripts/*.sh. Source it; do not run it.
# shellcheck disable=SC2034
REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
PLAYWRIGHT_VERSION="$(cat "$REPO_ROOT/third_party/playwright/VERSION")"

if [[ -t 1 ]]; then C_RED=$'\e[31m'; C_GRN=$'\e[32m'; C_YLW=$'\e[33m'; C_DIM=$'\e[2m'; C_RST=$'\e[0m'; else C_RED=; C_GRN=; C_YLW=; C_DIM=; C_RST=; fi
log()  { printf '%s\n' "${C_DIM}[pwwv]${C_RST} $*"; }
ok()   { printf '%s\n' "${C_GRN}ok${C_RST}   $*"; }
warn() { printf '%s\n' "${C_YLW}warn${C_RST} $*" >&2; }
die()  { printf '%s\n' "${C_RED}error${C_RST} $*" >&2; exit 1; }

cd_root() { cd "$REPO_ROOT"; }

# require_cmd <cmd> <hint>
require_cmd() { command -v "$1" >/dev/null 2>&1 || die "'$1' not found. $2"; }

os_name() {
  case "$(uname -s)" in
    Linux) echo linux ;;
    Darwin) echo macos ;;
    MINGW*|MSYS*|CYGWIN*) echo windows ;;
    *) echo unknown ;;
  esac
}
arch_name() { case "$(uname -m)" in x86_64|amd64) echo x64 ;; aarch64|arm64) echo arm64 ;; *) uname -m ;; esac; }

# Run a command with a virtual X display when no display is available (Linux only).
with_display() {
  if [[ "$(os_name)" == linux && -z "${DISPLAY:-}" && -z "${WAYLAND_DISPLAY:-}" ]]; then
    require_cmd xvfb-run "Install xvfb (Debian/Ubuntu: xvfb, Fedora: xorg-x11-server-Xvfb)."
    xvfb-run -a -s "-screen 0 1280x800x24" "$@"
  else
    "$@"
  fi
}

target_dir() { echo "${CARGO_TARGET_DIR:-$REPO_ROOT/target}"; }
