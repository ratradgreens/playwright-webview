// One test per row of the feature matrix in docs/platform-support.md that is not covered by core.spec.ts.
import { test, expect, type Browser, type Page } from '@playwright/test';
import type { ChildProcess } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import type { AddressInfo } from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { android, launchApp } from './app';

let browser: Browser;
let app: ChildProcess;
let page: Page;

test.beforeAll(async () => {
  ({ browser, app } = await launchApp());
  page = browser.contexts()[0].pages()[0];
});

test.afterAll(async () => {
  await browser?.close().catch(() => {});
  app?.kill();
});

const html = (body: string) => 'data:text/html,' + encodeURIComponent('<!doctype html><meta charset=utf-8>' + body);
declare const f: number, a: number, M: number, p: number;

test('locators: label, test id, placeholder, alt, title, XPath, chains and filters', async () => {
  await page.setContent(`
    <label for=e>Email</label><input id=e placeholder="you@example.com">
    <button data-testid=save title="Save it">Save</button>
    <img alt="Logo" src="data:image/gif;base64,R0lGODlhAQABAAAAACw=">
    <ul><li class=row><span>apple</span> <button>buy</button></li><li class=row><span>pear</span> <button>buy</button></li></ul>`);
  await expect(page.getByLabel('Email')).toHaveAttribute('id', 'e');
  await expect(page.getByPlaceholder('you@example.com')).toHaveCount(1);
  await expect(page.getByTestId('save')).toHaveText('Save');
  await expect(page.getByTitle('Save it')).toHaveCount(1);
  await expect(page.getByAltText('Logo')).toHaveCount(1);
  await expect(page.locator('xpath=//li[2]')).toContainText('pear');
  await expect(page.locator('ul >> text=pear')).toHaveCount(1);
  const pear = page.locator('li.row').filter({ hasText: 'pear' });
  await expect(pear.getByRole('button', { name: 'buy' })).toHaveCount(1);
  await expect(page.locator('li.row').filter({ has: page.getByText('apple') })).toHaveCount(1);
  await expect(page.locator('li.row').nth(1)).toContainText('pear');
  await expect(page.locator('li.row').last()).toContainText('pear');
  await expect(page.getByRole('listitem').and(page.locator('.row'))).toHaveCount(2);
});

test('hover and drag', async () => {
  test.skip(!android && process.platform === 'darwin', 'planned on WKWebView (docs/platform-support.md)');
  await page.setContent(`
    <style>#h:hover{color:rgb(255,0,0)} div{width:80px;height:40px;margin:8px;border:1px solid}</style>
    <p id=h>hover me</p>
    <div id=src draggable=true>drag</div><div id=dst>drop</div><p id=log></p>
    <script>
      dst.addEventListener('dragover', e => e.preventDefault());
      dst.addEventListener('drop', e => { e.preventDefault(); log.textContent = 'dropped'; });
      src.addEventListener('mousedown', () => log.dataset.down = '1');
      dst.addEventListener('mouseup', () => { if (log.dataset.down) log.textContent ||= 'moved'; });
    </script>`);
  await page.locator('#h').hover();
  await expect(page.locator('#h')).toHaveCSS('color', 'rgb(255, 0, 0)');
  await page.locator('#src').dragTo(page.locator('#dst'));
  await expect(page.locator('#log')).toHaveText('dropped');
});

test('mouse drag on elements that are not draggable', async () => {
  await page.setContent(`
    <div id=box style="position:absolute;left:10px;top:10px;width:40px;height:40px;background:#888"></div>
    <div id=goal style="position:absolute;left:200px;top:10px;width:60px;height:60px;border:1px solid"></div>
    <script>
      let down = null;
      box.addEventListener('mousedown', e => (down = [e.clientX, e.clientY]));
      addEventListener('mouseup', e => { if (down && document.elementsFromPoint(e.clientX, e.clientY).includes(goal)) goal.textContent = 'reached'; });
    </script>`);
  await page.locator('#box').dragTo(page.locator('#goal'));
  await expect(page.locator('#goal')).toHaveText('reached');
});

test('file inputs', async () => {
  const f = path.join(os.tmpdir(), `pwwv-upload-${process.pid}.txt`);
  fs.writeFileSync(f, 'hello');
  try {
    await page.setContent(`<input type=file id=f multiple><p id=o></p>
      <script>f.onchange = async () => o.textContent = [...f.files].map(x => x.name + ':' + x.size).join(',') + ':' + await f.files[0].text()</script>`);
    await page.locator('#f').setInputFiles(f);
    await expect(page.locator('#o')).toHaveText(`${path.basename(f)}:5:hello`);
    await page.locator('#f').setInputFiles({ name: 'b.txt', mimeType: 'text/plain', buffer: Buffer.from('abc') });
    await expect(page.locator('#o')).toHaveText('b.txt:3:abc');
  } finally {
    fs.rmSync(f, { force: true });
  }
});

