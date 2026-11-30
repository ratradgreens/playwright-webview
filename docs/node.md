# Node usage

```ts
import { launchApp, connect } from 'playwright-webview';
```

## launchApp

```ts
const app = await launchApp({
  executable: './target/debug/my-app',
  args: ['--profile', 'test'],
  env: { RUST_LOG: 'info' },
  timeout: 30_000,
});
await app.page.getByRole('button', { name: 'Save' }).click();
await app.close();
```

It starts the app with `PLAYWRIGHT_WEBVIEW=1`, reads the `PLAYWRIGHT_WEBVIEW_ENDPOINT=` line from
stdout, connects, and returns:

| Field | Type |
| --- | --- |
| `browser` | Playwright `Browser` |
| `context` | the app's one `BrowserContext` |
| `page` | the app's `Page` |
| `endpoint` | the `ws://` URL |
| `process` | the child process |
| `close()` | disconnects, stops the app, and kills it after 3 seconds if it has not exited |

If the app exits or the timeout passes before the endpoint appears, `launchApp` rejects with an
error that names the exit code or signal.

## connect

```ts
const { browser, context, page } = await connect('ws://127.0.0.1:41235/3f0c...');
```

Use this for an app that is already running, for example one started by another tool. It is the same
as `webkit.connect(endpoint)` followed by picking the first context and page.

## Native window

```ts
import { launch } from 'playwright-webview/native';

const { page, close } = await launch({ html: '<button>go</button>', width: 800, height: 600 });
await page.getByRole('button').click();
await close();
```

`launch` opens a WebKitGTK window inside the Node process, with `url` or `html` as its content. It
needs the native addon; see [Install](install.md). Linux only for now.

## Other client languages

Any Playwright 1.65 client connects to the endpoint. In Python:

```python
browser = playwright.webkit.connect(endpoint)
page = browser.contexts[0].pages[0]
```
