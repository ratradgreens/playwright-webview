// Shared by the scenarios: the transport over wry IPC, logging, and a tiny assertion runner.
import { connectTransport } from 'app://localhost/client.mjs';

export const log = (...a) => window.ipc.postMessage('!log ' + a.map((x) => (typeof x === 'string' ? x : JSON.stringify(x))).join(' '));

window.addEventListener('unhandledrejection', (e) => log('controller unhandled rejection: ' + (e.reason && (e.reason.message + '\n' + e.reason.stack) || e.reason)));

export async function connect() {
  const transport = { send: (m) => window.ipc.postMessage(m) };
  window.__pwwvRecv = (m) => transport.onmessage?.(m);
  return connectTransport(transport);
}

let failed = 0;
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
  log(failed ? `${failed} failed` : 'all passed');
  window.ipc.postMessage('!done ' + (failed ? 1 : 0));
}