test('element screenshots are PNGs of the element size', async () => {
  await page.setContent('<div id=box style="width:120px;height:50px;background:rgb(0,128,0)"></div>');
  const png = await page.locator('#box').screenshot();
  expect(png.subarray(1, 4).toString()).toBe('PNG');
  expect(png.readUInt32BE(16)).toBe(120);
  expect(png.readUInt32BE(20)).toBe(50);
  const full = await page.screenshot({ fullPage: true });
  expect(full.subarray(1, 4).toString()).toBe('PNG');
});

test('addInitScript runs before page scripts in new documents', async () => {
  await page.addInitScript(() => ((window as unknown as { injected: number }).injected = 42));
  await page.goto(html('<p id=o></p><script>o.textContent = String(window.injected)</script>'));
  await expect(page.locator('#o')).toHaveText('42');
});

test('init scripts can be removed again', async () => {
  const d = await page.addInitScript(() => ((window as unknown as { removed: string }).removed = 'still here'));
  await d.dispose();
  await page.goto(html('<p id=o></p><script>o.textContent = String(window.removed)</script>'));
  await expect(page.locator('#o')).toHaveText('undefined');
});

test('evaluate sees page globals named like wrapper variables', async () => {
  await page.setContent('<script>var f = 1, a = 2, M = 3, p = 4</script>');
  expect(await page.evaluate(() => [f, a, M, p])).toEqual([1, 2, 3, 4]);
  expect(await page.locator('body').evaluate(() => f + p)).toBe(5);
});

test('locator.evaluate keeps working after setContent replaces the document', async () => {
  for (let i = 0; i < 3; i++) {
    await page.setContent(`<p id=o>v${i}</p>`);
    expect(await page.locator('#o').evaluate(e => e.textContent)).toBe(`v${i}`);
    await page.locator('#o').evaluate((e, n) => (e.textContent = 'x'.repeat(n)), 10);
    await expect(page.locator('#o')).toHaveText('x'.repeat(10));
  }
});

test('handles the client holds survive locator.evaluate on the same element', async () => {
  await page.setContent('<p id=o>held</p>');
  const handle = await page.$('#o');
  expect(await page.locator('#o').evaluate(e => e.id)).toBe('o');
  expect(await handle!.evaluate(e => e.textContent)).toBe('held');
  await handle!.dispose();
  await page.setContent('<p>a</p><p>b</p>');
  const all = await page.$$('p');
  expect(await Promise.all(all.map(h => h.textContent()))).toEqual(['a', 'b']);
  expect(await page.$('#missing')).toBeNull();
});

test('addScriptTag and addStyleTag with inline content', async () => {
  await page.setContent('<p id=o>x</p>');
  await page.addScriptTag({ content: 'document.getElementById("o").textContent = "from script"' });
  await page.addStyleTag({ content: '#o { color: rgb(0, 0, 255) }' });
  await expect(page.locator('#o')).toHaveText('from script');
  await expect(page.locator('#o')).toHaveCSS('color', 'rgb(0, 0, 255)');
});

test('setViewportSize changes the layout viewport', async () => {
  const before = page.viewportSize();
  await page.setViewportSize({ width: 640, height: 400 });
  await page.setContent('<p>v</p>');
  await expect.poll(() => page.evaluate(() => innerWidth)).toBe(640);
  if (before) await page.setViewportSize(before);
});

test('unsupported features fail with a clear error', async () => {
  await expect(browser.newContext()).rejects.toThrow(/not supported|webview/i);
  await expect(page.context().newPage()).rejects.toThrow(/not supported|webview/i);
});

test('page.route fulfills and aborts fetch and XHR, unroute restores', async () => {
  test.skip(!android && process.platform === 'darwin', 'planned on WKWebView (docs/platform-support.md)');
  await page.route('**/pwwv-route/ok*', (r) => r.fulfill({ status: 202, json: { routed: r.request().url() } }));
  await page.route('**/pwwv-route/blocked', (r) => r.abort());
  const got = await page.evaluate(async () => {
    const f = await fetch('https://pwwv.invalid/pwwv-route/ok?a=1');
    const x = await new Promise<string>((res) => { const q = new XMLHttpRequest(); q.open('GET', 'https://pwwv.invalid/pwwv-route/ok'); q.onload = () => res(q.status + ' ' + q.responseText); q.send(); });
    const blocked = await fetch('https://pwwv.invalid/pwwv-route/blocked').then(() => 'loaded', (e) => e.name);
    return { status: f.status, body: await f.json(), x, blocked };
  });
  expect(got).toEqual({ status: 202, body: { routed: 'https://pwwv.invalid/pwwv-route/ok?a=1' }, x: '202 {"routed":"https://pwwv.invalid/pwwv-route/ok"}', blocked: 'TypeError' });
  await page.unrouteAll();
  const after = await page.evaluate(() => fetch('https://pwwv.invalid/pwwv-route/ok').then(() => 'loaded', (e) => e.name));
  expect(after).toBe('TypeError'); // .invalid never resolves: the request went to the network
});

