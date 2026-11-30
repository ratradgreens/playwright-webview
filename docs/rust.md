# Rust usage

## attach

```rust
pub fn attach<W: Attachable + ?Sized>(webview: &W) -> Result<Handle, Error>
```

Call it on the UI thread after the webview is created. It returns at once (measured 0.24 ms on
Linux). What it does depends on the build and the environment:

| `automation` feature | `PLAYWRIGHT_WEBVIEW` | Result |
| --- | --- | --- |
| off | any | `Ok(Handle)` with no endpoint. The function is empty and adds 0 bytes. |
| on | not `1` | `Ok(Handle)` with no endpoint. Nothing starts. |
| on | `1` | Starts the agent and prints the endpoint. |

`Handle::endpoint()` returns the `ws://` URL when the agent is running. The agent runs until the
process exits; dropping the handle does not stop it.

## Supported webview types

| Type | Feature |
| --- | --- |
| `wry::WebView` | `wry` |
| `webkit2gtk::WebView` | `webkitgtk` |

## Errors

| Variant | Meaning |
| --- | --- |
| `Error::Unsupported` | The platform has no backend yet. |
| `Error::Bind` | The loopback port could not be opened, for example the port in `PLAYWRIGHT_WEBVIEW_PORT` is in use. |
| `Error::AlreadyAttached` | `attach` was called a second time in this process. |

## Release builds

`automation` in a release build fails with a compile error unless `allow-release-builds` is also
enabled. Keep the agent behind a feature such as `e2e` so normal builds never include it.

## The bridge crate

`playwright-webview-bridge` is the host-to-page channel the agent uses. It has no Playwright
knowledge and can be used on its own:

```rust
let bridge = Bridge::install(&webview, BridgeOptions { name: "myapp", payload: MY_SCRIPT });
bridge.on_event(|json| println!("{json}"));
bridge.call("ping", "{}", |reply| println!("{reply:?}"));
```

Calls run in an isolated script world, so page scripts cannot see or call the handlers.
