import { test } from 'node:test';
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { readEndpoint, PLAYWRIGHT_VERSION } from '../dist/index.mjs';
import { resolveAddon, platformPackage } from '../dist/native.mjs';

const node = (code) => spawn(process.execPath, ['-e', code], { stdio: ['ignore', 'pipe', 'ignore'] });

test('reads the endpoint line from stdout', async () => {
  const c = node("console.log('noise');console.log('PLAYWRIGHT_WEBVIEW_ENDPOINT=ws://127.0.0.1:1234/abc');setTimeout(()=>{},2000)");
  assert.equal(await readEndpoint(c, { timeout: 5000 }), 'ws://127.0.0.1:1234/abc');
  c.kill();
});

test('reads the endpoint from a file', async () => {
  const f = path.join(os.tmpdir(), `pwwv-test-${process.pid}`);
  const c = node(`setTimeout(()=>require('fs').writeFileSync(${JSON.stringify(f)},'PLAYWRIGHT_WEBVIEW_ENDPOINT=ws://127.0.0.1:9/t\\n'),100);setTimeout(()=>{},2000)`);
  assert.equal(await readEndpoint(c, { timeout: 5000, file: f }), 'ws://127.0.0.1:9/t');
  c.kill();
  fs.rmSync(f, { force: true });
});

test('rejects when the app exits first', async () => {
  const c = node('process.exit(3)');
  await assert.rejects(readEndpoint(c, { timeout: 5000 }), /exited \(code 3\)/);
});

test('rejects on timeout', async () => {
  const c = node('setTimeout(()=>{},5000)');
  await assert.rejects(readEndpoint(c, { timeout: 200 }), /within 200 ms/);
  c.kill();
});

test('addon resolution honours PLAYWRIGHT_WEBVIEW_NATIVE first', () => {
  const f = path.join(os.tmpdir(), `pwwv-addon-${process.pid}.node`);
  fs.writeFileSync(f, '');
  process.env.PLAYWRIGHT_WEBVIEW_NATIVE = f;
  try {
    assert.equal(resolveAddon(os.tmpdir()).found, f);
  } finally {
    delete process.env.PLAYWRIGHT_WEBVIEW_NATIVE;
    fs.rmSync(f);
  }
});

test('addon resolution finds a self-build in a parent folder', () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'pwwv-root-'));
  const lib = path.join(root, '.playwright-webview', 'native', 'playwright-webview.node');
  fs.mkdirSync(path.dirname(lib), { recursive: true });
  fs.writeFileSync(lib, '');
  fs.mkdirSync(path.join(root, 'a', 'b'), { recursive: true });
  try {
    assert.equal(resolveAddon(path.join(root, 'a', 'b')).found, lib);
  } finally {
    fs.rmSync(root, { recursive: true });
  }
});

test('platform package and version', () => {
  assert.match(PLAYWRIGHT_VERSION, /^\d+\.\d+\.\d+$/);
  const p = platformPackage();
  if (p) assert.match(p, /^@ratradgreens\/playwright-webview-(linux|darwin|win32)-(x64|arm64)(-gnu|-msvc)?$/);
});
