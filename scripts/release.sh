#!/usr/bin/env bash
# Prepares a release: sets the version everywhere, moves the CHANGELOG Unreleased section, runs the
# checks, commits and tags. Pushing the tag starts .github/workflows/release.yml.
set -euo pipefail
source "$(dirname "${BASH_SOURCE[0]}")/lib/common.sh"
usage() { echo "Usage: scripts/release.sh <version>"; echo "Example: scripts/release.sh 0.2.0, then: git push origin main v0.2.0"; }
[[ "${1:-}" == "-h" || "${1:-}" == "--help" || -z "${1:-}" ]] && { usage; exit 0; }
v="$1"
[[ "$v" =~ ^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$ ]] || die "not a version: $v"
cd_root
[[ -z "$(git status --porcelain)" ]] || die "the working tree has changes; commit or stash them first"
[[ "$(git branch --show-current)" == main ]] || die "release from main"
git rev-parse -q --verify "refs/tags/v$v" >/dev/null && die "tag v$v already exists"
grep -q '^## Unreleased' CHANGELOG.md || die "CHANGELOG.md has no '## Unreleased' section"

node scripts/lib/versions.mjs set "$v"
cargo update -q --workspace
npm install -q --package-lock-only --ignore-scripts
(cd site && npm install -q --package-lock-only --ignore-scripts)
node scripts/lib/versions.mjs check "$v"

today=$(date -u +%Y-%m-%d)
awk -v v="$v" -v d="$today" '/^## Unreleased/ && !done {print; print ""; print "## " v " - " d; done=1; next} {print}' CHANGELOG.md > CHANGELOG.md.tmp
mv CHANGELOG.md.tmp CHANGELOG.md

scripts/check.sh
git add -A
git commit -q -m "chore(release): v$v"
git tag -a "v$v" -m "v$v"
ok "tagged v$v. Push with: git push origin main v$v"
