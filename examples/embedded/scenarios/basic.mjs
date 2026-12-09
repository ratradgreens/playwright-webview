// Embedded mode: one context, several pages, newPage, context init scripts, exposeFunction.
import { check, connect, done, eq, log } from 'app://localhost/lib.mjs';

window.onerror = (m) => log('controller error: ' + m);
const t0 = performance.now();
const { browser, context, page } = await connect();
log(`connected in ${Math.round(performance.now() - t0)} ms, ${browser.browserType().name()} ${browser.version()}`);

await check('one page at start, at the app url', async () => {
  eq(context.pages().length, 1, 'pages');
  await page.waitForLoadState('load');
  eq(page.url(), 'app://localhost/blank.html');
});

await check('locator click and evaluate', async () => {
  await page.getByRole('button', { name: 'go' }).click();
  eq(await page.locator('button').textContent(), 'clicked');
  eq(await page.evaluate(() => 6 * 7), 42);
});

await check('context.addInitScript runs in new documents of every page', async () => {
  await context.addInitScript(() => { window.__ctx = 'yes'; });
  await page.goto('app://localhost/blank.html');
  eq(await page.evaluate(() => window.__ctx), 'yes');
});

let p2;
await check('newPage adds a page and fires context "page"', async () => {
  const seen = new Promise((r) => context.once('page', r));
  p2 = await context.newPage();
  await seen;
  eq(context.pages().length, 2, 'pages');
  await p2.goto('app://localhost/blank.html');
  eq(await p2.evaluate(() => window.__ctx), 'yes', 'init script on the new page');
});

await check('pages are independent (handles, clicks, parallel evaluate)', async () => {
  const [a, b] = await Promise.all([page.evaluate(() => location.href + '#1'), p2.evaluate(() => location.href + '#2')]);
  eq([a.endsWith('#1'), b.endsWith('#2')], [true, true]);
  const h2 = await p2.$('button');
  await h2.click();
  eq(await p2.locator('button').textContent(), 'clicked');
  eq(await page.locator('button').textContent(), 'go', 'first page untouched');
});

await check('context.exposeFunction reaches every page, now and after navigation', async () => {
  const calls = [];
  await context.exposeFunction('add', (a, b) => { calls.push([a, b]); return a + b; });
  eq(await page.evaluate(() => window.add(2, 3)), 5, 'page 1');
  eq(await p2.evaluate(() => window.add('a', 'b')), 'ab', 'page 2');
  await p2.reload();
  eq(await p2.evaluate(() => window.add(1, 1)), 2, 'after reload');
  eq(calls.length, 3, 'calls');
});

await check('exposeFunction errors reject in the page', async () => {
  await page.exposeFunction('boom', () => { throw new Error('nope'); });
  const r = await page.evaluate(() => window.boom().then(() => 'resolved', (e) => 'rejected: ' + e.message));
  eq(r, 'rejected: nope');
});

await check('page.close removes it from the context', async () => {
  const closed = new Promise((r) => p2.once('close', r));
  await p2.close();
  await closed;
  eq(context.pages().length, 1, 'pages');
  eq(p2.isClosed(), true);
});

await check('waitForTimeout and title', async () => {
  await page.waitForTimeout(20);
  eq(await page.title(), 'blank');
});

done();
