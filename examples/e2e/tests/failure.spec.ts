// Failure and robustness: errors are Playwright-shaped, nothing hangs, and the agent never panics.
import { test, expect, errors, type Browser } from '@playwright/test';
import { spawn, type ChildProcess } from 'node:child_process';
import http from 'node:http';
import net from 'node:net';
import { android, appBin, engine } from './app';

test.skip(android, 'starts the desktop app process');

test.describe.configure({ mode: 'serial' });

type App = { child: ChildProcess; endpoint: string; stderr: () => string };

/** Starts the example app directly (not through launchApp) so the test sees its stderr and exit. */
function start(env: Record<string, string> = {}): Promise<App> {
  const child = spawn(appBin, [], { env: { ...process.env, PLAYWRIGHT_WEBVIEW: '1', ...env }, stdio: ['ignore', 'pipe', 'pipe'] });
  let err = '';
  child.stderr!.on('data', d => (err += d));
  return new Promise((resolve, reject) => {
    let out = '';
    const timer = setTimeout(() => { child.kill(); reject(new Error(`no endpoint; stderr: ${err}`)); }, 15_000);
    child.stdout!.on('data', d => {
      out += d;
      const m = /PLAYWRIGHT_WEBVIEW_ENDPOINT=(\S+)/.exec(out);
      if (m) { clearTimeout(timer); resolve({ child, endpoint: m[1], stderr: () => err }); }
    });
    child.once('exit', code => { clearTimeout(timer); reject(Object.assign(new Error(`exited with ${code}; stderr: ${err}`), { stderr: err, code })); });
  });
}

async function stop(app: App, browser?: Browser) {
  await browser?.close().catch(() => {});
  app.child.kill();
  expect(app.stderr()).not.toMatch(/panicked/);
}

/** Connects, retrying while a previous connection is still being torn down (HTTP 409). */
async function connect(endpoint: string): Promise<Browser> {
  const until = Date.now() + 5000;
  for (;;) {
    try {
      return await engine.connect(endpoint, { timeout: 2000 });
    } catch (e) {
      if (Date.now() > until) throw e;
      await new Promise(r => setTimeout(r, 100));
    }
  }
}

test('timeouts reject with TimeoutError and a call log', async () => {
  const app = await start();
  const browser = await connect(app.endpoint);
  try {
    const page = browser.contexts()[0].pages()[0];
    await page.setContent('<p>nothing to click</p>');
    const err = await page.locator('#missing').click({ timeout: 300 }).catch(e => e);
    expect(err).toBeInstanceOf(errors.TimeoutError);
    expect(err.message).toContain('Timeout 300ms exceeded');
    expect(err.message).toContain("waiting for locator('#missing')");
  } finally {
    await stop(app, browser);
  }
});

test('navigation during a command rejects it at once and the page stays usable', async () => {
  // WebKit ignores script navigations away from data: URLs, so this test serves real pages.
  const server = http.createServer((req, res) => {
    res.setHeader('content-type', 'text/html');
    res.end('<p id=o></p><script>o.textContent = location.search.slice(1) || "first"</script>');
  });
  await new Promise<void>(r => server.listen(0, '127.0.0.1', r));
  const app = await start();
  const browser = await connect(app.endpoint);
  try {
    const page = browser.contexts()[0].pages()[0];
    await page.goto(`http://127.0.0.1:${(server.address() as net.AddressInfo).port}/`);
    await expect(page.locator('#o')).toHaveText('first');
    const started = Date.now();
    const err = await page
      .evaluate(() => new Promise(r => {
        (window as unknown as { keep: unknown }).keep = r;
        setTimeout(() => (location.href = '/?second'), 50);
      }))
      .catch(e => e);
    expect(err).toBeInstanceOf(Error);
    expect(err.message).toContain('Execution context was destroyed');
    expect(Date.now() - started).toBeLessThan(2000);
    await expect(page.locator('#o')).toHaveText('second');
  } finally {
    await stop(app, browser);
    server.close();
  }
});

test('a client that disconnects mid-command leaves the app ready for the next one', async () => {
  const app = await start();
  try {
    const first = await connect(app.endpoint);
    const pending = first.contexts()[0].pages()[0].evaluate(() => new Promise(r => setTimeout(r, 3000))).catch(() => 'rejected');
    await new Promise(r => setTimeout(r, 100));
    await first.close();
    expect(await pending).toBe('rejected');
    const second = await connect(app.endpoint);
    expect(await second.contexts()[0].pages()[0].evaluate(() => 1 + 1)).toBe(2);
    await second.close();
  } finally {
    await stop(app);
  }
});

test('large evaluate payloads in both directions', async () => {
  const app = await start();
  const browser = await connect(app.endpoint);
  try {
    const page = browser.contexts()[0].pages()[0];
    const big = await page.evaluate(n => 'x'.repeat(n), 8 * 1024 * 1024);
    expect(big.length).toBe(8 * 1024 * 1024);
    const arg = 'y'.repeat(4 * 1024 * 1024);
    expect(await page.evaluate(s => s.length, arg)).toBe(arg.length);
    const list = await page.evaluate(() => Array.from({ length: 100_000 }, (_, i) => ({ i, s: String(i) })));
    expect(list[99_999]).toEqual({ i: 99_999, s: '99999' });
  } finally {
    await stop(app, browser);
  }
});

test('the app exiting mid-command rejects the command instead of hanging', async () => {
  const app = await start();
  const browser = await connect(app.endpoint);
  const page = browser.contexts()[0].pages()[0];
  const started = Date.now();
  const pending = page.evaluate(() => new Promise(r => setTimeout(r, 10_000))).catch(e => e);
  await new Promise(r => setTimeout(r, 200));
  app.child.kill('SIGKILL');
  const err = await pending;
  expect(err).toBeInstanceOf(Error);
  expect(err.message).toMatch(/closed|disconnected/i);
  expect(Date.now() - started).toBeLessThan(5000);
});

test('a port that is already in use is reported, not ignored', async () => {
  const blocker = net.createServer();
  await new Promise<void>(r => blocker.listen(0, '127.0.0.1', r));
  const port = (blocker.address() as net.AddressInfo).port;
  try {
    const err = await start({ PLAYWRIGHT_WEBVIEW_PORT: String(port) }).then(
      app => { app.child.kill(); return null; },
      e => e as Error & { stderr: string },
    );
    expect(err, 'the app started an endpoint on a port that is in use').not.toBeNull();
    expect(err!.stderr).toMatch(/in use|AddrInUse|Bind/i);
    expect(err!.stderr).not.toMatch(/panicked at .*playwright-webview\/src/);
  } finally {
    blocker.close();
  }
});
