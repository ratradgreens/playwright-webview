# Architecture

```
Playwright client ──ws──▶ agent (Rust, in the app) ──bridge──▶ injected script (isolated world)
   webkit.connect()        protocol + object model              selectors, actionability, expect
                           input synthesis, screenshots         main-world helper for evaluate
```

## Processes and threads

The agent runs inside the app process. There is no async runtime.

- A listener thread accepts connections on `127.0.0.1`. One client at a time; a second gets HTTP 409.
- Each connection has a reader thread and a writer thread fed by a channel. tungstenite performs the
  HTTP upgrade only; frames are read and written by `agent/ws.rs` so one thread can block on reads
  while others write.
- Each command runs on a short-lived thread. Work that touches the webview hops to the UI thread
  (`glib::MainContext::default().invoke` on GTK) and the command thread waits for the reply with a
  deadline taken from the client's `metadata.timeout`.
- Idle CPU is zero: every thread blocks on a socket, a channel or a condition variable.

## Object model

The agent presents one pre-launched browser: `Playwright` → `Browser` (webkit) → one
`BrowserContext` → one `Page` → one main `Frame`. These objects are announced with `__create__`
during `initialize`, before the reply, so `browser.contexts()[0].pages()[0]` is ready at once.
Events are sent only after `initialize` has been answered, under the same lock that guards page
state, so the client never sees an event for an object it does not know yet.

## The bridge

`playwright-webview-bridge` installs a tiny shim (`__pwwvBridge`) and the payload script in an
isolated script world named `pwwv`. Host calls go through `call_async_javascript_function` with a
body that awaits the registered handler and returns JSON. When the shim is missing (after a
navigation) the body returns a sentinel and the host installs the shim and retries once.

Events from the page (DOMContentLoaded, console, page errors) are posted to a script message handler
in batches flushed on the next animation frame or after 32 ms.

## Findings from the Playwright source and from WebKitGTK

These were confirmed by reading Playwright 1.65.1 and by testing:

- Message ids sent by the client can be strings (`"abcd@2"`), not only numbers. The agent keeps the
  raw JSON id and echoes it unchanged.
- `__waitInfo__` and `__abort__` get no reply.
- The client sends `User-Agent: Playwright/<version>`. A different major.minor gets HTTP 428 with the
  same text the Playwright server uses, so the client prints a clear version error.
- The client validates every event against the protocol schema. A missing required field (for example
  `location` in `pageError`) is a validation error that closes the page on the client side.
- `expect` runs in the page: the server polls until `matches !== isNot`; on failure it returns
  `errorDetails` with the received value, `timedOut` and the log, and the client builds the message.
- JavaScriptCore error stacks do not start with `Name: message` as V8 stacks do. The agent prepends
  it so client error messages read the same as with Chromium.
- `CustomEvent.detail` set in one script world reads as `null` in another. Element handles are passed
  between the isolated world and the main world with synchronous `UIEvent`s, whose `detail` is a
  native integer readable in every world.
- Strings returned from JavaScript through GLib are C strings: a value starting with a NUL character
  arrives empty. The bridge sentinel avoids NUL.
- WebSocket control frames (ping) may arrive between the fragments of a data message; the frame
  reader keeps the partial message across them.

## Input

Input is synthesized as native toolkit events (GDK on Linux) and delivered with `gtk_main_do_event`,
so pages receive trusted events with real coordinates. A synthetic clock moves 2 seconds per single
click so separate clicks never merge into a double click.

## Screenshots

WebKitGTK `get_snapshot` renders the visible region to a cairo surface, which is clipped and encoded
as PNG. JPEG is not supported yet.
