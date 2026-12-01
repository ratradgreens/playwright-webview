# Troubleshooting

## Nothing is printed when the app starts

- Check that `PLAYWRIGHT_WEBVIEW=1` is set in the app's environment.
- Check that the app was built with the `automation` feature (through your own feature such as `e2e`).
- Check that `attach` is called after the webview is created and on the UI thread.

## "Playwright version mismatch" or HTTP 428

The client's Playwright version differs from the one the agent speaks. Install the pinned version:

```sh
npm i -D @playwright/test@1.65.1
```

See [Compatibility](compatibility.md).

## HTTP 401

The URL does not contain the current token. The token changes every time the app starts; read the
endpoint again.

## HTTP 409

Another client is connected. Close it, or start a second app instance.

## "not supported on this webview"

The command needs a feature the webview does not have, such as a second page or network interception.
See [Platform support](platform-support.md).

## The native addon is not found

Run `npx playwright-webview doctor` to see where it looked, then either install the platform package
or run `npx playwright-webview build`.

## "ERROR: invalid option: JSC_SIGNAL_FOR_GC=40" on Linux

Harmless. `launch` from `playwright-webview/native` runs WebKitGTK inside the Node process and sets
`JSC_SIGNAL_FOR_GC=40`, because JavaScriptCore's garbage collector otherwise uses `SIGUSR1`, which
Node needs for its inspector. WebKit reads the variable, and JavaScriptCore's option parser, which
does not know it, prints this line. Set `JSC_SIGNAL_FOR_GC` yourself to choose another signal.

## Memory grows during a long test run

Each `fill`, `type` or `insertText` is one undo step, and WebKit keeps the undo history for the life
of the webview, also across navigations and `setContent`. Measured on WebKitGTK 2.50 with no agent
involved, a step costs about 5 KB, mostly in the web process. A suite with a few hundred fills adds a
few MB; a run with tens of thousands adds hundreds. The test fixture starts one app per worker, so
splitting a very long run over more test files and workers, or restarting the app with a new
`app` fixture scope, bounds it. The agent's own memory does not grow; `scripts/soak.sh` checks that.

WebKitGTK 2.52 also keeps a copy of every key event in the app process, about 100 bytes per key
press or release, whether or not anything on the page is editable. Real keyboard input does the same
(measured with `xdotool` and the agent switched off), so it is not caused by how the agent sends keys.
Ten thousand typed characters add about 2 MB. Mouse buttons are kept too, about 50 bytes per press
or release, so ten thousand clicks add about 1 MB. The same remedies apply.

Script results reach the app process as JavaScript values in WebKit's shared context, which are
freed only by its garbage collector. The agent asks for a collection every five seconds, so they do
not pile up between commands.

## The app's memory grows while the page animates (Linux, tao)

tao 0.38 and older queue one redraw notification per GTK frame and, under `ControlFlow::Wait`, only
take them off the queue when another event arrives, one per loop turn. A page that keeps repainting
therefore grows the app process by about 16 bytes per frame, with or without this agent. The fix is
[tao#1336](https://github.com/tauri-apps/tao/pull/1336); `scripts/soak.sh` builds with it
(`scripts/patches/tao-redraw-queue.patch`) so that it measures the agent alone.

## Seeing what happens

Set `PLAYWRIGHT_WEBVIEW_DEBUG=1` for the app. Every protocol message and bridge call is printed to
stderr, along with the time `attach` took.

## Compile error "refused in release builds"

`automation` is on in a release build. Use a debug build for tests, or add `allow-release-builds` for
a build that is never shipped.
