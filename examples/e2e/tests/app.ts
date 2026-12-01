// Starts examples/wry-minimal with the agent on and connects Playwright to it, through the
// playwright-webview npm package. With PWWV_ANDROID=1 it starts examples/android-minimal on the adb
// device instead (install the APK first), reads the endpoint from logcat and forwards its port.
import type { Browser } from '@playwright/test';
import { type ChildProcess, execFileSync, spawn } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { chromium, webkit } from '@playwright/test';
import { launchApp as launch } from 'playwright-webview';

export const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../../..');
export const appBin = process.env.APP_BIN || path.join(root, 'target/debug', process.platform === 'win32' ? 'wry-minimal.exe' : 'wry-minimal');
/** Drive examples/android-minimal on the adb device instead of a desktop app. */
export const android = process.env.PWWV_ANDROID === '1';
/** The browser type whose protocol the app's webview speaks: Chromium for WebView2 and Android WebView, WebKit elsewhere. */
export const engine = android || process.platform === 'win32' ? chromium : webkit;

export async function launchApp(): Promise<{ browser: Browser; app: ChildProcess; endpoint: string }> {
  if (android) return launchAndroid();
  const app = await launch({ executable: appBin, timeout: 15_000 });
  return { browser: app.browser as unknown as Browser, app: app.process, endpoint: app.endpoint };
}

const ANDROID_APP = 'dev.pwwv.example';
const adb = (...args: string[]) => execFileSync(process.env.ADB || 'adb', args, { encoding: 'utf8' });

/** Starts the app with the agent on, forwards its port and connects. `app.kill()` stops the app. */
async function launchAndroid(): Promise<{ browser: Browser; app: ChildProcess; endpoint: string }> {
  adb('shell', 'am', 'force-stop', ANDROID_APP);
  adb('logcat', '-c');
  const port = 20000 + Math.floor(Math.random() * 20000);
  adb('shell', 'am', 'start', '-n', `${ANDROID_APP}/.Main`, '--ez', 'pwwv', 'true', '--ei', 'pwwv_port', String(port));
  // The logcat reader stands in for the app process: killing it also stops the app.
  const app = spawn(process.env.ADB || 'adb', ['logcat', '-v', 'raw', '-s', 'pwwv:I'], { stdio: ['ignore', 'pipe', 'ignore'] });
  const kill = app.kill.bind(app);
  app.kill = (signal?: NodeJS.Signals | number) => {
    try { adb('shell', 'am', 'force-stop', ANDROID_APP); } catch {}
    return kill(signal);
  };
  const endpoint = await new Promise<string>((resolve, reject) => {
    let out = '';
    const timer = setTimeout(() => { app.kill(); reject(new Error(`no endpoint in logcat after 30 s:\n${out}`)); }, 30_000);
    app.stdout!.on('data', d => {
      out += d;
      const m = /PLAYWRIGHT_WEBVIEW_ENDPOINT=(ws:\S+)/.exec(out);
      if (m) { clearTimeout(timer); resolve(m[1]); }
    });
  });
  adb('forward', `tcp:${port}`, `tcp:${port}`);
  const browser = await chromium.connect(endpoint, { timeout: 15_000 });
  return { browser, app, endpoint };
}
