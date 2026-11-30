# playwright-webview-bridge

A small layer over each system webview's native JS-to-host message channel. It knows nothing about Playwright.

| Platform | Channel |
|---|---|
| Linux (WebKitGTK) | `WebKitUserContentManager` script message handler, `webkit_web_view_call_async_javascript_function` for replies |
| macOS / iOS (WKWebView) | `WKScriptMessageHandlerWithReply` (planned) |
| Windows (WebView2) | `chrome.webview.postMessage` / `WebMessageReceived` (planned) |
| Android | `WebViewCompat.addWebMessageListener`, falling back to `addJavascriptInterface` (planned) |

API: `Bridge::install(&webview, options)`, `bridge.call(method, json, reply)`, `bridge.on_event(handler)`,
`bridge.eval(js, world, reply)`. Calls are compact JSON. Page-to-host events are batched per animation frame.
All methods must be called on the UI thread; replies arrive on the UI thread.

License: Apache-2.0.
