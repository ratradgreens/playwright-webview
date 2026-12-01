// playwright-webview: start a native app with its webview agent on and connect Playwright to it.
// Unofficial community project. Not affiliated with or endorsed by Microsoft or the Playwright team.
import { spawn, type ChildProcess } from 'node:child_process';
import type { Browser, BrowserContext, Page } from 'playwright-core';
import { readEndpoint } from './endpoint.js';

export { readEndpoint } from './endpoint.js';
export { PLAYWRIGHT_VERSION } from './version.js';

export interface Connection {
  browser: Browser;
  context: BrowserContext;
  page: Page;
}

export interface App extends Connection {
  endpoint: string;
  process: ChildProcess;
  /** Disconnects Playwright and stops the app. */
  close(): Promise<void>;
}

export interface LaunchAppOptions {
  /** Path to the app's executable (a debug build with the `automation` feature). */
  executable: string;
  args?: string[];
  /** Extra environment variables. `PLAYWRIGHT_WEBVIEW=1` is always set. */
  env?: Record<string, string | undefined>;
  cwd?: string;
  /** Milliseconds to wait for the endpoint and the connection. Default 30000. */
  timeout?: number;
  /** Where the app's stdout and stderr go after start-up. Default: stderr inherited, stdout dropped. */
  stdio?: 'inherit' | 'ignore';
}

/** The Playwright browser type that matches the system webview: Chromium for WebView2 (Windows),
 * WebKit for WebKitGTK and WKWebView. */
export function engine(platform: string = process.platform): 'chromium' | 'webkit' {
  return platform === 'win32' ? 'chromium' : 'webkit';
}

/** Connects to a running app's endpoint (`ws://127.0.0.1:PORT/TOKEN`). */
export async function connect(endpoint: string, opts: { timeout?: number } = {}): Promise<Connection> {
  const pw = await import('playwright-core');
  const browser = await pw[engine()].connect(endpoint, { timeout: opts.timeout ?? 30_000 });
  const context = browser.contexts()[0];
  const page = context.pages()[0];
  return { browser, context, page };
}

/** Starts the app with `PLAYWRIGHT_WEBVIEW=1`, waits for its endpoint and connects to it. */
export async function launchApp(opts: LaunchAppOptions): Promise<App> {
  const timeout = opts.timeout ?? 30_000;
  const child = spawn(opts.executable, opts.args ?? [], {
    cwd: opts.cwd,
    env: { ...process.env, ...opts.env, PLAYWRIGHT_WEBVIEW: '1' },
    stdio: ['ignore', 'pipe', opts.stdio === 'ignore' ? 'ignore' : 'inherit'],
  });
  const spawnError = new Promise<never>((_, reject) => child.once('error', e => reject(new Error(`could not start ${opts.executable}: ${e.message}`))));
  let conn: Connection;
  let endpoint: string;
  try {
    endpoint = await Promise.race([readEndpoint(child, { timeout }), spawnError]);
    if (opts.stdio === 'inherit') child.stdout!.pipe(process.stdout);
    else child.stdout!.resume();
    conn = await connect(endpoint, { timeout });
  } catch (e) {
    child.kill();
    throw e;
  }
  return {
    ...conn,
    endpoint,
    process: child,
    async close() {
      await conn.browser.close().catch(() => {});
      if (child.exitCode === null && child.signalCode === null) {
        const exited = new Promise(r => child.once('exit', r));
        child.kill();
        await Promise.race([exited, new Promise(r => setTimeout(r, 3000))]);
        if (child.exitCode === null && child.signalCode === null) child.kill('SIGKILL');
      }
    },
  };
}
