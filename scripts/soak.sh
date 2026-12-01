#!/usr/bin/env bash
# Long run against one app instance. Fails on any command error, a panic, or memory growth over budget.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
usage() {
  cat <<'USAGE'
Usage: scripts/soak.sh [minutes]
Repeats a mixed command loop against one examples/wry-minimal instance for the given minutes (default 5)
and measures memory after a warm-up, between the first and last third of the run. Fails when any command
errors, the agent panics, the app process (where the agent runs) grows more than soakRssGrowthMb, or the
app and its web processes together grow more than soakTotalRssGrowthMb (budgets.json). The web process
moves with WebKit's own DOM and garbage-collector work, so it only has the looser total guard.
On Linux the app is built with scripts/patches/tao-redraw-queue.patch (tao#1336): without it, tao's
redraw channel grows with every frame drawn. The nightly workflow runs 30 minutes.
USAGE
}
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { usage; exit 0; }
cd_root
minutes="${1:-5}"
[[ "$minutes" =~ ^[0-9]+$ ]] || { usage; die "minutes must be a whole number"; }
[[ -d node_modules/@playwright/test ]] || npm ci --ignore-scripts
log "building examples/wry-minimal"
build_args=(-q -p wry-minimal)
if [[ "$(uname -s)" == Linux ]]; then
  # Patch a copy of the locked tao release. A path patch rewrites Cargo.lock, so put it back afterwards.
  tao_src="$(cargo metadata -q --format-version 1 --locked | node -e '
let s = ""; process.stdin.on("data", d => (s += d)).on("end", () => {
  const p = JSON.parse(s).packages.find(p => p.name === "tao");
  console.log(require("path").dirname(p.manifest_path));
});')"
  tao_dir="$(target_dir)/soak-tao"
  rm -rf "$tao_dir" && cp -r "$tao_src" "$tao_dir" && chmod -R u+w "$tao_dir"
  patch -s -p1 -d "$tao_dir" < scripts/patches/tao-redraw-queue.patch
  cp Cargo.lock "$(target_dir)/soak-Cargo.lock"
  trap 'cp "$(target_dir)/soak-Cargo.lock" Cargo.lock' EXIT
  build_args+=(--target-dir "$(target_dir)/soak" --config "patch.crates-io.tao.path=\"$tao_dir\"")
  app="$(target_dir)/soak/debug/wry-minimal"
else
  app="$(target_dir)/debug/wry-minimal"
fi
cargo build "${build_args[@]}"
log "soaking for $minutes minutes"
result="$(with_display node scripts/lib/soak.mjs "$app" "$minutes")"
echo "$result"
budget="$(node -p "const b = require('./budgets.json'); b.soakRssGrowthMb + ' ' + b.soakTotalRssGrowthMb")"
node -e '
const r = JSON.parse(process.argv[1]), [own, total] = process.argv[2].split(" ").map(Number);
const fail = [];
if (r.errors) fail.push(`${r.errors} command errors, first: ${r.firstError}`);
if (r.panicked) fail.push("the agent panicked");
if (r.appGrowthMb !== null && r.appGrowthMb > own) fail.push(`the app process grew ${r.appGrowthMb} MB (budget ${own} MB)`);
if (r.growthMb !== null && r.growthMb > total) fail.push(`the app and web processes grew ${r.growthMb} MB (budget ${total} MB)`);
if (fail.length) { console.error(fail.join("\n")); process.exit(1); }
' "$result" "$budget" || die "soak failed"
ok "soak passed: $(node -p "const r = JSON.parse(process.argv[1]); r.commands + ' commands, app process +' + r.appGrowthMb + ' MB, all processes ' + r.rssStartMb + ' -> ' + r.rssEndMb + ' MB'" "$result")"
