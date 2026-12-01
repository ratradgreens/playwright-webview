#!/usr/bin/env node
// Bundles src/index.ts into crates/playwright-webview/assets/injected.min.js (embedded with include_str!).
import { build } from 'esbuild';
import fs from 'node:fs';
import zlib from 'node:zlib';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));  // a URL pathname is /D:/... on Windows

// --tests bundles the DOM tests (test/dom) for examples/e2e/tests/injected.spec.ts instead.
if (process.argv.includes('--tests')) {
  const outfile = path.resolve(here, '../.playwright-webview/injected-dom-tests.js');
  await build({ entryPoints: [path.join(here, 'test/dom/cases.ts')], bundle: true, format: 'iife', target: ['safari15'], outfile, logLevel: 'warning' });
  console.log(`wrote ${path.relative(process.cwd(), outfile)}`);
  process.exit(0);
}
const out = path.resolve(here, '../crates/playwright-webview/assets/injected.min.js');
const r = await build({
  entryPoints: [path.join(here, 'src/index.ts')],
  bundle: true,
  minify: true,
  format: 'iife',
  target: ['safari15'],
  legalComments: 'none',
  write: false,
  banner: { js: '/* playwright-webview injected script. Portions copyright (c) Microsoft Corporation, Apache-2.0. */' },
});
const code = r.outputFiles[0].text.trim() + '\n';
fs.mkdirSync(path.dirname(out), { recursive: true });
fs.writeFileSync(out, code);
const gz = zlib.gzipSync(code, { level: 9 }).length;
console.log(`injected.min.js: ${code.length} bytes, ${gz} gzip`);
if (code.length > 40 * 1024 || gz > 15 * 1024) {
  console.error('injected script over budget (40 KB minified, 15 KB gzip)');
  process.exit(1);
}
