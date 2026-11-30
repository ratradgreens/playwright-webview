# Test fixture

`playwright-webview/test` extends Playwright Test with an `app` fixture and replaces `context` and
`page` with the app's own.

```ts
import { test, expect } from 'playwright-webview/test';

test('saves', async ({ page, app }) => {
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText('Saved')).toBeVisible();
  console.log(app.endpoint);
});
```

## Options

Set them in `playwright.config.ts` under `use`, per project, or with `test.use()` in a file.

| Option | Default | Meaning |
| --- | --- | --- |
| `appExecutable` | `PLAYWRIGHT_WEBVIEW_APP` | Path to the app binary. |
| `appArgs` | `[]` | Arguments for the app. |
| `appEnv` | `{}` | Extra environment variables for the app. |

## Lifetime

The app starts once per worker and is shared by that worker's tests. Pages are not reset between
tests, because the app owns its one webview. Start each test from a known state, for example with
`await page.goto(...)` or by reloading. To get a fresh app per file, run with `--workers=1` and
`test.describe.configure({ mode: 'serial' })`, or call `launchApp` yourself in `beforeAll`.

Each app accepts one Playwright client at a time, so run one worker per app instance. Several workers
each start their own app.
