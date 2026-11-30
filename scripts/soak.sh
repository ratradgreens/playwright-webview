#!/usr/bin/env bash
# Long run against one app instance. Fails on any command error, a panic, or memory growth over budget.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
usage() {
  cat <<'USAGE'
Usage: scripts/soak.sh [minutes]
Repeats a mixed command loop against one examples/wry-minimal instance for the given minutes (default 5)
and measures the memory of the app and its web process after a warm-up. Fails when any command errors,
the agent panics, or memory grows more than soakRssGrowthMb (budgets.json) between the first and last
third of the run. The nightly workflow runs 30 minutes.
USAGE
}
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { usage; exit 0; }
cd_root
minutes="${1:-5}"
[[ "$minutes" =~ ^[0-9]+$ ]] || { usage; die "minutes must be a whole number"; }
[[ -d node_modules/@playwright/test ]] || npm ci --ignore-scripts
log "building examples/wry-minimal"
cargo build -q -p wry-minimal
log "soaking for $minutes minutes"
result="$(with_display node scripts/lib/soak.mjs "$(target_dir)/debug/wry-minimal" "$minutes")"
echo "$result"
budget="$(node -p "require('./budgets.json').soakRssGrowthMb")"
node -e '
const r = JSON.parse(process.argv[1]), budget = Number(process.argv[2]);
const fail = [];
if (r.errors) fail.push(`${r.errors} command errors, first: ${r.firstError}`);
if (r.panicked) fail.push("the agent panicked");
if (r.growthMb !== null && r.growthMb > budget) fail.push(`memory grew ${r.growthMb} MB (budget ${budget} MB)`);
if (fail.length) { console.error(fail.join("\n")); process.exit(1); }
' "$result" "$budget" || die "soak failed"
ok "soak passed: $(node -p "const r=JSON.parse(process.argv[1]); r.commands+' commands, memory '+r.rssStartMb+' -> '+r.rssEndMb+' MB'" "$result")"
