// Runs examples/embedded/scenarios/*.mjs against examples/android-minimal on the adb device (install the
// APK first): node examples/android-minimal/scenarios.mjs [basic routes network frames]
// The app is restarted for each scenario with its test server on; an HTTP echo server on this machine
// stands in for the embedded example's app:// pages and echo server, reached from the device through
// `adb reverse`. Exit code 1 when a check fails.
import { execFileSync, spawn } from 'node:child_process';
import http from 'node:http';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { state } from './scenario-lib.mjs';

const here = path.dirname(fileURLToPath(import.meta.url));
const scenarios = path.resolve(here, '../embedded/scenarios');
const ADB = process.env.ADB || path.join(process.env.ANDROID_HOME || path.join(os.homedir(), 'Android/Sdk'), 'platform-tools/adb');
const APP = 'dev.pwwv.example';
const PORT = Number(process.env.ECHO_PORT || 18765);
const base = `http://127.0.0.1:${PORT}`;
const BLANK = `<!doctype html><meta charset="utf-8"><title>blank</title><body><button onclick="this.textContent='clicked'">go</button>`;
const adb = (...args) => execFileSync(ADB, args, { encoding: 'utf8' });

// The embedded example's routes (app:// blank page, /api echo) and its echo server's routes.
http.createServer((req, res) => {
  const chunks = [];
  req.on('data', (c) => chunks.push(c));
  req.on('end', () => {
    const body = Buffer.concat(chunks).toString();
    const [route, query = ''] = req.url.split(/\?(.*)/s);
    const head = { 'Access-Control-Allow-Origin': '*', 'Access-Control-Allow-Headers': '*', 'Access-Control-Allow-Methods': '*' };
    const send = (status, type, payload, extra = {}) => { res.writeHead(status, { ...head, 'Content-Type': type, ...extra }); res.end(payload); };
    if (route === '/blank') return send(200, 'text/html', BLANK);
    if (route === '/html' || route === '/csp') {
      const extra = route === '/csp' ? { 'Content-Security-Policy': "script-src 'self'" } : {};
      return send(200, 'text/html', decodeURIComponent((query.replace(/^b=/, '')).replace(/\+/g, '%20')), extra);
    }
    if (route === '/page') return send(200, 'text/html', '<!doctype html><title>echo page</title><p>echo</p>');
    if (route === '/set-cookie') {
      return send(200, 'text/plain', 'set', { 'Set-Cookie': query.split('&').filter(Boolean).map((p) => `${p}; Path=/`) });
    }
    let m = /^\/redirect\/(\d+)$/.exec(route);
    if (m) return send(Number(m[1]), 'text/plain', '', { Location: query.replace(/^to=/, '') || '/' });
    m = /^\/status\/(\d+)$/.exec(route);
    if (m) return send(Number(m[1]), 'text/plain', `status ${m[1]}`);
    if (route.startsWith('/api/')) {
      return send(200, 'application/json', JSON.stringify({ path: route, method: req.method, body, x: req.headers['x-test'] || '' }));
    }
    const headers = Object.fromEntries(Object.entries(req.headers).map(([k, v]) => [k, Array.isArray(v) ? v.join(', ') : v]));
    send(200, 'application/json', JSON.stringify({ path: req.url, method: req.method, body, headers }));
  });
}).listen(PORT, '127.0.0.1');

const realFetch = globalThis.fetch;
globalThis.window = globalThis;
globalThis.fetch = (url, init) => (String(url) === 'app://localhost/echo-base' ? Promise.resolve(new Response(base)) : realFetch(url, init));

/** Restarts the app with the test server on; returns the endpoint and a function that stops the logcat reader. */
async function launch() {
  adb('shell', 'am', 'force-stop', APP);
  adb('logcat', '-c');
  const port = 20000 + Math.floor(Math.random() * 20000);
  adb('reverse', `tcp:${PORT}`, `tcp:${PORT}`);
  adb('shell', 'am', 'start', '-n', `${APP}/.Main`, '--ez', 'pwwv', 'true', '--ei', 'pwwv_port', String(port));
  const cat = spawn(ADB, ['logcat', '-v', 'raw', '-s', 'pwwv:I'], { stdio: ['ignore', 'pipe', 'ignore'] });
  const endpoint = await new Promise((resolve, reject) => {
    let out = '';
    const timer = setTimeout(() => reject(new Error(`no endpoint in logcat after 30 s:\n${out}`)), 30_000);
    cat.stdout.on('data', (d) => {
      out += d;
      const m = /PLAYWRIGHT_WEBVIEW_ENDPOINT=(ws:\S+)/.exec(out);
      if (m) { clearTimeout(timer); resolve(m[1]); }
    });
  });
  adb('forward', `tcp:${port}`, `tcp:${port}`);
  return { endpoint, stop: () => cat.kill() };
}

const libUrl = pathToFileURL(path.join(here, 'scenario-lib.mjs')).href;
const out = path.join(os.homedir(), '.cache/pwwv-android');
fs.mkdirSync(out, { recursive: true });
let failures = 0;
for (const name of process.argv.slice(2).length ? process.argv.slice(2) : ['basic', 'routes', 'network', 'frames']) {
  console.log(`== ${name}`);
  const src = fs.readFileSync(path.join(scenarios, `${name}.mjs`), 'utf8')
    .replaceAll("'app://localhost/lib.mjs'", JSON.stringify(libUrl))
    .replaceAll("'app://localhost/client.mjs'", "'node:buffer'")
    .replaceAll('app://localhost/blank.html', `${base}/blank`);
  const file = path.join(out, `${name}.mjs`);
  fs.writeFileSync(file, src);
  const { endpoint, stop } = await launch();
  state.endpoint = endpoint;
  state.blank = `${base}/blank`;
  const before = state.failed();
  try {
    await import(pathToFileURL(file).href + `?t=${Date.now()}`);
  } catch (e) {
    console.log(`FAIL ${name} threw: ${e && e.stack}`);
    failures++;
  }
  failures += state.failed() - before;
  stop();
}
console.log(failures ? `${failures} failed in all` : 'every scenario passed');
process.exit(failures ? 1 : 0);
