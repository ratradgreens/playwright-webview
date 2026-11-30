// The server's safety rules: env gate, token, client version check.
import { test, expect, webkit } from '@playwright/test';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import http from 'node:http';
import os from 'node:os';
import path from 'node:path';
import { launchApp } from './app';

const root = path.resolve(path.dirname(new URL(import.meta.url).pathname), '../../..');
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
    const res = await new Promise<{ status: number; body: string }>((resolve, reject) => {
      const req = http.get(endpoint.replace('ws://', 'http://'), {
        headers: { 'User-Agent': 'Playwright/1.40.0 (x64; linux) node/20', Connection: 'Upgrade', Upgrade: 'websocket', 'Sec-WebSocket-Version': '13', 'Sec-WebSocket-Key': 'dGhlIHNhbXBsZSBub25jZQ==' },
      });
      req.on('response', r => { let body = ''; r.on('data', d => (body += d)); r.on('end', () => resolve({ status: r.statusCode!, body })); });
      req.on('upgrade', () => reject(new Error('upgraded despite old client version')));
      req.on('error', reject);
    });
    expect(res.status).toBe(428);
    expect(res.body).toContain('1.40');
  } finally {
    await browser.close().catch(() => {});
    app.kill();
    fs.rmSync(file, { force: true });
  }
});
