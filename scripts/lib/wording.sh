#!/usr/bin/env bash
# Fails when user-facing docs contain words from the style guide's banned list or emoji.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
files=$(git ls-files '*.md' 'site/src/**/*.svelte' 'site/src/**/*.md' | grep -v '^third_party/' || true)
[[ -z "$files" ]] && exit 0
bad='\b(seamless(ly)?|blazing|effortless(ly)?|powerful|robust|revolutionary|cutting-edge|next-gen|unleash|supercharge|game-changer|delve|simply|just)\b|\bleverag(e|es|ing)\b'
# shellcheck disable=SC2086
if grep -nwiE "$bad" $files; then echo "banned words found (see CONTRIBUTING.md)" >&2; exit 1; fi
# shellcheck disable=SC2086
if grep -nP '[\x{1F300}-\x{1FAFF}\x{2600}-\x{27BF}]' $files; then echo "emoji found" >&2; exit 1; fi
