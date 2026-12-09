// The scenarios' lib.mjs for Node (scenarios.mjs): connects to the Android app's test server instead of
// the in-app transport. Same exports as examples/embedded/scenarios/lib.mjs.
import { chromium } from 'playwright-core';

export const log = (...a) => console.log(a.map((x) => (typeof x === 'string' ? x : JSON.stringify(x))).join(' '));

let failed = 0;
let finished = false;
export const state = { endpoint: '', blank: '', failed: () => failed, finished: () => finished };

export async function connect() {
  const browser = await chromium.connect(state.endpoint, { timeout: 15_000 });
  const context = browser.contexts()[0];
  const page = context.pages()[0];
  // The embedded app starts on its blank page; start there too.
  await page.goto(state.blank);
  return { browser, context, page };
}

export async function check(name, fn) {
  const t0 = performance.now();
  try {
    await fn();
    log(`ok   ${name} (${Math.round(performance.now() - t0)} ms)`);
  } catch (e) {
    failed++;
    log(`FAIL ${name}: ${e && e.message} | ${e && e.stack ? e.stack.split('\n').slice(0, 2).join(' | ') : ''}`);
  }
}

export function eq(a, b, what = '') {
  const x = JSON.stringify(a), y = JSON.stringify(b);
  if (x !== y) throw new Error(`${what} expected ${y}, got ${x}`);
}

export function done() {
  finished = true;
  log(failed ? `${failed} failed` : 'all passed');
}
