# Compatibility

| playwright-webview | Playwright clients | Protocol |
| --- | --- | --- |
| 0.1.x, 0.2.x | 1.65.x | `third_party/playwright/spec` from v1.65.1 |

The client checks the server version on connect. A client with another major.minor version gets
HTTP 428 and a message naming both versions.

Any Playwright client language works because the agent serves the wire protocol: `@playwright/test`
and `playwright-core` for Node.js, `playwright` for Python, Java and .NET, each at 1.65.x.

To move to a new Playwright version, run `scripts/update-playwright.sh <version>`, which refreshes the
spec, regenerates the protocol types and updates the pinned version in the README, the npm peer
dependency and this file. Then run the conformance suite.

## Webview versions

| Backend | Minimum |
| --- | --- |
| WebKitGTK | 2.40 (webkit2gtk-4.1 API) |
