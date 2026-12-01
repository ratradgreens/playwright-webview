// Long run against one app instance: repeats a mixed command loop for N minutes, samples the memory of
// the app process (where the agent runs) and its children (the WebKit web process), and prints one JSON line.
// Usage: node soak.mjs <app> <minutes>
import { webkit } from '@playwright/test';
import { execFileSync, spawn } from 'node:child_process';
import fs from 'node:fs';

const minutes = Number(process.argv[3] ?? 1);
const app = spawn(process.argv[2], [], { env: { ...process.env, PLAYWRIGHT_WEBVIEW: '1' }, stdio: ['ignore', 'pipe', 'pipe'] });
let stderr = '';
app.stderr.on('data', d => (stderr = (stderr + d).slice(-20_000)));
const endpoint = await new Promise((resolve, reject) => {
  let b = '';
  app.stdout.on('data', d => { b += d; const m = /PLAYWRIGHT_WEBVIEW_ENDPOINT=(\S+)/.exec(b); if (m) resolve(m[1]); });
  app.on('exit', c => reject(new Error(`app exited ${c}: ${stderr}`)));
});

/** Resident memory in KB of a process and all its descendants, or null where it cannot be read. */
function rssKb(pid, byName = {}, own = {}) {
  if (process.platform === 'linux') {
    const children = new Map();
    for (const d of fs.readdirSync('/proc')) {
      if (!/^\d+$/.test(d)) continue;
      try {
        const stat = fs.readFileSync(`/proc/${d}/stat`, 'utf8');
        const ppid = Number(stat.slice(stat.lastIndexOf(')') + 2).split(' ')[1]);
        children.set(ppid, [...(children.get(ppid) ?? []), Number(d)]);
      } catch {}
    }
    let total = 0;
    const walk = p => {
      try {
        const st = fs.readFileSync(`/proc/${p}/status`, 'utf8');
        const kb = Number(/VmRSS:\s+(\d+)/.exec(st)?.[1] ?? 0);
        const name = /Name:\s+(\S+)/.exec(st)?.[1] ?? '?';
        total += kb;
        if (p === pid) own.kb = kb;
        byName[name] = (byName[name] ?? 0) + kb;
      } catch {}
      for (const c of children.get(p) ?? []) walk(c);
    };
    walk(pid);
    return total;
  }
  if (process.platform === 'darwin') {
    const out = execFileSync('ps', ['-A', '-o', 'pid=,ppid=,rss='], { encoding: 'utf8' });
    const rows = out.trim().split('\n').map(l => l.trim().split(/\s+/).map(Number));
    let total = 0;
    const walk = p => { for (const [id, pp, rss] of rows) { if (id === p) { total += rss; if (p === pid) own.kb = rss; } if (pp === p) walk(id); } };
    walk(pid);
    return total;
  }
  return null;
}

const browser = await webkit.connect(endpoint);
const page = browser.contexts()[0].pages()[0];
const fresh = () => page.setContent('<input id=i><button onclick="this.dataset.n=(+this.dataset.n||0)+1">go</button><ul><li>a<li>b<li>c</ul><p id=o></p>');
await fresh();
const steps = [
  () => page.evaluate(() => document.querySelectorAll('li').length),
  () => page.locator('li').count(),
  () => page.getByRole('button', { name: 'go' }).textContent(),
  async () => (await page.evaluateHandle(() => ({ a: [1, 2, 3] }))).dispose(),
  () => page.locator('#o').evaluate(e => (e.textContent = 'x'.repeat(10_000))),
];

