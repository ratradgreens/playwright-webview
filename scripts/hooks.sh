#!/usr/bin/env bash
# Uses the hooks in scripts/hooks for this clone: pre-commit (format, wording) and pre-push (check.sh).
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { echo "Usage: scripts/hooks.sh [--remove]"; echo "Sets core.hooksPath to scripts/hooks, or unsets it with --remove."; exit 0; }
cd_root
if [[ "${1:-}" == "--remove" ]]; then git config --unset core.hooksPath || true; ok "hooks removed"; exit 0; fi
git config core.hooksPath scripts/hooks
ok "hooks installed: pre-commit (format, wording), pre-push (scripts/check.sh)"
