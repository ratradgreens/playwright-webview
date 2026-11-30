// Measures, over 5 app starts (medians, ms): attach() inside the app, client connect, and the first
// evaluate. Prints one JSON line.
import { webkit } from '@playwright/test';
import { spawn } from 'node:child_process';
const runs = { attach: [], connect: [], firstEvaluate: [] };
for (let i = 0; i < 5; i++) {
  const app = spawn(process.argv[2], [], { env: { ...process.env, PLAYWRIGHT_WEBVIEW: '1', PLAYWRIGHT_WEBVIEW_DEBUG: '1' }, stdio: ['ignore', 'pipe', 'pipe'] });
  let err = '';
  app.stderr.on('data', d => (err += d));
  const endpoint = await new Promise((resolve, reject) => {
    let b = '';
    app.stdout.on('data', d => { b += d; const m = /PLAYWRIGHT_WEBVIEW_ENDPOINT=(\S+)/.exec(b); if (m) resolve(m[1]); });
    app.on('exit', c => reject(new Error('app exited ' + c)));
  });
  const t0 = performance.now();
  const browser = await webkit.connect(endpoint);
  const t1 = performance.now();
  await browser.contexts()[0].pages()[0].evaluate(() => 1);
  const t2 = performance.now();
  runs.connect.push(t1 - t0);
  runs.firstEvaluate.push(t2 - t1);
  const m = /attach ready in ([\d.]+) ms/.exec(err);
  runs.attach.push(m ? +m[1] : NaN);
  await browser.close();
  app.kill();
  await new Promise(r => app.once('exit', r));
}
const med = a => [...a].sort((x, y) => x - y)[2];
console.log(JSON.stringify(Object.fromEntries(Object.entries(runs).map(([k, v]) => [k, +med(v).toFixed(2)]))));
