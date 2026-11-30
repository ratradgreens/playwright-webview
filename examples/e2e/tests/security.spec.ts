// The server's safety rules: env gate, token, client version check, one client, loopback only.
import { test, expect, webkit } from '@playwright/test';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { launchApp } from './app';

const root = path.resolve(path.dirname(new URL(import.meta.url).pathname), '../../..');
const require = createRequire(import.meta.url);
const CLIENT_UA = `Playwright/${require('@playwright/test/package.json').version} (x64; linux) node/22`;
const bin = process.env.APP_BIN || path.join(root, 'target/debug/wry-minimal');

test('no server without PLAYWRIGHT_WEBVIEW=1', async () => {
  const env = { ...process.env };
  delete env.PLAYWRIGHT_WEBVIEW;
  const app = spawn(bin, [], { env, stdio: ['ignore', 'pipe', 'ignore'] });
  let out = '';
  app.stdout!.on('data', d => (out += d));
  await new Promise(r => setTimeout(r, 1500));
  app.kill();
  expect(out).not.toContain('PLAYWRIGHT_WEBVIEW_ENDPOINT');
});

test('endpoint file, wrong token and wrong client version are refused', async () => {
  const file = path.join(os.tmpdir(), `pwwv-endpoint-${process.pid}`);
  process.env.PLAYWRIGHT_WEBVIEW_ENDPOINT_FILE = file;
  const { browser, app, endpoint } = await launchApp();
  delete process.env.PLAYWRIGHT_WEBVIEW_ENDPOINT_FILE;
  try {
    expect(fs.readFileSync(file, 'utf8')).toContain(endpoint);
    expect(endpoint).toMatch(/^ws:\/\/127\.0\.0\.1:\d+\/[A-Za-z0-9_-]{20,}$/);
    const bad = endpoint.replace(/\/[^/]+$/, '/wrongtoken');
    await expect(webkit.connect(bad, { timeout: 3000 })).rejects.toThrow();
    expect((await upgrade(bad, CLIENT_UA)).status).toBe(401);
    const res = await upgrade(endpoint, 'Playwright/1.40.0 (x64; linux) node/20');
    expect(res.status).toBe(428);
    expect(res.body).toContain('1.40');
  } finally {
    await browser.close().catch(() => {});
    app.kill();
    fs.rmSync(file, { force: true });
  }
});

test('a second client gets 409 and the server is not reachable off loopback', async () => {
  const { browser, app, endpoint } = await launchApp();
  try {
    const second = await upgrade(endpoint, CLIENT_UA);
    expect(second.status).toBe(409);
    const port = Number(new URL(endpoint).port);
    const external = Object.values(os.networkInterfaces()).flat().find(i => i && !i.internal && i.family === 'IPv4');
    test.skip(!external, 'no non-loopback IPv4 interface');
    const err = await new Promise<string>(resolve => {
      const s = net.connect({ host: external!.address, port }, () => { s.destroy(); resolve('connected'); });
      s.on('error', e => resolve((e as NodeJS.ErrnoException).code ?? 'error'));
      s.setTimeout(2000, () => { s.destroy(); resolve('timeout'); });
    });
    expect(err).not.toBe('connected');
  } finally {
    await browser.close().catch(() => {});
    app.kill();
  }
});

/** Sends a WebSocket upgrade request and returns the HTTP status when it is refused. */
function upgrade(endpoint: string, userAgent: string): Promise<{ status: number; body: string }> {
  return new Promise((resolve, reject) => {
    const req = http.get(endpoint.replace('ws://', 'http://'), {
      headers: { 'User-Agent': userAgent, Connection: 'Upgrade', Upgrade: 'websocket', 'Sec-WebSocket-Version': '13', 'Sec-WebSocket-Key': 'dGhlIHNhbXBsZSBub25jZQ==' },
    });
    req.on('response', r => { let body = ''; r.on('data', d => (body += d)); r.on('end', () => resolve({ status: r.statusCode!, body })); });
    req.on('upgrade', (_res, socket) => { socket.destroy(); reject(new Error('upgrade was accepted')); });
    req.on('error', reject);
  });
}
