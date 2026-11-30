# Getting started

This page takes a Rust app with a webview from nothing to a passing Playwright test on Linux.

## 1. Add the agent to the app

```toml
[dependencies]
playwright-webview = { version = "0.2", optional = true, features = ["wry"] }

[features]
# Turn the agent on for debug and test builds only.
e2e = ["dep:playwright-webview", "playwright-webview/automation"]
```

Call `attach` once, on the UI thread, after the webview exists:

```rust
let webview = WebViewBuilder::new().with_url("app://index.html").build_gtk(vbox)?;
#[cfg(feature = "e2e")]
let _agent = playwright_webview::attach(&webview)?;
```

Build the app with the feature:

```sh
cargo build --features e2e
```

## 2. Check that the agent starts

```sh
PLAYWRIGHT_WEBVIEW=1 ./target/debug/my-app
```

The app prints one line and keeps running:

```
PLAYWRIGHT_WEBVIEW_ENDPOINT=ws://127.0.0.1:41235/3f0c...
```

Without `PLAYWRIGHT_WEBVIEW=1` nothing starts and nothing is printed.

## 3. Write a test

```sh
npm i -D @playwright/test@1.65.1 playwright-webview
```

```ts
// playwright.config.ts
import { defineConfig } from '@playwright/test';
export default defineConfig({ use: { appExecutable: './target/debug/my-app' } });
```

```ts
// tests/app.spec.ts
import { test, expect } from 'playwright-webview/test';

test('button', async ({ page }) => {
  await page.getByRole('button', { name: 'go' }).click();
  await expect(page.getByRole('button')).toHaveText('clicked');
});
```

```sh
npx playwright test
```

The fixture starts the app once per worker, connects, and gives the test the app's page. You do not
need to install Playwright's browsers: the app's own webview is the browser.

## Next

- [Install options](install.md): prebuilt native addon, self-build, system packages.
- [Rust usage](rust.md) and [Node usage](node.md).
- [Platform support](platform-support.md): what works on each webview.
