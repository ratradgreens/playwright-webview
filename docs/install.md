# Install

There are two parts: the Rust crate inside the app, and a Playwright client that connects to it.

## Rust crate

```toml
playwright-webview = { version = "0.2", features = ["wry"] }
```

Pick the feature for how the app creates its webview:

| Feature | Use when |
| --- | --- |
| `wry` | The app uses wry (Tauri apps use wry). |
| `webkitgtk` | The app creates a `webkit2gtk::WebView` directly. |
| `automation` | Turns the agent on. Without it, `attach` is an empty function. |
| `allow-release-builds` | Allows `automation` in a release build. Off by default. |

`webview2`, `wkwebview` and `android` are reserved for later phases and do nothing yet.

### System packages (Linux)

The crate links against WebKitGTK 4.1, which the app already needs.

| Distribution | Packages |
| --- | --- |
| Debian, Ubuntu | `libwebkit2gtk-4.1-dev libgtk-3-dev` |
| Fedora | `webkit2gtk4.1-devel gtk3-devel` |
| Arch | `webkit2gtk-4.1` |

`scripts/doctor.sh` in the repository checks for them.

## Node package

```sh
npm i -D playwright-webview @playwright/test@1.65.1
```

`playwright-webview` has no runtime dependencies. It needs Node.js 20 or newer and either
`playwright-core` or `@playwright/test` at 1.65.x as a peer. Other client languages need no extra
package from this project: they connect with `webkit.connect(endpoint)`. See
[compatibility](compatibility.md) for which clients are tested.

## Native addon (optional)

`playwright-webview/native` opens a WebKitGTK window from Node without a Rust app, which is useful
for testing web content in the system webview. It loads a compiled addon, found in this order:

1. The file named by `PLAYWRIGHT_WEBVIEW_NATIVE`.
2. `.playwright-webview/native/playwright-webview.node` in the current folder or a parent.
3. The platform package, for example `@ratradgreens/playwright-webview-linux-x64-gnu`, installed
   automatically as an optional dependency.
4. Otherwise it throws an error that names the build command below.

### Self-build

```sh
npx playwright-webview build
```

This runs `cargo build --release -p playwright-webview-node` and copies the result to
`.playwright-webview/native/`. It checks for `cargo` and the WebKitGTK development packages first
and says which one is missing. The package has no install scripts; nothing is compiled unless you
run this command.

`npx playwright-webview doctor` prints what the loader finds.
