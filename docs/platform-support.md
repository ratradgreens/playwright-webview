# Platform support

Each row is a Playwright feature. "Works" means the end-to-end suite covers it on that webview.
"Planned" means the phase for that platform has not been done. "Not supported" means the webview has
no way to do it; the command returns an error that names the platform.

Status of the next backends (unreleased): the WebView2 backend (Chrome DevTools Protocol through
WebView2's own API, so it reports as `chromium`) and the WKWebView backend (named content world,
proxied navigation and UI delegates, synthesized `NSEvent`s) are written and build for their
targets. Their columns change to "Works" only when the end-to-end suite passes on them: on Windows
in the `windows-e2e` CI job, on macOS in a test VM or on Apple hardware. Until then they are
"Planned".

| Feature | WebKitGTK (Linux) | WebView2 (Windows) | WKWebView (macOS) | Android WebView | WKWebView (iOS) |
| --- | --- | --- | --- | --- | --- |
| Connect with `webkit.connect` | Works | Planned | Planned | Planned | Planned |
| `goto`, `reload`, `goBack`, `goForward` | Works | Planned | Planned | Planned | Planned |
| `setContent`, `content` | Works | Planned | Planned | Planned | Planned |
| Locators: CSS, text, role, label, test id, XPath, chains, filters | Works | Planned | Planned | Planned | Planned |
| Actions: click, fill, press, type, check, select, hover, drag | Works | Planned | Planned | Planned | Planned |
| File inputs (`setInputFiles`) | Works | Planned | Planned | Planned | Planned |
| `expect` matchers with auto-retry | Works | Planned | Planned | Planned | Planned |
| `evaluate`, `evaluateHandle`, element handles, `page.$`, `page.$$` | Works | Planned | Planned | Planned | Planned |
| Keyboard and mouse | Works | Planned | Planned | Planned | Planned |
| Undo and redo with `Control+Z` / `Control+Shift+Z` | Not yet | Planned | Planned | Planned | Planned |
| Screenshots of page and elements (PNG) | Works | Planned | Planned | Planned | Planned |
| Screenshots as JPEG | Not yet | Planned | Planned | Planned | Planned |
| Dialogs (`alert`, `confirm`, `prompt`) | Works | Planned | Planned | Planned | Planned |
| Console messages and page errors | Works | Planned | Planned | Planned | Planned |
| `addInitScript` | Works | Planned | Planned | Planned | Planned |
| `addScriptTag`, `addStyleTag` with inline content | Works | Planned | Planned | Planned | Planned |
| `addScriptTag`, `addStyleTag` with `url` | Not yet | Planned | Planned | Planned | Planned |
| File inputs with a directory | Not yet | Planned | Planned | Planned | Planned |
| `setViewportSize` | Works | Planned | Planned | Planned | Planned |
| Frames other than the main frame | Not yet | Planned | Planned | Planned | Planned |
| `newContext`, `newPage` | Not supported | Not supported | Not supported | Not supported | Not supported |
| Network interception (`route`), HAR | Not supported | Planned | Not supported | Planned | Not supported |
| Tracing, video | Not yet | Not yet | Not yet | Not yet | Not yet |

"Not yet" means the webview could support it and it is on the list for a later release.

How some rows work on WebKitGTK:

- Drag: when the source is draggable (`draggable="true"`, a link or an image), the agent sends the HTML5 drag events (`dragstart`, `dragenter`, `dragover`, `drop`, `dragend`) from the page script, because WebKitGTK hands such drags to GTK, which synthesized input cannot finish. Other elements are dragged with mouse events.
- File inputs: files from the test machine are streamed to the app first, so `setInputFiles(path)` works when the client runs elsewhere.

## Why some features are not supported

| Feature | Reason |
| --- | --- |
| `newContext`, `newPage` | The app owns its one webview; the agent does not create windows. |
| Network interception on WebKitGTK and WKWebView | These webviews have no API to pause and change requests. WebView2 and Android have one. |

On platforms without a backend, `attach()` returns `Error::Unsupported`.

On WebKitGTK, `keyboard.press('Control+Z')` does not undo yet, although other editing keys (arrows,
Backspace, Delete, `Control+A`, `Shift+Home`) work. `page.evaluate(() => document.execCommand('undo'))`
undoes the last edit in the meantime.
