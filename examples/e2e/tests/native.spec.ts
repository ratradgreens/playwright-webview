// playwright-webview/native: a webview window hosted by a Node process. Runs in a child process
// because the addon allows one window per process.
import { test, expect } from '@playwright/test';
import { spawnSync } from 'node:child_process';
import path from 'node:path';
import { resolveAddon } from 'playwright-webview/native';
import { root } from './app';

test('native addon hosts a webview', async () => {
  test.skip(!resolveAddon(root).found, 'no native addon; run npx playwright-webview build');
  const script = `
    const { launch } = await import('playwright-webview/native');
    const { page, close } = await launch({ html: '<input aria-label=n><p>hi</p>' });
    await page.getByLabel('n').fill('abc');
    const v = await page.getByLabel('n').inputValue();
    await close();
    console.log('VALUE=' + v);
    process.exit(0);`;
  const r = spawnSync(process.execPath, ['--input-type=module', '-e', script], { cwd: path.join(root, 'examples/e2e'), encoding: 'utf8', timeout: 30_000 });
  expect(r.stdout, r.stderr).toContain('VALUE=abc');
});
