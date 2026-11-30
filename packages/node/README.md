# playwright-webview

Unofficial community project. Not affiliated with or endorsed by Microsoft or the Playwright team.

Drive a native app's system webview with Playwright. The app embeds the Rust crate
[`playwright-webview`](https://crates.io/crates/playwright-webview) in its debug builds; this package
starts the app and connects Playwright to it.

Requires Node.js 20 or newer and `playwright-core` (or `@playwright/test`) 1.65.x.

## Start an app and connect

```ts
import { launchApp } from 'playwright-webview';

const app = await launchApp({ executable: './target/debug/my-app' });
await app.page.getByRole('button', { name: 'Save' }).click();
await app.close();
```

`launchApp` sets `PLAYWRIGHT_WEBVIEW=1`, waits for the `PLAYWRIGHT_WEBVIEW_ENDPOINT=` line and returns
`{ browser, context, page, endpoint, process, close }`. Use `connect(endpoint)` for an app that is
already running.

## Test fixture

```ts
// playwright.config.ts
export default { use: { appExecutable: './target/debug/my-app', appArgs: [] } };

// app.spec.ts
import { test, expect } from 'playwright-webview/test';

test('saves', async ({ page }) => {
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText('Saved')).toBeVisible();
});
```

The app starts once per worker. `appExecutable` can also come from `PLAYWRIGHT_WEBVIEW_APP`.

## Native webview window

`playwright-webview/native` opens a system webview window from Node, for testing web content in
WebKitGTK and the other system webviews without writing an app:

```ts
import { launch } from 'playwright-webview/native';

const { page, close } = await launch({ url: 'http://localhost:5173' });
```

It loads a prebuilt addon from the `@ratradgreens/playwright-webview-<platform>` package for your
platform. To build it from source instead (needs Rust and the webview development files):

```bash
npx playwright-webview build
```

The addon is looked up in this order: the path in `PLAYWRIGHT_WEBVIEW_NATIVE`, a self-build in
`.playwright-webview/native/`, then the platform package.

## CLI

```
npx playwright-webview build                  build the native addon from source
npx playwright-webview doctor                 platform, addon and Playwright version check
npx playwright-webview endpoint <exe> [args]  start an app and print its endpoint
```

## License

Apache-2.0. See LICENSE and NOTICE.
