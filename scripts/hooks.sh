#!/usr/bin/env bash
# Installs a pre-push git hook that runs scripts/check.sh.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { echo "Usage: scripts/hooks.sh [--remove]"; exit 0; }
cd_root
hook=.git/hooks/pre-push
if [[ "${1:-}" == "--remove" ]]; then rm -f "$hook"; ok "removed $hook"; exit 0; fi
printf '#!/usr/bin/env bash\nexec scripts/check.sh\n' > "$hook"; chmod +x "$hook"
ok "installed $hook"
