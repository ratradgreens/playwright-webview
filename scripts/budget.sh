#!/usr/bin/env bash
# Measures every budget in budgets.json, prints a table, and fails when a limit is exceeded or a size
# grew more than 10% over budgets.baseline.json. Timings are compared with the baseline too, but only
# warn: they depend on the machine, and the baseline is usually recorded on another one.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
usage() {
  echo "Usage: scripts/budget.sh [--skip-size] [--update-baseline]"
  echo "  --skip-size        skip the release builds (binary size budgets)"
  echo "  --update-baseline  write the measured values to budgets.baseline.json"
  echo "In GitHub Actions the table is also written to the job summary."
}
skip_size=0; update=0
for a in "$@"; do case "$a" in --skip-size) skip_size=1 ;; --update-baseline) update=1 ;; -h|--help) usage; exit 0 ;; *) usage; die "unknown option '$a'" ;; esac; done
cd_root
b() { node -p "require('./budgets.json').$1"; }
baseline_file=budgets.baseline.json
rows=() # key|name|value|limit|unit|kind
measure() { rows+=("$1|$2|$3|$(b "$1")|$4|$5"); }

inj=crates/playwright-webview/assets/injected.min.js
measure injectedBytes "in-page script" "$(wc -c < "$inj")" bytes size
measure injectedGzipBytes "in-page script, gzip" "$(gzip -9c "$inj" | wc -c)" bytes size

if (( ! skip_size )); then
  export CARGO_PROFILE_RELEASE_STRIP=true
  t="$(target_dir)/release/wry-minimal"
  cargo build --release -q -p wry-minimal --no-default-features; off=$(wc -c < "$t")
  cargo build --release -q -p wry-minimal --features playwright-webview/allow-release-builds; on=$(wc -c < "$t")
  measure addedBytesOn "added size, automation on" "$((on - off))" bytes size
  # Automation off: compare the total size of every code and data symbol. File sizes can differ by
  # a few bytes of section alignment when link order changes, which is not code.
  symbytes() { nm -S -t d "$1" | awk 'NF==4 {s += $2} END {print s}'; }
  probe="$(target_dir)/release/size-probe"
  CARGO_PROFILE_RELEASE_STRIP=false cargo build --release -q -p size-probe; probe_off=$(symbytes "$probe")
  CARGO_PROFILE_RELEASE_STRIP=false cargo build --release -q -p size-probe --features attach; probe_attach=$(symbytes "$probe")
  measure addedBytesOff "added size, automation off" "$((probe_attach - probe_off))" bytes size
fi

cargo build -q -p wry-minimal
app="$(target_dir)/debug/wry-minimal"
lat=$(cd examples/e2e && with_display node ../../scripts/lib/attach-latency.mjs "$app")
measure attachMs "attach() to ready" "$(node -p "($lat).attach")" ms time
if [[ "$(os_name)" == linux ]]; then
  idle=$(cd examples/e2e && with_display node ../../scripts/lib/idle-cpu.mjs "$app")
  measure idleCpuPercent "idle CPU, client connected" "$(node -p "($idle).appPercent")" % time
fi
bench=$(scripts/bench.sh agent 200 | tail -1)
measure commandOverheadP50Ms "agent time per command, p50" "$(node -p "($bench).overheadP50")" ms time

fail=0; table=("| Budget | Measured | Limit | Baseline | |" "| --- | --- | --- | --- | --- |")
for r in "${rows[@]}"; do
  IFS='|' read -r key name value limit unit kind <<<"$r"
  base="$(node -p "(()=>{try{return require('./$baseline_file')['$key'] ?? ''}catch{return ''}})()")"
  status=ok
  if ! awk "BEGIN{exit !($value <= $limit)}"; then status="over limit"; fail=1; fi
  # Timings below 0.05 apart are noise however large the ratio (0.02 ms vs 0.03 ms).
  slack=0; [[ "$kind" == time ]] && slack=0.05
  regressed=0; [[ -n "$base" ]] && awk "BEGIN{exit !($value > $base * 1.10 && $value - $base > $slack)}" && regressed=1
  if [[ "$status" == ok ]] && (( regressed )); then
    if [[ "$kind" == size ]]; then status="over 10% above baseline"; fail=1; else status="slower than baseline (machine-dependent)"; fi
  fi
  [[ "$status" == ok ]] && ok "$name: $value $unit (limit $limit)" || warn "$name: $value $unit (limit $limit, baseline ${base:-none}): $status"
  table+=("| $name | $value $unit | $limit $unit | ${base:+$base $unit} | $status |")
done
log "client connect $(node -p "($lat).connect") ms, first evaluate after app start $(node -p "($lat).firstEvaluate") ms (includes WebKit start-up); p95 per command $(node -p "($bench).overheadP95") ms"
[[ -n "${GITHUB_STEP_SUMMARY:-}" ]] && { echo "### Budgets ($(os_name))"; printf '%s\n' "${table[@]}"; } >> "$GITHUB_STEP_SUMMARY"

if (( update )); then
  node -e '
    const fs = require("fs"); const f = process.argv[1];
    const base = fs.existsSync(f) ? JSON.parse(fs.readFileSync(f, "utf8")) : {};
    for (const r of process.argv.slice(2)) { const [k, , v] = r.split("|"); base[k] = Number(v); }
    fs.writeFileSync(f, JSON.stringify(base, null, 2) + "\n");' "$baseline_file" "${rows[@]}"
  ok "baseline written to $baseline_file"
fi
exit $fail
