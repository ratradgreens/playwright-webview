# Changelog

All notable changes are listed here. The format follows Keep a Changelog and versions follow semver.

## Unreleased

### Added
- Playwright 1.65.1 protocol server on `127.0.0.1` with a token, gated by `PLAYWRIGHT_WEBVIEW=1`.
- WebKitGTK backend (Linux) and `wry::WebView` support.
- In-page script with selector engines, actionability checks and web-first assertions.
- Generic host-to-page bridge crate and generated protocol types crate.
- `scripts/compare.sh` and [Compared with stock Playwright](docs/comparison.md): disk, start, per-command
  time, memory and idle CPU against Playwright's own Chromium and WebKit.
- Contributor tooling: `scripts/dev-container.sh` (a distrobox with the build dependencies),
  `scripts/vm/vm-box.sh` (quickemu in a distrobox), criterion benchmarks, a budget baseline, DOM tests
  that run in the real webview.

### Changed
- `click`, `dblclick`, `tap`, `keyboard.press` and `keyboard.type` wait one animation frame after the
  input instead of two, so a click takes about as long as in stock Playwright (33 ms at 60 Hz
  instead of 50 ms).
