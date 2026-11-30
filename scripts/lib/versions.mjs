// Reads, checks and sets the version in every manifest that is released together.
// Usage: node scripts/lib/versions.mjs get | check <version> | set <version>
import fs from 'node:fs';
import path from 'node:path';

const root = path.resolve(import.meta.dirname, '../..');
const cargo = path.join(root, 'Cargo.toml');
const pkgs = ['package.json', 'injected/package.json', 'packages/node/package.json', 'examples/e2e/package.json', 'site/package.json'];

const cargoVersion = () => /\[workspace\.package\][^[]*?\nversion = "([^"]+)"/.exec(fs.readFileSync(cargo, 'utf8'))?.[1];
const read = (p) => JSON.parse(fs.readFileSync(path.join(root, p), 'utf8'));

function all() {
  const out = { 'Cargo.toml': cargoVersion() };
  for (const p of pkgs) out[p] = read(p).version;
  const e2e = read('examples/e2e/package.json');
  out['examples/e2e -> playwright-webview'] = (e2e.dependencies ?? e2e.devDependencies)?.['playwright-webview'];
  const ws = fs.readFileSync(cargo, 'utf8');
  for (const m of ws.matchAll(/^(playwright-webview-\w+) = \{ path = "[^"]+", version = "([^"]+)" \}/gm)) out[`Cargo.toml -> ${m[1]}`] = m[2];
  return out;
}

const [cmd, v] = process.argv.slice(2);
if (cmd === 'get') {
  console.log(cargoVersion());
} else if (cmd === 'check') {
  const bad = Object.entries(all()).filter(([, x]) => x !== v);
  if (bad.length) {
    for (const [k, x] of bad) console.error(`${k}: ${x}, expected ${v}`);
    process.exit(1);
  }
  console.log(`all manifests are at ${v}`);
} else if (cmd === 'set' && /^\d+\.\d+\.\d+(-[\w.]+)?$/.test(v ?? '')) {
  let ws = fs.readFileSync(cargo, 'utf8');
  ws = ws.replace(/(\[workspace\.package\][^[]*?\nversion = ")[^"]+"/, `$1${v}"`);
  ws = ws.replace(/^(playwright-webview-\w+ = \{ path = "[^"]+", version = ")[^"]+"/gm, `$1${v}"`);
  fs.writeFileSync(cargo, ws);
  for (const p of pkgs) {
    const j = read(p);
    j.version = v;
    for (const d of [j.dependencies, j.devDependencies]) if (d?.['playwright-webview']) d['playwright-webview'] = v;
    fs.writeFileSync(path.join(root, p), JSON.stringify(j, null, p.startsWith('site/') ? '\t' : 2) + '\n');
  }
  console.log(`set ${v}`);
} else {
  console.error('usage: versions.mjs get | check <version> | set <version>');
  process.exit(2);
}
