# Platform support

## Linux, WebKitGTK

Supported: navigation (`goto`, `reload`, `goBack`, `goForward`, `setContent`), locators and all
selector engines used by `getBy*`, actions, `expect` matchers, `evaluate` and handles, keyboard,
mouse, PNG screenshots of the page and of elements, dialogs, console and page error events,
`addInitScript`, `addStyleTag`, `addScriptTag` (inline content), `setViewportSize`.

Not supported, with a clear error:

| Area | Reason |
| --- | --- |
| `browser.newContext()`, `context.newPage()` | The app owns its one webview. |
| Frames other than the main frame | Planned. |
| Network interception (`route`), HAR | No request interception API on the webview. |
| Tracing, video | Planned for a later phase. |
| JPEG screenshots | PNG only for now. |
| `addScriptTag`/`addStyleTag` with `url` | Use inline content. |

## Windows, macOS, Android, iOS

Not yet supported. `attach()` returns `Error::Unsupported` on these platforms.
