// Starts examples/wry-minimal with the agent on and connects Playwright to it.
import { webkit, type Browser } from '@playwright/test';
import { spawn, type ChildProcess } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';

const root = path.resolve(path.dirname(new URL(import.meta.url).pathname), '../../..');

export async function launchApp(): Promise<{ browser: Browser; app: ChildProcess; endpoint: string }> {
  const bin = process.env.APP_BIN || path.join(root, 'target/debug/wry-minimal');
  const app = spawn(bin, [], { env: { ...process.env, PLAYWRIGHT_WEBVIEW: '1' }, stdio: ['ignore', 'pipe', process.env.APP_LOG ? fs.openSync(process.env.APP_LOG, 'w') : 'inherit'] });
  const endpoint = await new Promise<string>((resolve, reject) => {
    let buf = '';
    const timer = setTimeout(() => reject(new Error('app did not print an endpoint within 15s')), 15_000);
    app.stdout!.on('data', (d: Buffer) => {
      buf += d.toString();
      const m = /PLAYWRIGHT_WEBVIEW_ENDPOINT=(\S+)/.exec(buf);
      if (m) {
        clearTimeout(timer);
        resolve(m[1]);
      }
    });
    app.on('exit', code => reject(new Error('app exited with code ' + code)));
  });
  const browser = await webkit.connect(endpoint);
  return { browser, app, endpoint };
}
