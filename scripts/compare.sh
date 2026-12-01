#!/usr/bin/env bash
# Compares stock Playwright, with the browsers it downloads, against playwright-webview on the same page and
# workload: disk size, time to the first command, time per command, memory, processes and idle CPU.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
usage() {
  echo "Usage: scripts/compare.sh [iterations] [--write]"
  echo "Linux only. Needs the Playwright browsers: npx playwright install chromium chromium-headless-shell webkit"
  echo "  iterations  commands per operation, default 300"
  echo "  --write     also replace the results in docs/comparison.md and docs/comparison.json (the site)"
}
n=300; write=0
for a in "$@"; do case "$a" in --write) write=1 ;; -h|--help) usage; exit 0 ;; [0-9]*) n="$a" ;; *) usage; die "unknown argument '$a'" ;; esac; done
cd_root
[[ "$(os_name)" == linux ]] || die "Linux only"

log "release build of wry-minimal with and without the agent (stripped)"
cargo build --release -q -p wry-minimal --no-default-features
bin="$(target_dir)/release/wry-minimal"; off=$(wc -c < "$bin")
cargo build --release -q -p wry-minimal --features playwright-webview/allow-release-builds; on=$(wc -c < "$bin")

cache="${PLAYWRIGHT_BROWSERS_PATH:-$HOME/.cache/ms-playwright}"
rev() { node -e "const b=require('./node_modules/playwright-core/browsers.json').browsers.find(x=>x.name==='$1');console.log(b.revision)"; }
dir_kb() { [[ -d "$1" ]] && du -sk "$1" | cut -f1 || echo 0; }
chromium_kb=$(dir_kb "$cache/chromium-$(rev chromium)")
shell_kb=$(dir_kb "$cache/chromium_headless_shell-$(rev chromium-headless-shell)")
webkit_kb=$(dir_kb "$cache/webkit-$(rev webkit)")
core_kb=$(dir_kb node_modules/playwright-core)
(( chromium_kb && shell_kb && webkit_kb )) || die "Playwright browsers missing in $cache; run: cd examples/e2e && npx playwright install chromium chromium-headless-shell webkit"
pkg_kb=$(( $(cd packages/node && npm pack --dry-run --json 2>/dev/null | node -e "let s='';process.stdin.on('data',d=>s+=d).on('end',()=>console.log(JSON.parse(s)[0].unpackedSize))") / 1024 ))

log "runtime measurements, $n commands per operation"
out="$(cd examples/e2e && with_display node ../../scripts/lib/compare.mjs "$bin" "$n")"
echo "$out"

stamp="$(date -u +%F), $(uname -m), WebKitGTK $(pkg-config --modversion webkit2gtk-4.1 2>/dev/null || echo '?'), $n commands per operation"
json_out=""; (( write )) && json_out="$REPO_ROOT/docs/comparison.json"
table="$(JSON_OUT="$json_out" STAMP="$stamp" OUT="$out" ON="$on" OFF="$off" CH="$chromium_kb" SH="$shell_kb" WK="$webkit_kb" CORE="$core_kb" PKG="$pkg_kb" node -e '
const rows = process.env.OUT.trim().split("\n").map(l => JSON.parse(l));
const e = process.env, mb = kb => kb < 1024 ? Math.round(kb) + " KB" : (kb / 1024).toFixed(0) + " MB";
const disk = {
  "playwright-chromium-headless": mb(+e.SH),
  "playwright-chromium-headed": mb(+e.CH),
  "playwright-webkit-headless": mb(+e.WK),
  "playwright-webview": ((e.ON - e.OFF) / 1048576).toFixed(2) + " MB added to the app, " + mb(+e.PKG) + " npm package",
};
const label = { "playwright-chromium-headless": "Playwright, Chromium headless shell", "playwright-chromium-headed": "Playwright, Chromium headed", "playwright-webkit-headless": "Playwright, WebKit headless", "playwright-webview": "playwright-webview, system WebKitGTK" };
let t = "| | Browser download | First command | evaluate | click | fill | textContent | screenshot | Memory (PSS) | Processes | Idle CPU |\n|---|---|---|---|---|---|---|---|---|---|---|\n";
for (const r of rows) {
  const c = r.perCommandMs;
  t += `| ${label[r.name]} | ${disk[r.name]} | ${r.firstCommandMs.toFixed(0)} ms | ${c.evaluate} ms | ${c.click} ms | ${c.fill} ms | ${c.textContent} ms | ${c.screenshot} ms | ${r.memoryMb} MB | ${r.processes} | ${r.idleCpuPercent}% |\n`;
}
if (e.JSON_OUT) require("fs").writeFileSync(e.JSON_OUT, JSON.stringify({ measured: "Measured " + e.STAMP, rows: rows.map(r => ({ ...r, label: label[r.name], disk: disk[r.name] })) }, null, 1) + "\n");
process.stdout.write(t);')"
echo; echo "$table"
if [[ -n "${GITHUB_STEP_SUMMARY:-}" ]]; then echo "$table" >> "$GITHUB_STEP_SUMMARY"; fi
if (( write )); then
  doc=docs/comparison.md
  grep -q '<!-- results -->' "$doc" || die "$doc has no <!-- results --> markers"
  TABLE="$table" STAMP="$stamp" node -e '
const fs = require("fs"), p = "docs/comparison.md", t = fs.readFileSync(p, "utf8");
fs.writeFileSync(p, t.replace(/<!-- results -->[\s\S]*<!-- \/results -->/, `<!-- results -->\nMeasured ${process.env.STAMP}.\n\n${process.env.TABLE}\n<!-- /results -->`));'
  ok "updated $doc and docs/comparison.json"
fi