test('cookies and context.request share the webview cookie store', async () => {
  test.skip(!android && (process.platform === 'win32' || process.platform === 'darwin'), 'planned on WebView2 and WKWebView (docs/platform-support.md)');
  const server = http.createServer((req, res) => {
    if (req.url === '/set') {
      res.writeHead(200, { 'set-cookie': 'fromServer=1; Path=/', 'content-type': 'text/plain' });
      return res.end('set');
    }
    let body = '';
    req.on('data', (c) => { body += c; });
    req.on('end', () => {
      res.writeHead(200, { 'content-type': req.url === '/page' ? 'text/html' : 'application/json' });
      res.end(req.url === '/page' ? '<p>page</p>' : JSON.stringify({ method: req.method, body, cookie: req.headers.cookie ?? '' }));
    });
  });
  await new Promise<void>((r) => server.listen(0, '127.0.0.1', r));
  const base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  const context = page.context();
  try {
    await context.clearCookies();
    await page.goto(base + '/page');
    await context.addCookies([{ name: 'added', value: '2', url: base }]);
    expect(await page.evaluate(() => document.cookie)).toBe('added=2');
    const echo = await (await context.request.post(base + '/echo', { data: { a: 1 } })).json();
    expect(echo).toEqual({ method: 'POST', body: '{"a":1}', cookie: 'added=2' });
    await context.request.get(base + '/set');
    expect((await context.cookies(base)).map((c) => c.name).sort()).toEqual(['added', 'fromServer']);
    await context.clearCookies();
    expect(await context.cookies(base)).toEqual([]);
  } finally {
    server.close();
  }
});

// wry and Tauri listen to every script message handler of the webview, not only their own `ipc`. The
// agent's messages (console, frames, bindings) must not reach the host's IPC: Tauri answers each one
// it cannot parse with a console error, which the agent reports through the same channel, forever.
test('host IPC sees only the page\'s own messages', async () => {
  test.skip(android, 'the host IPC handler is the desktop example app\'s');
  const server = http.createServer((req, res) => {
    res.writeHead(200, { 'content-type': 'text/html' });
    res.end(req.url === '/frame'
      ? `<button onclick="console.log('in frame')">f</button>`
      : `<p>host ipc</p><iframe src="/frame"></iframe>`);
  });
  await new Promise<void>((r) => server.listen(0, '127.0.0.1', r));
  const base = `http://127.0.0.1:${(server.address() as AddressInfo).port}`;
  const host: string[] = [];
  const onConsole = (m: { text(): string }) => {
    if (m.text().startsWith('host ipc:')) host.push(m.text());
  };
  page.on('console', onConsole);
  try {
    // Bindings and child frames are planned on WebView2 and WKWebView (docs/platform-support.md).
    const full = process.platform === 'linux';
    if (full) await page.exposeFunction('pwwvHostIpcProbe', (x: number) => x + 1);
    await page.goto(base + '/');
    for (let i = 0; i < 5; i++) await page.evaluate(() => console.log('page log'));
    if (full) {
      expect(await page.evaluate(() => (window as unknown as { pwwvHostIpcProbe(x: number): Promise<number> }).pwwvHostIpcProbe(1))).toBe(2);
      await expect.poll(() => page.frames().length).toBe(2);
      await page.frames().find((f) => f !== page.mainFrame())!.click('button');
    }
    await page.waitForTimeout(1000);
    expect(host).toEqual([]);
    // The host's own IPC still works. Not on WKWebView: `page.evaluate` runs in an isolated world there,
    // and the host's message handler belongs to the page world.
    if (process.platform !== 'darwin') {
      await page.evaluate(() => (window as unknown as { ipc: { postMessage(s: string): void } }).ipc.postMessage('from the page'));
      await expect.poll(() => host).toEqual(['host ipc: from the page']);
    }
  } finally {
    page.off('console', onConsole);
    server.close();
  }
});
