#!/usr/bin/env node
// npx playwright-webview build | doctor | endpoint <executable> [args...]
import { spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import { readEndpoint } from './endpoint.js';
import { platformPackage, resolveAddon } from './native.js';
import { PLAYWRIGHT_VERSION } from './version.js';

const HELP = `Usage: playwright-webview <command>

  build                 Build the native addon from source into .playwright-webview/native/
  doctor                Show platform, addon resolution and Playwright version compatibility
  endpoint <exe> [args] Start an app with PLAYWRIGHT_WEBVIEW=1 and print its endpoint
`;

const [cmd, ...rest] = process.argv.slice(2);

function has(cmdName: string, args = ['--version']): boolean {
  return spawnSync(cmdName, args, { stdio: 'ignore', shell: process.platform === 'win32' }).status === 0;
}

function findWorkspace(from: string): string | null {
  for (let d = path.resolve(from); ; d = path.dirname(d)) {
    const crate = path.join(d, 'crates', 'playwright-webview-node', 'Cargo.toml');
    if (fs.existsSync(crate)) return d;
    if (path.dirname(d) === d) return null;
  }
}

function build(): number {
  if (!has('cargo')) {
    console.error('cargo not found. Install Rust from https://rustup.rs and run this again.');
    return 1;
  }
  if (process.platform === 'linux' && !has('pkg-config', ['--exists', 'webkit2gtk-4.1'])) {
    console.error('WebKitGTK development files not found.\n  Debian/Ubuntu: sudo apt-get install libwebkit2gtk-4.1-dev\n  Fedora: sudo dnf install webkit2gtk4.1-devel\n  Arch: sudo pacman -S webkit2gtk-4.1');
    return 1;
  }
  const out = path.join(process.cwd(), '.playwright-webview');
  let ws = findWorkspace(process.cwd());
  if (!ws) {
    if (!has('git')) {
      console.error('git not found; it is needed to fetch the playwright-webview source.');
      return 1;
    }
    const version = JSON.parse(fs.readFileSync(new URL('../package.json', import.meta.url), 'utf8')).version as string;
    ws = path.join(out, 'src');
    if (!fs.existsSync(path.join(ws, 'Cargo.toml'))) {
      console.log(`fetching playwright-webview v${version} source into ${ws}`);
      const r = spawnSync('git', ['clone', '--depth', '1', '--branch', `v${version}`, 'https://github.com/ratradgreens/playwright-webview.git', ws], { stdio: 'inherit' });
      if (r.status !== 0) return r.status ?? 1;
    }
  }
  console.log('cargo build --release -p playwright-webview-node');
  const r = spawnSync('cargo', ['build', '--release', '-p', 'playwright-webview-node'], { cwd: ws, stdio: 'inherit' });
  if (r.status !== 0) return r.status ?? 1;
  const lib = { linux: 'libplaywright_webview_node.so', darwin: 'libplaywright_webview_node.dylib', win32: 'playwright_webview_node.dll' }[process.platform as string];
  const targetDir = process.env.CARGO_TARGET_DIR ?? path.join(ws, 'target');
  const src = lib && path.join(targetDir, 'release', lib);
  if (!src || !fs.existsSync(src)) {
    console.error(`built library not found at ${src}`);
    return 1;
  }
  const dest = path.join(out, 'native', 'playwright-webview.node');
  fs.mkdirSync(path.dirname(dest), { recursive: true });
  fs.copyFileSync(src, dest);
  console.log(`wrote ${dest}`);
  return 0;
}

function doctor(): number {
  console.log(`platform:           ${process.platform}-${process.arch}, Node ${process.versions.node}`);
  console.log(`platform package:   ${platformPackage() ?? 'none published for this platform'}`);
  const { tried, found } = resolveAddon();
  console.log(`native addon:       ${found ?? 'not found'}`);
  if (!found) console.log(`  tried: ${tried.join(', ')}\n  build one with: npx playwright-webview build`);
  let pw = 'not installed';
  try {
    const req = createRequire(path.join(process.cwd(), 'noop.js'));
    pw = JSON.parse(fs.readFileSync(req.resolve('playwright-core/package.json'), 'utf8')).version;
  } catch {}
  const mm = (v: string) => v.split('.').slice(0, 2).join('.');
  const okVersion = pw !== 'not installed' && mm(pw) === mm(PLAYWRIGHT_VERSION);
  console.log(`playwright-core:    ${pw} (supported: ${mm(PLAYWRIGHT_VERSION)}.x) ${okVersion ? 'ok' : 'MISMATCH'}`);
  return okVersion ? 0 : 1;
}

async function endpoint(args: string[]): Promise<number> {
  if (!args[0]) {
    console.error('Usage: playwright-webview endpoint <executable> [args...]');
    return 2;
  }
  const child = spawn(args[0], args.slice(1), { env: { ...process.env, PLAYWRIGHT_WEBVIEW: '1' }, stdio: ['ignore', 'pipe', 'inherit'] });
  const ep = await readEndpoint(child);
  console.log(ep);
  console.error('the app keeps running; press Ctrl+C to stop it');
  child.stdout!.resume();
  process.on('SIGINT', () => child.kill());
  await new Promise(r => child.once('exit', r));
  return 0;
}

const run: Record<string, () => number | Promise<number>> = { build, doctor, endpoint: () => endpoint(rest) };
if (!cmd || cmd === '-h' || cmd === '--help' || !run[cmd]) {
  process.stdout.write(HELP);
  process.exit(cmd && !['-h', '--help'].includes(cmd) ? 2 : 0);
}
Promise.resolve(run[cmd]()).then(
  code => process.exit(code),
  e => {
    console.error(e instanceof Error ? e.message : e);
    process.exit(1);
  },
);
