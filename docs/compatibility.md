# Compatibility

| playwright-webview | Playwright clients | Protocol |
| --- | --- | --- |
| 0.1.x, 0.2.x | 1.65.x | `third_party/playwright/spec` from v1.65.1 |

The client checks the server version on connect. A client with another major.minor version gets
HTTP 428 and a message naming both versions.

The agent serves Playwright's wire protocol, so any client at 1.65.x can connect. These are tested by
`scripts/clients-smoke.sh` (see `examples/clients/`):

| Client | Package | Tested |
| --- | --- | --- |
| JavaScript | `@playwright/test` or `playwright-core` 1.65.x | Yes, every push (full e2e suite) |
| Python | `playwright` 1.65.1 | Yes, smoke test |
| Rust | `playwright-rs` 0.21.1 (Playwright 1.65.1) | Yes, smoke test |
| Java, .NET | `com.microsoft.playwright` / `Microsoft.Playwright` 1.65.x | Not yet tested |

To move to a new Playwright version, run `scripts/update-playwright.sh <version>`, which refreshes the
spec, regenerates the protocol types and updates the pinned version in the README, the npm peer
dependency and this file. Then run the conformance suite.

## Webview versions

| Backend | Minimum |
| --- | --- |
| WebKitGTK | 2.40 (webkit2gtk-4.1 API) |
