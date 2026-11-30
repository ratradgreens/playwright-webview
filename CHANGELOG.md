# Changelog

All notable changes are listed here. The format follows Keep a Changelog and versions follow semver.

## Unreleased

### Added
- Playwright 1.65.1 protocol server on `127.0.0.1` with a token, gated by `PLAYWRIGHT_WEBVIEW=1`.
- WebKitGTK backend (Linux) and `wry::WebView` support.
- In-page script with selector engines, actionability checks and web-first assertions.
- Generic host-to-page bridge crate and generated protocol types crate.
