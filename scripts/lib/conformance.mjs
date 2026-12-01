// Rewrites this platform's column of docs/platform-support.md from a Playwright JSON report.
// Usage: node conformance.mjs <report.json> <linux|windows|macos|android> [--check]
// A row becomes its label ("Works", or "Not supported" for a row whose tests check the error) when
// every test mapped to it passed, "Partial" when some passed and some failed, "Fails" when none
// passed, and stays as written when none of its tests ran. --check exits 1 instead of writing when
// the file would change.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const [reportPath, os, flag] = process.argv.slice(2);
const column = { linux: 1, windows: 2, macos: 3, android: 4 }[os];
if (!reportPath || !column) {
  console.error('usage: node conformance.mjs <report.json> <linux|windows|macos|android> [--check]');
  process.exit(2);
}

// Row (first cell, verbatim) -> exact test titles that prove it. `label` is written when they pass.
const ROWS = {
  'Connect with `webkit.connect`': ['click a button in the system webview', 'fixture page is the app page'],
  '`goto`, `reload`, `goBack`, `goForward`': ['navigation history and reload'],
  '`setContent`, `content`': ['setContent and content', 'locator.evaluate keeps working after setContent replaces the document'],
  'Locators: CSS, text, role, label, test id, XPath, chains, filters': ['locators: label, test id, placeholder, alt, title, XPath, chains and filters'],
  'Actions: click, fill, press, type, check, select, hover, drag': [
    'fill, press and input value', 'checkbox, select and visibility', 'hover and drag', 'mouse drag on elements that are not draggable',
  ],
  'File inputs (`setInputFiles`)': ['file inputs'],
  '`expect` matchers with auto-retry': ['expect failure reports the received text', 'waits for elements that appear later'],
  '`evaluate`, `evaluateHandle`, element handles, `page.$`, `page.$$`': [
    'evaluate and handles', 'evaluate sees page globals named like wrapper variables', 'handles the client holds survive locator.evaluate on the same element',
  ],
  'Keyboard and mouse': ['keyboard and mouse'],
  'Screenshots of page and elements (PNG)': ['element screenshots are PNGs of the element size'],
  'Dialogs (`alert`, `confirm`, `prompt`)': ['dialogs'],
  'Console messages and page errors': ['console and page errors arrive as events'],
  '`addInitScript`': ['addInitScript runs before page scripts in new documents', 'init scripts can be removed again'],
  '`addScriptTag`, `addStyleTag` with inline content': ['addScriptTag and addStyleTag with inline content'],
  '`setViewportSize`': ['setViewportSize changes the layout viewport'],
  '`newContext`, `newPage`': { tests: ['unsupported features fail with a clear error'], label: 'Not supported' },
};

const report = JSON.parse(fs.readFileSync(reportPath, 'utf8'));
const results = new Map(); // title -> 'passed' | 'failed' | 'skipped'
const walk = suite => {
  for (const s of suite.suites ?? []) walk(s);
  for (const spec of suite.specs ?? []) {
    const statuses = spec.tests.flatMap(t => t.results.map(r => r.status));
    const status = statuses.length === 0 ? 'skipped'
      : statuses.every(s => s === 'skipped') ? 'skipped'
      : spec.ok ? 'passed' : 'failed';
    results.set(spec.title, status);
  }
};
for (const s of report.suites ?? []) walk(s);

const docPath = path.join(path.dirname(fileURLToPath(import.meta.url)), '../../docs/platform-support.md');
const before = fs.readFileSync(docPath, 'utf8');
// Git on Windows checks the file out with CRLF; keep whichever line ending it has.
const eol = before.includes('\r\n') ? '\r\n' : '\n';
const summary = [];
// Only the first table (the support matrix) is rewritten; later tables reuse row names.
let table = 'before';
const after = before.split(eol).map(line => {
  if (table === 'before' && line.startsWith('| Feature')) table = 'in';
  else if (table === 'in' && !line.startsWith('|')) table = 'after';
  if (table !== 'in' || line.startsWith('| ---') || line.startsWith('| Feature')) return line;
  const cells = line.slice(2, -2).split(' | ');
  const spec = ROWS[cells[0]];
  if (!spec) return line;
  const { tests, label = 'Works' } = Array.isArray(spec) ? { tests: spec } : spec;
  const statuses = tests.map(t => results.get(t) ?? 'missing');
  let cell = cells[column];
  if (statuses.includes('failed')) cell = statuses.includes('passed') ? 'Partial' : 'Fails';
  else if (statuses.every(s => s === 'passed')) cell = label;
  if (cell !== cells[column]) summary.push(`${cells[0]}: ${cells[column]} -> ${cell}`);
  cells[column] = cell;
  return `| ${cells.join(' | ')} |`;
}).join(eol);

for (const [row, spec] of Object.entries(ROWS)) {
  if (!before.includes(`| ${row} |`)) console.error(`warn: row not found in platform-support.md: ${row}`);
  for (const t of Array.isArray(spec) ? spec : spec.tests) if (!results.has(t)) console.error(`warn: no result for "${t}"`);
}
const failed = [...results].filter(([, s]) => s === 'failed').map(([t]) => t);
console.log(JSON.stringify({ os, passed: [...results.values()].filter(s => s === 'passed').length, failed, changes: summary }));
if (after !== before) {
  if (flag === '--check') { console.error('docs/platform-support.md is out of date:\n  ' + summary.join('\n  ')); process.exit(1); }
  fs.writeFileSync(docPath, after);
}
process.exit(failed.length ? 1 : 0);
