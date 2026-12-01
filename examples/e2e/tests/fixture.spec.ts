// The playwright-webview/test fixture: `page` is the app's page.
import { test, expect } from 'playwright-webview/test';
import { android, appBin } from './app';

test.use({ appExecutable: appBin });
test.skip(android, 'the fixture starts a desktop app');

test('fixture page is the app page', async ({ page }) => {
  await expect(page.getByRole('heading', { name: 'wry-minimal' })).toBeVisible();
  await page.getByRole('button', { name: 'go' }).click();
  await expect(page.getByRole('button')).toHaveText('clicked');
});

test('fixture app is shared within the worker', async ({ app, page }) => {
  expect(app.page).toBe(page);
  expect(app.endpoint).toMatch(/^ws:\/\/127\.0\.0\.1:/);
});
