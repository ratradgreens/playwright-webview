// Runs a mix of Playwright commands against the app and reports the agent's own time per command
// (message received to reply queued, minus time waiting for the UI thread and webview), p50 and p95 in
// ms, plus the client round-trip p50. Prints one JSON line. Usage: node command-overhead.mjs <app> [n]
import { webkit } from '@playwright/test';
import { spawn } from 'node:child_process';

const n = Number(process.argv[3] ?? 200);
const app = spawn(process.argv[2], [], {
  env: { ...process.env, PLAYWRIGHT_WEBVIEW: '1', PLAYWRIGHT_WEBVIEW_TIMING: '1' },
  stdio: ['ignore', 'pipe', 'pipe'],
});
let err = '';
app.stderr.on('data', d => (err += d));
const endpoint = await new Promise((resolve, reject) => {
  let b = '';
  app.stdout.on('data', d => { b += d; const m = /PLAYWRIGHT_WEBVIEW_ENDPOINT=(\S+)/.exec(b); if (m) resolve(m[1]); });
  app.on('exit', c => reject(new Error('app exited ' + c)));
});
const browser = await webkit.connect(endpoint);
const page = browser.contexts()[0].pages()[0];
await page.setContent('<input id=i><button onclick="this.dataset.n=(+this.dataset.n||0)+1">go</button><ul><li>a<li>b<li>c</ul>');
const steps = [
  () => page.evaluate(() => 1),
  () => page.locator('button').click(),
  () => page.locator('li').count(),
  () => page.locator('#i').fill('abc'),
  () => page.getByRole('button', { name: 'go' }).textContent(),
];
for (let i = 0; i < 20; i++) await steps[i % steps.length]();
err = '';
const rtt = [];
for (let i = 0; i < n; i++) {
  const t = performance.now();
  await steps[i % steps.length]();
  rtt.push(performance.now() - t);
}
await browser.close();
app.kill();
await new Promise(r => app.once('exit', r));
const own = [...err.matchAll(/timing (\S+) total_us=(\d+) webview_us=(\d+)/g)].map(m => (m[2] - m[3]) / 1000);
const q = (a, p) => { const s = [...a].sort((x, y) => x - y); return +s[Math.min(s.length - 1, Math.floor(s.length * p))].toFixed(3); };
console.log(JSON.stringify({ commands: own.length, overheadP50: q(own, 0.5), overheadP95: q(own, 0.95), roundTripP50: q(rtt, 0.5) }));
