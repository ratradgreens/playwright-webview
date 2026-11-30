// The napi addon: a system webview window hosted by this Node process, driven by Playwright.
//
//   import { launch } from 'playwright-webview/native';
//   const { page, close } = await launch({ html: '<button>go</button>' });
import fs from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { connect, type Connection } from './index.js';

export interface NativeLaunchOptions {
  url?: string;
  html?: string;
  width?: number;
  height?: number;
  title?: string;
}

interface Addon {
  launch(o?: NativeLaunchOptions): string;
  close(): void;
  version(): string;
}

const require = createRequire(import.meta.url);

/** The platform package name for this machine, or null when none is published for it. */
export function platformPackage(): string | null {
  const { platform, arch } = process;
  const abi = platform === 'linux' ? (isMusl() ? null : 'gnu') : platform === 'win32' ? 'msvc' : '';
  if (abi === null || !['x64', 'arm64'].includes(arch)) return null;
  if (!['linux', 'darwin', 'win32'].includes(platform)) return null;
  return `@ratradgreens/playwright-webview-${platform}-${arch}${abi ? '-' + abi : ''}`;
}

function isMusl(): boolean {
  try {
    const r = process.report?.getReport() as { header?: { glibcVersionRuntime?: string } } | undefined;
    return !r?.header?.glibcVersionRuntime;
  } catch {
    return false;
  }
}

/** Where the addon would be loaded from, in resolution order, and which one exists. */
export function resolveAddon(cwd = process.cwd()): { tried: string[]; found: string | null } {
  const tried: string[] = [];
  const env = process.env.PLAYWRIGHT_WEBVIEW_NATIVE;
  if (env) {
    tried.push(env);
    if (fs.existsSync(env)) return { tried, found: env };
  }
  // A self-build in the project root: the nearest .playwright-webview/native from cwd upwards.
  for (let d = path.resolve(cwd); ; d = path.dirname(d)) {
    const local = path.join(d, '.playwright-webview', 'native', 'playwright-webview.node');
    if (fs.existsSync(local)) {
      tried.push(local);
      return { tried, found: local };
    }
    if (path.dirname(d) === d) {
      tried.push(path.join(path.resolve(cwd), '.playwright-webview', 'native', 'playwright-webview.node') + ' (and parent folders)');
      break;
    }
  }
  const pkg = platformPackage();
  if (pkg) {
    tried.push(pkg);
    try {
      return { tried, found: require.resolve(pkg) };
    } catch {}
  }
  return { tried, found: null };
}

let addon: Addon | undefined;

/** Loads the addon or throws an error that names the platform and the self-build command. */
export function loadAddon(): Addon {
  if (addon) return addon;
  const { tried, found } = resolveAddon();
  if (!found) {
    throw new Error(
      `playwright-webview: no native addon for ${process.platform}-${process.arch}.\n` +
        `Tried:\n${tried.map(t => '  ' + t).join('\n')}\n` +
        'Build one from source with: npx playwright-webview build',
    );
  }
  addon = require(found) as Addon;
  return addon;
}

/** Opens the webview window and connects Playwright to it. One window per process. */
export async function launch(opts: NativeLaunchOptions = {}): Promise<Connection & { endpoint: string; close(): Promise<void> }> {
  process.env.PLAYWRIGHT_WEBVIEW = '1';
  // JavaScriptCore uses SIGUSR1 for its garbage collector by default, which Node needs for the
  // inspector. A real-time signal avoids the clash.
  if (process.platform === 'linux') process.env.JSC_SIGNAL_FOR_GC ??= '40';
  const a = loadAddon();
  const endpoint = a.launch(opts);
  const conn = await connect(endpoint);
  return {
    ...conn,
    endpoint,
    async close() {
      await conn.browser.close().catch(() => {});
      a.close();
    },
  };
}
