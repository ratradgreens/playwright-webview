// Starts examples/wry-minimal with the agent on and connects Playwright to it, through the
// playwright-webview npm package.
import type { Browser } from '@playwright/test';
import type { ChildProcess } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium, webkit } from '@playwright/test';
import { launchApp as launch } from 'playwright-webview';

export const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..');
export const appBin = process.env.APP_BIN || path.join(root, 'target/debug', process.platform === 'win32' ? 'wry-minimal.exe' : 'wry-minimal');
/** The browser type whose protocol the app's webview speaks: Chromium for WebView2, WebKit elsewhere. */
export const engine = process.platform === 'win32' ? chromium : webkit;

export async function launchApp(): Promise<{ browser: Browser; app: ChildProcess; endpoint: string }> {
  const app = await launch({ executable: appBin, timeout: 15_000 });
  return { browser: app.browser as unknown as Browser, app: app.process, endpoint: app.endpoint };
}
