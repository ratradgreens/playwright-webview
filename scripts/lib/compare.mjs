// Compares stock Playwright (a browser it launches) with playwright-webview (an app's own webview) on
// the same page and workload: time to the first command, time per command, memory, idle CPU and the
// number of processes. Prints one JSON line per target. Linux only (reads /proc).
// Usage: node compare.mjs <app> [iterations]   (run from examples/e2e, where @playwright/test resolves)
import { chromium, webkit } from '@playwright/test';
import { spawn } from 'node:child_process';
import fs from 'node:fs';

const appPath = process.argv[2];
const n = Number(process.argv[3] ?? 300);
const html = '<input id=i><button onclick="this.dataset.n=(+this.dataset.n||0)+1">go</button><ul><li>a<li>b<li>c</ul><p id=o></p>';
const hz = 100;

function procs() {
  const m = new Map();
  for (const d of fs.readdirSync('/proc')) {
    if (!/^\d+$/.test(d)) continue;
    try {
      const s = fs.readFileSync(`/proc/${d}/stat`, 'utf8');
      const f = s.slice(s.lastIndexOf(')') + 2).split(' ');
      m.set(Number(d), { ppid: Number(f[1]), ticks: Number(f[11]) + Number(f[12]) });
    } catch {}
  }
  return m;
}
function tree(root) {
  const m = procs(), out = [];
  const walk = p => { out.push(p); for (const [id, v] of m) if (v.ppid === p) walk(id); };
  walk(root);
  return out;
}
/** Proportional set size: shared pages are split between the processes that map them, so the sum over
 * a process tree is not inflated by shared libraries the way an RSS sum is. */
const pssKb = pids => pids.reduce((a, p) => { try { return a + Number(/^Pss:\s+(\d+)/m.exec(fs.readFileSync(`/proc/${p}/smaps_rollup`, 'utf8'))[1]); } catch { return a; } }, 0);
const ticks = pids => { const m = procs(); return pids.reduce((a, p) => a + (m.get(p)?.ticks ?? 0), 0); };
const ms = t => Number((t / 1e6).toFixed(3));
const p50 = a => { const s = [...a].sort((x, y) => x - y); return s[Math.floor(s.length / 2)]; };

async function measure(name, start) {
  const t0 = process.hrtime.bigint();
  const { page, pids, close } = await start();
  await page.evaluate(() => 1);
  const firstMs = ms(Number(process.hrtime.bigint() - t0));
  await page.setContent(html);
  const ops = {
    evaluate: () => page.evaluate(() => document.querySelectorAll('li').length),
    click: () => page.locator('button').click(),
    fill: () => page.locator('#i').fill('hello'),
    textContent: () => page.getByRole('button', { name: 'go' }).textContent(),
    screenshot: () => page.screenshot(),
  };
  const perCommandMs = {};
  for (const [op, fn] of Object.entries(ops)) {
    const k = op === 'screenshot' ? Math.max(20, n / 10) : n;
    for (let i = 0; i < 10; i++) await fn();
    const t = [];
    for (let i = 0; i < k; i++) { const a = process.hrtime.bigint(); await fn(); t.push(Number(process.hrtime.bigint() - a)); }
    perCommandMs[op] = ms(p50(t));
  }
  const all = pids();
  const memoryMb = Number((pssKb(all) / 1024).toFixed(1));
  await new Promise(r => setTimeout(r, 1000));
  const c0 = ticks(all), w0 = Date.now();
  await new Promise(r => setTimeout(r, 5000));
  const idleCpuPercent = Number((((ticks(all) - c0) / hz) / ((Date.now() - w0) / 1000) * 100).toFixed(2));
  await close();
  console.log(JSON.stringify({ name, firstCommandMs: firstMs, perCommandMs, memoryMb, processes: all.length, idleCpuPercent }));
}

/** Processes started by this Node process (the launched browser and its children). */
const own = () => tree(process.pid).filter(p => p !== process.pid);

await measure('playwright-chromium-headless', async () => {
  const browser = await chromium.launch();
  const page = await browser.newPage();
  return { page, pids: own, close: () => browser.close() };
});
await measure('playwright-chromium-headed', async () => {
  const browser = await chromium.launch({ headless: false });
  const page = await browser.newPage();
  return { page, pids: own, close: () => browser.close() };
});
await measure('playwright-webkit-headless', async () => {
  const browser = await webkit.launch();
  const page = await browser.newPage();
  return { page, pids: own, close: () => browser.close() };
});
await measure('playwright-webview', async () => {
  const app = spawn(appPath, [], { env: { ...process.env, PLAYWRIGHT_WEBVIEW: '1' }, stdio: ['ignore', 'pipe', 'ignore'] });
  const ep = await new Promise((resolve, reject) => {
    let b = '';
    app.stdout.on('data', d => { b += d; const m = /PLAYWRIGHT_WEBVIEW_ENDPOINT=(\S+)/.exec(b); if (m) resolve(m[1]); });
    app.on('exit', c => reject(new Error(`app exited ${c}`)));
  });
  const browser = await webkit.connect(ep);
  const page = browser.contexts()[0].pages()[0];
  return { page, pids: () => tree(app.pid), close: async () => { await browser.close(); app.kill(); await new Promise(r => app.once('exit', r)); } };
});
