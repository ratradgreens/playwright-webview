// Creates the npm platform packages that carry the prebuilt native addon, and optionally adds them to
// the main package as optional dependencies.
// Usage: node scripts/lib/platform-packages.mjs <version> <addon-dir> <out-dir> [--allow-missing] [--wire-main]
// <addon-dir> holds playwright-webview.<platform>.node files as built by release.yml.
import fs from 'node:fs';
import path from 'node:path';

export const platforms = [
  { id: 'linux-x64-gnu', os: 'linux', cpu: 'x64', libc: 'glibc', target: 'x86_64-unknown-linux-gnu' },
  { id: 'linux-arm64-gnu', os: 'linux', cpu: 'arm64', libc: 'glibc', target: 'aarch64-unknown-linux-gnu' },
  { id: 'darwin-x64', os: 'darwin', cpu: 'x64', target: 'x86_64-apple-darwin' },
  { id: 'darwin-arm64', os: 'darwin', cpu: 'arm64', target: 'aarch64-apple-darwin' },
  { id: 'win32-x64-msvc', os: 'win32', cpu: 'x64', target: 'x86_64-pc-windows-msvc' },
  { id: 'win32-arm64-msvc', os: 'win32', cpu: 'arm64', target: 'aarch64-pc-windows-msvc' },
];
export const scope = '@ratradgreens';
export const packageName = (id) => `${scope}/playwright-webview-${id}`;

if (import.meta.url === `file://${process.argv[1]}`) {
  const args = process.argv.slice(2);
  const flags = new Set(args.filter((a) => a.startsWith('--')));
  const [version, addonDir, outDir] = args.filter((a) => !a.startsWith('--'));
  if (!version || !addonDir || !outDir) {
    console.error('usage: platform-packages.mjs <version> <addon-dir> <out-dir> [--allow-missing] [--wire-main]');
    process.exit(2);
  }
  const root = path.resolve(import.meta.dirname, '../..');
  const made = [];
  for (const p of platforms) {
    const addon = path.join(addonDir, `playwright-webview.${p.id}.node`);
    const has = fs.existsSync(addon);
    if (!has && !flags.has('--allow-missing')) {
      console.error(`missing ${addon}`);
      process.exit(1);
    }
    const dir = path.join(outDir, p.id);
    fs.mkdirSync(dir, { recursive: true });
    const pkg = {
      name: packageName(p.id),
      version,
      description: `Prebuilt native addon of playwright-webview for ${p.id}. Installed automatically by playwright-webview.`,
      license: 'Apache-2.0',
      repository: { type: 'git', url: 'git+https://github.com/ratradgreens/playwright-webview.git' },
      homepage: 'https://ratradgreens.github.io/playwright-webview/',
      os: [p.os],
      cpu: [p.cpu],
      ...(p.libc ? { libc: [p.libc] } : {}),
      ...(has ? { main: 'playwright-webview.node', files: ['playwright-webview.node', 'LICENSE', 'NOTICE'] } : { files: ['LICENSE', 'NOTICE'] }),
      engines: { node: '>=20' },
    };
    fs.writeFileSync(path.join(dir, 'package.json'), JSON.stringify(pkg, null, 2) + '\n');
    fs.writeFileSync(
      path.join(dir, 'README.md'),
      `# ${pkg.name}\n\nUnofficial community project. Not affiliated with or endorsed by Microsoft or the Playwright team.\n\n` +
        (has
          ? `The prebuilt native addon of [playwright-webview](https://www.npmjs.com/package/playwright-webview) for ${p.id}. Do not install it directly; \`playwright-webview\` lists it as an optional dependency and npm picks the one for your machine.\n`
          : `Placeholder that reserves the name. The native addon for ${p.id} ships in a later version of [playwright-webview](https://www.npmjs.com/package/playwright-webview).\n`),
    );
    for (const f of ['LICENSE', 'NOTICE']) fs.copyFileSync(path.join(root, f), path.join(dir, f));
    if (has) fs.copyFileSync(addon, path.join(dir, 'playwright-webview.node'));
    made.push(`${pkg.name}@${version}${has ? '' : ' (no addon)'}`);
  }
  if (flags.has('--wire-main')) {
    const mainPath = path.join(root, 'packages/node/package.json');
    const main = JSON.parse(fs.readFileSync(mainPath, 'utf8'));
    main.optionalDependencies = Object.fromEntries(platforms.map((p) => [packageName(p.id), version]));
    fs.writeFileSync(mainPath, JSON.stringify(main, null, 2) + '\n');
    made.push('packages/node/package.json: optionalDependencies set');
  }
  console.log(made.join('\n'));
}
