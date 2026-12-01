# playwright-webview

Unofficial community project. Not affiliated with or endorsed by Microsoft or the Playwright team.

playwright-webview lets a native app expose its system webview to Playwright. You add a small Rust
agent to a debug build of the app; it serves Playwright's own wire protocol on `127.0.0.1`, so the
standard Playwright clients connect with `webkit.connect()` and drive the page as if it were a browser
Playwright had launched. The JavaScript, Python and Rust (`playwright-rs`) clients are tested.

| Webview | Platform | Status |
| --- | --- | --- |
| WebKitGTK 4.1 | Linux | Works (Phase 1) |
| WebView2 | Windows | Works (in `main`, unreleased) |
| Android WebView | Android | Planned |
| WKWebView | macOS | Planned |
| WKWebView | iOS | Planned |

Pinned Playwright version: **1.65.1**. See [Compatibility](docs/compatibility.md).

## Compared with stock Playwright

Same page and workload, median of 300 runs per command, on Linux (WebKitGTK 2.50.6):

| | Browser download | First command | click | Memory (PSS) | Processes |
| --- | --- | --- | --- | --- | --- |
| Playwright, Chromium headless shell | 281 MB | 122 ms | 33.4 ms | 208 MB | 6 |
| Playwright, WebKit headless | 277 MB | 687 ms | 32.3 ms | 303 MB | 4 |
| playwright-webview, the app's WebKitGTK | none (0.64 MB added to the app) | 397 ms | 33.4 ms | 275 MB | 3 |

The playwright-webview row includes starting the app and its window. Method and every column:
[Compared with stock Playwright](docs/comparison.md); `scripts/compare.sh` reproduces it.

## Rust side

```toml
[dependencies]
playwright-webview = { version = "0.1", features = ["wry"] }

[features]
# Turn the agent on for debug and test builds only.
e2e = ["playwright-webview/automation"]
```

```rust
let webview = WebViewBuilder::new().with_url("app://index.html").build_gtk(vbox)?;
let _agent = playwright_webview::attach(&webview)?;
```

With `automation` off, `attach` is an empty function and the agent adds 0 bytes. With it on, the agent
starts only when the environment variable `PLAYWRIGHT_WEBVIEW=1` is set, and prints one line:

```
PLAYWRIGHT_WEBVIEW_ENDPOINT=ws://127.0.0.1:PORT/TOKEN
```

The same line is written to the file named by `PLAYWRIGHT_WEBVIEW_ENDPOINT_FILE` when that is set.

Backends can also be attached directly: a `webkit2gtk::WebView` implements the same trait with the
`webkitgtk` feature.

## Test side

```sh
npm i -D playwright-webview @playwright/test@1.65.1
```

```ts
// playwright.config.ts: use: { appExecutable: './target/debug/my-app' }
import { test, expect } from 'playwright-webview/test';

test('click', async ({ page }) => {
  await page.getByRole('button', { name: 'go' }).click();
  await expect(page.getByRole('button')).toHaveText('clicked');
});
```

The fixture starts the app with `PLAYWRIGHT_WEBVIEW=1`, reads the endpoint and connects. Outside the
test runner, `launchApp({ executable })` does the same, and `connect(endpoint)` attaches to an app that
is already running. Any other Playwright 1.65 client can use `webkit.connect(endpoint)` directly.

Documentation: [getting started](docs/getting-started.md), [install](docs/install.md),
[Rust](docs/rust.md), [Node](docs/node.md), [test fixture](docs/test-fixture.md),
[configuration](docs/configuration.md), [security model](docs/security.md),
[troubleshooting](docs/troubleshooting.md), [how we work](docs/how-we-work.md).

## What works

Navigation, locators (CSS, text, role, label, test id, XPath, `>>` chains and filters), actions (click,
fill, press, type, check, select, hover, drag, file inputs), web-first assertions (`expect` with
auto-retry), `evaluate` and handles, keyboard and mouse, screenshots (PNG), dialogs, console and page
errors, history, `setContent`, `addInitScript`. Commands that a webview cannot support (new pages,
contexts, tracing, network interception) return a clear error naming the platform. See
[Platform support](docs/platform-support.md).

## Security

- The `automation` feature is off by default.
- Release builds with `automation` fail to compile unless `allow-release-builds` is also set.
- The server binds to `127.0.0.1` only and requires a random 128-bit token in the URL.
- It starts only when `PLAYWRIGHT_WEBVIEW=1` is set.
- One client at a time; a second connection is refused.

Details: [security model](docs/security.md). Report vulnerabilities as described in
[SECURITY.md](SECURITY.md).

## Size and speed

| Budget | Limit | Measured |
| --- | --- | --- |
| Added to a stripped release binary, automation on | 1.5 MB | 0.62 MB (Linux x64) |
| Added with automation off | 0 bytes | 0 bytes |
| In-page script, minified | 40 KB | 30.8 KB |
| In-page script, gzip | 15 KB | 11.0 KB |
| `attach()` to endpoint ready | 30 ms | 0.24 ms |
| Agent time per command, p50 (release build) | 1 ms | 0.20 ms |
| npm package tarball | 100 KB | 13 KB |

Measured on Linux x64 by `scripts/budget.sh` and `scripts/pack-check.sh`; CI fails when a limit is exceeded.

## Repository

- `crates/playwright-webview`: the agent.
- `crates/playwright-webview-bridge`: generic host-to-page bridge (usable without Playwright).
- `crates/playwright-webview-protocol`: protocol types generated from Playwright's `protocol.yml`.
- `injected/`: the in-page script (TypeScript, built with esbuild).
- `examples/`: a minimal wry app and the end-to-end tests.
- `docs/`: architecture, compatibility, dependencies, platform support, publishing.

## License

Apache-2.0. Parts are adapted from Playwright, Copyright (c) Microsoft Corporation. See [NOTICE](NOTICE).
