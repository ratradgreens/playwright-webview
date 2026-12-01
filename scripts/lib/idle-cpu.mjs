// Measures the CPU the app process uses while a client is connected and nothing happens: 5 s after the
// page has loaded, from /proc/<pid>/stat (Linux). The agent must not poll, so this should be 0 within
// the clock-tick resolution. Prints one JSON line: { appPercent, webPercent, seconds }.
import { webkit } from '@playwright/test';
import { spawn, execFileSync } from 'node:child_process';
import fs from 'node:fs';
const seconds = 5;
const hz = Number(execFileSync('getconf', ['CLK_TCK']).toString().trim()) || 100;
const ticks = pid => { try { const f = fs.readFileSync(`/proc/${pid}/stat`, 'utf8').split(') ')[1].split(' '); return +f[11] + +f[12]; } catch { return 0; } };
const children = pid => { try { return fs.readFileSync(`/proc/${pid}/task/${pid}/children`, 'utf8').trim().split(/\s+/).filter(Boolean).map(Number); } catch { return []; } };
const tree = pid => [pid, ...children(pid).flatMap(tree)];
const app = spawn(process.argv[2], [], { env: { ...process.env, PLAYWRIGHT_WEBVIEW: '1' }, stdio: ['ignore', 'pipe', 'ignore'] });
const endpoint = await new Promise((resolve, reject) => {
  let b = '';
  app.stdout.on('data', d => { b += d; const m = /PLAYWRIGHT_WEBVIEW_ENDPOINT=(\S+)/.exec(b); if (m) resolve(m[1]); });
  app.on('exit', c => reject(new Error('app exited ' + c)));
});
const browser = await webkit.connect(endpoint);
const page = browser.contexts()[0].pages()[0];
await page.setContent('<p>idle</p>');
await new Promise(r => setTimeout(r, 1000));
// WebKit's processes are started by the app (or by its helper); everything below the app counts as web.
const others = () => tree(app.pid).slice(1);
const a0 = ticks(app.pid), w0 = others().reduce((s, p) => s + ticks(p), 0);
await new Promise(r => setTimeout(r, seconds * 1000));
const a1 = ticks(app.pid), w1 = others().reduce((s, p) => s + ticks(p), 0);
const pct = t => +((t / hz / seconds) * 100).toFixed(2);
console.log(JSON.stringify({ appPercent: pct(a1 - a0), webPercent: pct(w1 - w0), seconds }));
await browser.close();
app.kill();
