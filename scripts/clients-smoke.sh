#!/usr/bin/env bash
# Runs the same short script with the JavaScript, Python and Rust Playwright clients against
# examples/wry-minimal, each against a fresh app instance.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
usage() {
  cat <<'USAGE'
Usage: scripts/clients-smoke.sh [js] [python] [rust]
Runs the named clients (default: all three) against examples/wry-minimal.
Python installs playwright==1.65.1 into .playwright-webview/clients/venv.
Rust builds examples/clients/rust; playwright-rs downloads its 130 MB driver on the first build.
USAGE
}
[[ "${1:-}" == "-h" || "${1:-}" == "--help" ]] && { usage; exit 0; }
cd_root
clients=("$@"); [[ ${#clients[@]} -eq 0 ]] && clients=(js python rust)
work="$REPO_ROOT/.playwright-webview/clients"; mkdir -p "$work"
pin="$(node -p "require('./node_modules/@playwright/test/package.json').version" 2>/dev/null || true)"
[[ -n "$pin" ]] || { npm ci --ignore-scripts; pin="$(node -p "require('./node_modules/@playwright/test/package.json').version")"; }

log "building examples/wry-minimal"
cargo build -q -p wry-minimal
app="$(target_dir)/debug/wry-minimal"

# Starts the app, waits for its endpoint file and runs the command with the endpoint as its last argument.
run_client() {
  local name="$1"; shift
  local file="$work/endpoint-$name"; rm -f "$file"
  PLAYWRIGHT_WEBVIEW=1 PLAYWRIGHT_WEBVIEW_ENDPOINT_FILE="$file" with_display "$app" >"$work/app-$name.log" 2>&1 &
  local pid=$!
  for _ in $(seq 100); do [[ -s "$file" ]] && break; sleep 0.1; done
  [[ -s "$file" ]] || { kill "$pid" 2>/dev/null; die "$name: the app wrote no endpoint; see $work/app-$name.log"; }
  local status=0 endpoint
  endpoint="$(sed -n "s/^PLAYWRIGHT_WEBVIEW_ENDPOINT=//p" "$file" | head -1)"
  "$@" "$endpoint" || status=$?
  kill "$pid" 2>/dev/null; wait "$pid" 2>/dev/null || true
  return $status
}

failed=()
for c in "${clients[@]}"; do
  case "$c" in
    js) run_client js node examples/clients/smoke.mjs || failed+=(js) ;;
    python)
      require_cmd python3 "Install Python 3.9 or later."
      if [[ ! -x "$work/venv/bin/python" ]] || ! "$work/venv/bin/python" -c "import playwright, importlib.metadata as m; assert m.version('playwright') == '$pin'" 2>/dev/null; then
        log "installing playwright==$pin for Python"
        python3 -m venv "$work/venv"
        "$work/venv/bin/pip" install -q "playwright==$pin"
      fi
      run_client python "$work/venv/bin/python" examples/clients/smoke.py || failed+=(python) ;;
    rust)
      log "building the Rust client (playwright-rs)"
      cargo build -q --release --manifest-path examples/clients/rust/Cargo.toml --target-dir "$work/rust-target"
      run_client rust "$work/rust-target/release/pwwv-client-smoke" || failed+=(rust) ;;
    *) usage; die "unknown client '$c'" ;;
  esac
done
[[ ${#failed[@]} -eq 0 ]] || die "clients failed: ${failed[*]}"
ok "clients passed: ${clients[*]}"
