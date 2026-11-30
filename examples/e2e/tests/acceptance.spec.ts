// Phase 1 acceptance test from the project brief, unchanged.
import { test, expect } from '@playwright/test';
import { launchApp } from './app';

test('click a button in the system webview', async () => {
  const { browser, app } = await launchApp();
  try {
    const page = browser.contexts()[0].pages()[0];
    await page.goto('data:text/html,<button onclick="this.textContent=\'clicked\'">go</button>');
    await page.getByRole('button', { name: 'go' }).click();
    await expect(page.getByRole('button')).toHaveText('clicked');
    await page.screenshot({ path: 'out.png' });
  } finally {
    await browser.close();
    app.kill();
  }
});
