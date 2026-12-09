# Changelog

All notable changes are listed here. The format follows Keep a Changelog and versions follow semver.

## Unreleased

### Fixed
- WebKitGTK in Tauri (and any wry app with an IPC handler): the agent's in-page messages reached the
  host's IPC too, because wry listens to every script message handler of the webview. Tauri answers each
  message it cannot parse with a console error, which the agent reported through the same channel: an
  endless loop that kept the main thread busy as soon as a page logged anything. The agent's handlers
  are now registered "with reply" (WebKit's other message signal), which hosts do not listen to.
- WebKitGTK: `type`, `press` and `pressSequentially` could return before the last keys reached the page
  (WebKit queues key events), so a following `inputValue` missed characters and they landed in the next
  focused field. The agent now waits until the document has seen every keyup.
- WebKitGTK: a webview attached after its first blank document loaded (Tauri's `with_webview`) made
  `context.newPage()` wait 5 s and started without the page scripts; that blank document is now loaded again.

### Changed
- `context.request` no longer bundles rustls on desktop: it uses GIO's TLS on Linux (glib-networking, the
  stack WebKitGTK already loads, so no OpenSSL version is linked) and the OS's TLS on Windows and macOS
  (native-tls). Android keeps rustls.

### Added
- Embedded mode (`Agent`, feature `embedded`): the app runs `playwright-webview/client` in one of its own
  webviews and relays protocol messages over its own IPC (`Agent::connect`). Nothing listens on a socket,
  so it is allowed in release builds. Several pages per agent (`Agent::add_page`), `context.newPage`
  through an app handler (`Agent::on_new_page`), `page.close`, context `addInitScript`, `exposeFunction`
  and `exposeBinding` on pages and the context, `bringToFront`.
- `route` and `unroute` on pages and the context for `fetch` and `XMLHttpRequest` on WebKitGTK:
  `fulfill`, `abort`, `continue` with changes, `fallback`.
- `context.cookies`, `addCookies` and `clearCookies` on the webview's cookie store (WebKitGTK), and
  `context.request` / `page.request` over HTTP from the app with the store's cookies, the webview's user
  agent and `Set-Cookie` written back. `playwright-webview/client` exports `Buffer` for multipart files.
- Child frames on WebKitGTK: `page.frames()`, `frameattached` / `framenavigated` / `framedetached`, and
  evaluate, locators, clicks, typing and element handles inside same-origin, cross-origin and nested
  iframes.
- Android backend for embedded mode: every WebView the app passes to `Pwwv.attach` is a page of the agent
  registered with `Agent::attach_android()`, with `newPage` through `Pwwv.setPageFactory`, routes, cookies,
  `context.request`, child frames and dialogs. `examples/android-minimal/scenarios.mjs` runs the embedded
  scenarios against it on an emulator or device.
- `examples/embedded`: a tao/wry app that drives its own webviews with scenarios in
  `examples/embedded/scenarios`.
- `playwright-webview/client`: Playwright's own client, built for browsers and webviews, with
  `connectTransport(transport)` for any message channel (Tauri IPC, postMessage, WebSocket). An app can run
  Playwright automation inside itself, without Node. The npm tarball budget rises to 200 KB for it. It
  includes a `Buffer` polyfill (the `buffer` package), which Playwright's client needs for binary fields.
- Playwright 1.65.1 protocol server on `127.0.0.1` with a token, gated by `PLAYWRIGHT_WEBVIEW=1`.
- WebKitGTK backend (Linux) and `wry::WebView` support.
- In-page script with selector engines, actionability checks and web-first assertions.
- Generic host-to-page bridge crate and generated protocol types crate.
- `scripts/compare.sh` and [Compared with stock Playwright](docs/comparison.md): disk, start, per-command
  time, memory and idle CPU against Playwright's own Chromium and WebKit.
- WebView2 backend (Windows), not yet verified end to end: CDP through `CallDevToolsProtocolMethod`,
  an isolated world per document, input through `Input.dispatch*`, dialogs with deferrals. It reports
  as `chromium`; the npm `connect()` picks the engine for the platform. CI runs the e2e suite on
  `windows-latest`.
- WKWebView backend (macOS), not yet verified end to end: calls in a named `WKContentWorld`, proxied
  navigation and UI delegates that forward to the app's own, synthesized `NSEvent` input, snapshots.
- `scripts/vm/qmp.py`: screenshots, clicks and typing in a headless test VM over QMP. `create-vms.sh`
  checks every download and says which files need a manual browser download.
- Contributor tooling: `scripts/dev-container.sh` (a distrobox with the build dependencies),
  `scripts/vm/vm-box.sh` (quickemu in a distrobox), criterion benchmarks, a budget baseline, DOM tests
  that run in the real webview.

### Changed
- `click`, `dblclick`, `tap`, `keyboard.press` and `keyboard.type` wait one animation frame after the
  input instead of two, so a click takes about as long as in stock Playwright (33 ms at 60 Hz
  instead of 50 ms).
