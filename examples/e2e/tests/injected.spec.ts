// Runs the in-page script's DOM tests (injected/test/dom) inside the real webview. The bundle is
// built by `node injected/build.mjs --tests`, which scripts/test.sh injected does first.
import { test, expect, type Browser } from '@playwright/test';
import type { ChildProcess } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { launchApp } from './app';

const bundle = fileURLToPath(new URL('../../../.playwright-webview/injected-dom-tests.js', import.meta.url));
let browser: Browser;
let app: ChildProcess;

test.afterAll(async () => {
  await browser?.close().catch(() => {});
  app?.kill();
});

test('in-page script DOM tests pass in the system webview', async () => {
  test.skip(!fs.existsSync(bundle), 'run `node injected/build.mjs --tests` first (scripts/test.sh injected does)');
  ({ browser, app } = await launchApp());
  const page = browser.contexts()[0].pages()[0];
  await page.setContent('<!doctype html><meta charset=utf-8><body></body>');
  await page.addScriptTag({ content: fs.readFileSync(bundle, 'utf8') });
  const results = await page.evaluate(() => (globalThis as any).__pwwvDomTests() as { name: string; ok: boolean; error?: string }[]);
  for (const r of results) console.log(`${r.ok ? 'ok  ' : 'FAIL'} ${r.name}${r.error ? ': ' + r.error : ''}`);
  expect(results.length).toBeGreaterThan(5);
  expect(results.filter(r => !r.ok)).toEqual([]);
});
