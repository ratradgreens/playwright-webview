// @playwright/test fixtures: `app` (one app per worker) and `page` (the app's page).
//
//   // playwright.config.ts
//   use: { appExecutable: './target/debug/my-app', appArgs: [] }
//
//   // spec
//   import { test, expect } from 'playwright-webview/test';
//   test('works', async ({ page }) => { await expect(page.getByRole('heading')).toBeVisible(); });
import { test as base, expect } from '@playwright/test';
import { launchApp, type App } from './index.js';

export { expect };

export interface AppOptions {
  /** Path to the app's executable. Falls back to the PLAYWRIGHT_WEBVIEW_APP environment variable. */
  appExecutable: string | undefined;
  appArgs: string[];
  appEnv: Record<string, string>;
}

export const test = base.extend<{}, AppOptions & { app: App }>({
  appExecutable: [undefined, { option: true, scope: 'worker' }],
  appArgs: [[], { option: true, scope: 'worker' }],
  appEnv: [{}, { option: true, scope: 'worker' }],
  app: [
    async ({ appExecutable, appArgs, appEnv }, use) => {
      const executable = appExecutable ?? process.env.PLAYWRIGHT_WEBVIEW_APP;
      if (!executable) throw new Error('set use.appExecutable in playwright.config or PLAYWRIGHT_WEBVIEW_APP');
      const app = await launchApp({ executable, args: appArgs, env: appEnv });
      await use(app);
      await app.close();
    },
    { scope: 'worker', timeout: 60_000 },
  ],
}).extend({
  context: async ({ app }, use) => use(app.context),
  page: async ({ app }, use) => use(app.page),
});
