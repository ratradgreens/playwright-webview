# Platform support

Each row is a Playwright feature. "Works" means the end-to-end suite covers it on that webview.
"Planned" means the phase for that platform has not been done. "Not supported" means the webview has
no way to do it; the command returns an error that names the platform.

The WebView2 backend (Chrome DevTools Protocol through WebView2's own API, so it reports as
`chromium`) passes the end-to-end suite in the `windows-e2e` CI job and is in `main`, not yet in a
release. The WKWebView backend (named content world, proxied navigation and UI delegates,
synthesized `NSEvent`s) is written and builds for macOS; its column changes to "Works" only when the
suite passes on it, in a test VM or on Apple hardware. Until then it is "Planned".

| Feature | WebKitGTK (Linux) | WebView2 (Windows) | WKWebView (macOS) | Android WebView | WKWebView (iOS) |
| --- | --- | --- | --- | --- | --- |
| Connect with `webkit.connect` | Works | Works | Planned | Planned | Planned |
| `goto`, `reload`, `goBack`, `goForward` | Works | Works | Planned | Planned | Planned |
| `setContent`, `content` | Works | Works | Planned | Planned | Planned |
| Locators: CSS, text, role, label, test id, XPath, chains, filters | Works | Works | Planned | Planned | Planned |
| Actions: click, fill, press, type, check, select, hover, drag | Works | Works | Planned | Planned | Planned |
| File inputs (`setInputFiles`) | Works | Works | Planned | Planned | Planned |
| `expect` matchers with auto-retry | Works | Works | Planned | Planned | Planned |
| `evaluate`, `evaluateHandle`, element handles, `page.$`, `page.$$` | Works | Works | Planned | Planned | Planned |
| Keyboard and mouse | Works | Works | Planned | Planned | Planned |
| Undo and redo with `Control+Z` / `Control+Shift+Z` | Not yet | Planned | Planned | Planned | Planned |
| Screenshots of page and elements (PNG) | Works | Works | Planned | Planned | Planned |
| Screenshots as JPEG | Not yet | Planned | Planned | Planned | Planned |
| Dialogs (`alert`, `confirm`, `prompt`) | Works | Works | Planned | Planned | Planned |
| Console messages and page errors | Works | Works | Planned | Planned | Planned |
| `addInitScript` | Works | Works | Planned | Planned | Planned |
| `addScriptTag`, `addStyleTag` with inline content | Works | Works | Planned | Planned | Planned |
| `addScriptTag`, `addStyleTag` with `url` | Not yet | Planned | Planned | Planned | Planned |
| File inputs with a directory | Not yet | Planned | Planned | Planned | Planned |
| `setViewportSize` | Works | Works | Planned | Planned | Planned |
| Child frames (`page.frames()`, `frame.evaluate`, locators and actions in iframes, any origin) | Works | Planned | Planned | Planned | Planned |
| `frameLocator`, `locator.contentFrame()`, `frame.frameElement()` | Not yet | Planned | Planned | Planned | Planned |
| `context.newPage` (the app creates the webview, see below) | Works | Planned | Planned | Planned | Planned |
| `newContext` | Not supported | Not supported | Not supported | Not supported | Not supported |
| `exposeFunction`, `exposeBinding` (page and context) | Works | Planned | Planned | Planned | Planned |
| Network interception (`route`, `unroute`) of `fetch` and `XMLHttpRequest` | Works | Planned | Planned | Planned | Planned |
| `context.cookies`, `addCookies`, `clearCookies` (the webview's own cookie store) | Works | Planned | Planned | Planned | Planned |
| `context.request` / `page.request` (`get`, `post`, `fetch`...) with the webview's cookies | Works | Planned | Planned | Planned | Planned |
| `route` of navigations, images, scripts and other subresources; HAR | Not supported | Planned | Not supported | Planned | Not supported |
| Tracing, video | Not yet | Not yet | Not yet | Not yet | Not yet |

"Not yet" means the webview could support it and it is on the list for a later release.

How some rows work on WebKitGTK:

- Drag: when the source is draggable (`draggable="true"`, a link or an image), the agent sends the HTML5 drag events (`dragstart`, `dragenter`, `dragover`, `drop`, `dragend`) from the page script, because WebKitGTK hands such drags to GTK, which synthesized input cannot finish. Other elements are dragged with mouse events.
- File inputs: files from the test machine are streamed to the app first, so `setInputFiles(path)` works when the client runs elsewhere.
- `route`: the agent wraps `fetch` and `XMLHttpRequest` in every document of the page before page scripts run, and asks the client about each matching request. `fulfill`, `abort`, `continue` (with a new url, method, headers or body) and `fallback` work. Requests the page makes in other ways (navigations, `<img>`, `<script>`, CSS) are not seen, because WebKitGTK has no API to pause them.
- Child frames: WebKitGTK runs app scripts in the top frame only, so a small agent in every frame relays calls down with `postMessage` (with a token page scripts cannot read) and reports frames, navigations and detaches. Each frame keeps its `Frame` object across its own navigations. `frame.evaluate` runs in the frame's main world; where the frame's Content-Security-Policy forbids `eval`, it runs in the agent's isolated world instead (the DOM is the same, page globals are not visible). Frames without a loaded document of their own (`about:blank`, `srcdoc`) are not listed.
- Cookies: read and written through WebKit's cookie manager, so the page sees them at once. `cookies()` with no URL lists every cookie and needs WebKitGTK 2.42 or newer; with URLs it works on any version.
- `context.request`: HTTP is sent from the app process (not the page, so CORS does not apply) with the store's cookies for each URL, the webview's user agent, and `Set-Cookie` answers written back to the store. Redirects, `params`, `data`, `form`, `multipart`, `maxRedirects`, `maxRetries`, `failOnStatusCode` and `timeout` work; `ignoreHTTPSErrors` is refused. In a browser or webview, pass multipart file contents as the `Buffer` that `playwright-webview/client` exports.
- `context.newPage`: the app owns its windows, so it registers a handler with `Agent::on_new_page` that creates a webview and adds it with `Agent::add_page`. Without a handler `newPage` fails with an error that says so.

## Why some features are not supported

| Feature | Reason |
| --- | --- |
| `newContext` | All pages share the app's one browser profile (cookies, storage); a webview cannot be given a separate one from outside. |
| Interception of navigations and subresources on WebKitGTK and WKWebView | These webviews have no API to pause and change requests; only the page's own `fetch` and `XMLHttpRequest` can be wrapped. WebView2 and Android have one. |

On platforms without a backend, `attach()` returns `Error::Unsupported`.

On WebKitGTK, `keyboard.press('Control+Z')` does not undo yet, although other editing keys (arrows,
Backspace, Delete, `Control+A`, `Shift+Home`) work. `page.evaluate(() => document.execCommand('undo'))`
undoes the last edit in the meantime.
