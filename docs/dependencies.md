# Dependencies

Allowed without discussion: serde, serde_json, tungstenite, getrandom, base64 and the platform crates
for each webview. Anything else needs an entry here with the reason.

| Crate | Used by | Why |
| --- | --- | --- |
| serde, serde_json | agent, protocol | Protocol messages. `raw_value` keeps message ids and params unparsed until needed. |
| tungstenite | agent | WebSocket HTTP upgrade only (`handshake` feature, no TLS). |
| getrandom | agent | The 128-bit endpoint token. |
| base64 | agent | Screenshots and file payloads. |
| webkit2gtk, gtk, glib, gdk-sys, gtk-sys, glib-sys, gobject-sys | WebKitGTK backend | The webview and native input events. |
| javascriptcore-rs | bridge, WebKitGTK backend | Reading values returned by `call_async_javascript_function`. |
| cairo-rs | WebKitGTK backend | Encoding snapshots as PNG. |
| wry | `wry` feature | Accepting a `wry::WebView` in `attach`. Optional. |

The Node package has no runtime dependencies. `playwright-core` is a peer dependency pinned to the
supported version.

## Development only

These are never shipped to users of the crates or the npm package.

| Package | Used by | Why |
| --- | --- | --- |
| esbuild, typescript | `injected` | Building and type-checking the in-page script. |
| vitest | `injected` | Unit tests of the DOM-free parts of the in-page script. DOM tests run in the real webview instead. |
| yaml | `scripts/gen-protocol.mjs` | Reading Playwright's `protocol.yml`. |
| @playwright/test | `examples/e2e` | The end-to-end specs, run with the official test runner. |
| criterion | `benches` | Micro-benchmarks of the agent's message handling (`scripts/bench.sh`). |
| samply, cargo-bloat, cargo-llvm-lines | `scripts/profile.sh`, `scripts/bloat.sh` | Optional; installed by hand with `cargo install --locked`. |