const end = Date.now() + minutes * 60_000;
const warmEnd = Date.now() + Math.max(20_000, minutes * 6_000);
const samples = [];
let commands = 0, errors = 0, iteration = 0, firstError = '';
let nextSample = 0;
while (Date.now() < end) {
  iteration++;
  if (iteration % 50 === 0) await fresh();
  // Each fill is one undo step, which WebKit keeps for the life of the webview (measured at about
  // 5 KB per fill with no agent involved, and kept across navigations), so fill runs at the rate
  // a test suite would use it rather than in every iteration. See docs/troubleshooting.md.
  // WebKit does not focus buttons on click, so the input keeps focus after fill; blur it, or every
  // later keyboard.type would edit the input and add an undo step per iteration.
  // WebKitGTK keeps a copy of every key event for the life of the webview (about 100 bytes each,
  // measured with real X input and no agent), so typing also runs at a test suite's rate.
  // Mouse button events are kept the same way (about 50 bytes per press or release), so click every
  // fifth iteration: still thousands of clicks per run.
  if (iteration % 5 === 0) { await page.locator('button').click().catch(e => { errors++; firstError ||= String(e.message).split('\n')[0]; }); commands++; }
  if (iteration % 50 === 10) { await page.keyboard.type('ab').catch(e => { errors++; firstError ||= String(e.message).split('\n')[0]; }); commands++; }
  if (iteration % 50 === 25) { await page.locator('#i').fill('soak ' + iteration).then(() => page.evaluate(() => document.activeElement?.blur())).catch(e => { errors++; firstError ||= String(e.message).split('\n')[0]; }); commands++; }
  if (iteration % 20 === 0) { await page.screenshot(); commands++; }
  for (const s of steps) {
    try { await s(); } catch (e) { errors++; firstError ||= String(e?.message ?? e).split('\n')[0]; }
    commands++;
  }
  if (Date.now() >= nextSample) { const by = {}, own = {}; const kb = rssKb(app.pid, by, own); samples.push({ t: Date.now(), kb, own: own.kb ?? null, by, warm: Date.now() >= warmEnd }); nextSample = Date.now() + 5000; }
}
await browser.close();
app.kill();
await new Promise(r => app.once('exit', r));
const median = a => { const s = [...a].sort((x, y) => x - y); return s[Math.floor(s.length / 2)] ?? null; };
const warm = samples.filter(s => s.warm && s.kb !== null).map(s => s.kb);
const third = Math.max(1, Math.floor(warm.length / 3));
const startKb = median(warm.slice(0, third)), endKb = median(warm.slice(-third));
// The agent runs inside the app process, so its growth is the budgeted number. The web process grows and
// shrinks with WebKit's own DOM and garbage-collector work, so the total is only a runaway guard.
const own = samples.filter(s => s.warm && s.own !== null).map(s => s.own);
const ownThird = Math.max(1, Math.floor(own.length / 3));
const appGrowthKb = own.length ? median(own.slice(-ownThird)) - median(own.slice(0, ownThird)) : null;
// Growth per process name (Linux), to tell the agent's own memory from the web process's.
const warmBy = samples.filter(s => s.warm && s.kb !== null);
const names = [...new Set(warmBy.flatMap(s => Object.keys(s.by)))];
const byProcessMb = Object.fromEntries(names.map(n => {
  const v = warmBy.map(s => s.by[n] ?? 0), t = Math.max(1, Math.floor(v.length / 3));
  return [n, +((median(v.slice(-t)) - median(v.slice(0, t))) / 1024).toFixed(1)];
}));
console.log(JSON.stringify({
  minutes, iterations: iteration, commands, errors, firstError,
  rssStartMb: startKb === null ? null : +(startKb / 1024).toFixed(1),
  rssEndMb: endKb === null ? null : +(endKb / 1024).toFixed(1),
  growthMb: startKb === null || endKb === null ? null : +((endKb - startKb) / 1024).toFixed(1),
  appGrowthMb: appGrowthKb === null ? null : +(appGrowthKb / 1024).toFixed(1),
  // The app process's memory at each minute, warm-up included, to tell warm-up from steady growth.
  appMbPerMinute: samples.filter((s, i) => s.own !== null && (i === 0 || Math.floor((s.t - samples[0].t) / 60_000) > Math.floor((samples[i - 1].t - samples[0].t) / 60_000))).map(s => +(s.own / 1024).toFixed(1)),
  byProcessMb,
  panicked: /panicked/.test(stderr),
}));
