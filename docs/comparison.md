# Compared with stock Playwright

Stock Playwright launches a browser it downloaded. playwright-webview drives the webview already inside
your app, which on Linux is the system's WebKitGTK. The two answer different questions: stock
Playwright tests a web page in a browser; playwright-webview tests your app in the webview your users
get. The numbers below show what each costs on the same page and workload.

`scripts/compare.sh` measures them. It runs every operation a few hundred times against this page and
reports the median:

```html
<input id=i><button>go</button><ul><li>a<li>b<li>c</ul><p id=o></p>
```

<!-- results -->
Measured 2026-12-01, x86_64, WebKitGTK 2.50.6, 300 commands per operation.

| | Browser download | First command | evaluate | click | fill | textContent | screenshot | Memory (PSS) | Processes | Idle CPU |
|---|---|---|---|---|---|---|---|---|---|---|
| Playwright, Chromium headless shell | 281 MB | 122 ms | 0.679 ms | 33.437 ms | 2.583 ms | 0.93 ms | 34.164 ms | 207.9 MB | 6 | 0% |
| Playwright, Chromium headed | 413 MB | 415 ms | 0.722 ms | 33.359 ms | 2.879 ms | 0.829 ms | 33.128 ms | 438 MB | 9 | 0.4% |
| Playwright, WebKit headless | 277 MB | 687 ms | 0.368 ms | 32.267 ms | 1.922 ms | 0.429 ms | 31.277 ms | 302.9 MB | 4 | 1.2% |
| playwright-webview, system WebKitGTK | 0.64 MB added to the app, 50 KB npm package | 397 ms | 0.757 ms | 33.428 ms | 1.272 ms | 0.542 ms | 12.478 ms | 274.5 MB | 3 | 0.8% |
<!-- /results -->

## What the columns mean

- **Browser download**: for stock Playwright, the browser build in `~/.cache/ms-playwright`. For
  playwright-webview, the bytes the agent adds to a stripped release binary and the unpacked npm
  package; the webview itself is part of the system. Both use the same Playwright client
  (`playwright-core`, about 14 MB), which is not counted.
- **First command**: from launching the browser, or starting the app, until the first `evaluate`
  returns. For playwright-webview this includes starting the example app and its window.
- **Per command**: median time of each Playwright call, measured in the client.
- **Memory**: proportional set size (PSS) summed over every process of the browser or the app, after
  the workload. PSS splits shared pages between the processes that map them, so shared libraries are
  not counted once per process. The app's figure includes its own window and GTK, which a real app has
  anyway.
- **Idle CPU**: CPU time of the same processes over 5 seconds with a client connected and no commands.

## Reading the results

- playwright-webview adds no browser download. The engine is the one the app already loads.
- Commands go through the same Playwright client in both cases. The difference per command comes
  from the engine and from how the command reaches the page: stock Playwright talks to its patched
  browser; playwright-webview runs its in-page script in the app's webview.
- The headed and headless rows differ because a headed browser draws to a window, as the app does.
