// In-page handlers called by the agent through the bridge. Runs in an isolated world.
// Waiting, actionability and expect logic ported from Playwright's injectedScript.ts.
// Copyright (c) Microsoft Corporation, Apache-2.0. Modified by playwright-webview contributors.

import { accessibleName, getRole } from './aria';
import {
  cached, checkedState, containsComposed, elementText, followLabel, hitTarget, isDisabled, isEditable, isVisible,
  normalize, preview,
} from './dom';
import { queryAll, SelectorError } from './selectors';

declare const __pwwvBridge: { handle(name: string, fn: (a: any) => unknown): void };

type Args = Record<string, any> & { selector?: string; strict?: boolean; handle?: string; timeout?: number };
type ProtoErr = { name: string; message: string };

const CONT = Symbol('continue');
type Polled<T> = T | typeof CONT;

class TimeoutErr extends Error {
  constructor() {
    super('Timeout exceeded');
    this.name = 'TimeoutError';
  }
}

// ---------------------------------------------------------------- element handles

const els = new Map<number, Element>();
let nextId = 1;
const onShare = (e: Event) => void els.set((e as UIEvent).detail, e.composedPath()[0] as Element);
// document.open() (setContent) erases the window's listeners too, so every command adds it again.
// The same function reference makes repeated calls no-ops.
// Trusted keyup events this document has seen. Some webviews (WebKitGTK) queue key events in the app
// process while later scripts go straight to the page, so the agent counts keys in to know they landed.
let keyups = 0;
const onKeyUp = (e: Event) => void (e.isTrusted && keyups++);
const listen = () => {
  addEventListener('__pwwv_el_iso', onShare, true);
  addEventListener('keyup', onKeyUp, true);
};
listen();

/** Gives the element a new id in both worlds. Every handle gets its own id, as in Playwright, so
 * disposing one handle never invalidates another handle to the same element. */
function register(el: Element): number {
  const id = nextId++;
  els.set(id, el);
  el.dispatchEvent(new UIEvent('__pwwv_el_main', { detail: id, composed: true, bubbles: true }));
  return id;
}

// ---------------------------------------------------------------- helpers

const sleep = (ms: number) => new Promise(r => setTimeout(r, ms));
const raf = () => new Promise<void>(r => {
  requestAnimationFrame(() => r());
  setTimeout(r, 50);
});

/** Polls `fn` until it returns a value, with Playwright's backoff, until `timeout` ms (0 = none). */
async function poll<T>(a: Args, fn: () => Polled<T> | Promise<Polled<T>>): Promise<T> {
  const deadline = a.timeout ? performance.now() + a.timeout : Infinity;
  const waits = [0, 20, 50, 100, 100, 500];
  for (let i = 0; ; i++) {
    const r = await cachedAsync(fn);
    if (r !== CONT) return r as T;
    const left = deadline - performance.now();
    if (left <= 0) throw new TimeoutErr();
    await sleep(Math.min(waits[Math.min(i, waits.length - 1)], left));
  }
}

const cachedAsync = <T>(fn: () => T | Promise<T>): T | Promise<T> => cached(fn);

function q(s: string) {
  return "'" + s.replace(/\\/g, '\\\\').replace(/'/g, "\\'") + "'";
}

/** Readable form of a selector for logs, close to Playwright's asLocator output. */
export function describe(selector: string | undefined): string {
  if (!selector) return 'page';
  const role = /^internal:role=([a-z]+)(?:\[name=(["'])((?:\\.|.)*?)\2([is])?\])?$/.exec(selector);
  if (role) return role[3] !== undefined ? `getByRole(${q(role[1])}, { name: ${q(role[3])}${role[4] === 's' ? ', exact: true' : ''} })` : `getByRole(${q(role[1])})`;
  const text = /^internal:text=(["'])((?:\\.|.)*?)\1([is])?$/.exec(selector);
  if (text) return `getByText(${q(text[2])}${text[3] === 's' ? ', { exact: true }' : ''})`;
  const tid = /^internal:testid=\[data-testid=(["'])((?:\\.|.)*?)\1s?\]$/.exec(selector);
  if (tid) return `getByTestId(${q(tid[2])})`;
  return `locator(${q(selector)})`;
}

class Log {
  lines: string[] = [];
  add(s: string) {
    if (this.lines[this.lines.length - 1] !== s) this.lines.push(s);
  }
}

function resolve(a: Args, log?: Log): Element | null {
  if (a.handle !== undefined && a.handle !== null) {
    const e = els.get(+a.handle);
    if (!e || !e.isConnected) throw new Error('Element is not attached to the DOM');
    return e;
  }
  const all = queryAll(a.selector || ':root');
  if (a.strict && all.length > 1) {
    const list = all.slice(0, 10).map((e, i) => `    ${i + 1}) ${preview(e)}`).join('\n');
    throw new Error(`strict mode violation: ${describe(a.selector)} resolved to ${all.length} elements:\n${list}\n`);
  }
  if (all[0] && log) log.add(`  locator resolved to ${preview(all[0])}`);
  return all[0] || null;
}

function rectOf(el: Element) {
  const r = el.getBoundingClientRect();
  return { x: r.left, y: r.top, width: r.width, height: r.height };
}

function fire(el: Element, type: string) {
  el.dispatchEvent(new Event(type, { bubbles: true, composed: type === 'input', cancelable: false }));
}

// ---------------------------------------------------------------- handlers

const handlers: Record<string, (a: Args, log: Log) => unknown> = {
  async actionPoint(a, log) {
    log.add(`waiting for ${describe(a.selector)}`);
    let last = '';
    return poll(a, async () => {
      const el = resolve(a, log);
      if (!el) return CONT;
      if (!a.force) {
        log.add('  waiting for element to be visible, enabled and stable');
        if (!isVisible(el)) return log.add('  element is not visible'), CONT;
        if (isDisabled(el)) return log.add('  element is not enabled'), CONT;
        const r1 = JSON.stringify(rectOf(el));
        await raf();
        if (JSON.stringify(rectOf(el)) !== r1 || (last && last !== r1)) {
          last = r1;
          return log.add('  element is not stable'), CONT;
        }
      }
      const vw = innerWidth;
      const vh = innerHeight;
      let r = el.getBoundingClientRect();
      if (r.bottom <= 0 || r.top >= vh || r.right <= 0 || r.left >= vw || a.position) {
        el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' as ScrollBehavior });
        log.add('  scrolling into view if needed');
        r = el.getBoundingClientRect();
      }
      let x: number;
      let y: number;
      if (a.position) {
        x = r.left + a.position.x;
        y = r.top + a.position.y;
      } else {
        const l = Math.max(r.left, 0);
        const t = Math.max(r.top, 0);
        x = (l + Math.min(r.right, vw)) / 2;
        y = (t + Math.min(r.bottom, vh)) / 2;
      }
      if (!a.force) {
        const hit = hitTarget(x, y);
        const ok = hit && (hit === el || containsComposed(el, hit) || followLabel(hit) === el);
        if (!ok) {
          log.add(`  ${hit ? preview(hit) : 'nothing'} intercepts pointer events`);
          return CONT;
        }
      }
      log.add('  element is visible, enabled and stable');
      return { x, y };
    });
  },

  async fill(a, log) {
    log.add(`waiting for ${describe(a.selector)}`);
    const el = await poll(a, () => {
      const e = resolve(a, log);
      if (!e) return CONT;
      const t = followLabel(e);
      if (!a.force && !isVisible(t)) return log.add('  element is not visible'), CONT;
      if (!isEditable(t)) return log.add('  element is not editable'), CONT;
      return t;
    }) as HTMLInputElement;
    const value: string = a.value;
    if (el.nodeName === 'INPUT') {
      const type = (el.getAttribute('type') || 'text').toLowerCase();
      if (['color', 'date', 'time', 'datetime-local', 'month', 'range', 'week'].includes(type)) {
        el.focus();
        el.value = value.trim();
        if (el.value !== value.trim()) throw new Error('Malformed value');
        fire(el, 'input');
        fire(el, 'change');
        return {};
      }
      if (!['', 'email', 'number', 'password', 'search', 'tel', 'text', 'url'].includes(type)) {
        throw new Error(`Input of type "${type}" cannot be filled`);
      }
      if (type === 'number' && value.trim() && isNaN(Number(value.trim()))) throw new Error('Cannot type text into input[type=number]');
    }
    el.focus();
    if (el.nodeName === 'INPUT' || el.nodeName === 'TEXTAREA') el.select();
    else {
      const range = document.createRange();
      range.selectNodeContents(el);
      const sel = getSelection()!;
      sel.removeAllRanges();
      sel.addRange(range);
    }
    const done = value ? document.execCommand('insertText', false, value) : document.execCommand('delete', false);
    const actual = el.nodeName === 'INPUT' || el.nodeName === 'TEXTAREA' ? el.value : el.textContent;
    if (!done || actual !== value) {
      if (el.nodeName === 'INPUT' || el.nodeName === 'TEXTAREA') {
        const proto = el.nodeName === 'INPUT' ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype;
        Object.getOwnPropertyDescriptor(proto, 'value')!.set!.call(el, value);
      } else el.textContent = value;
      el.dispatchEvent(new InputEvent('input', { bubbles: true, composed: true, inputType: 'insertText', data: value }));
    }
    return {};
  },

  async focus(a, log) {
    const el = await poll(a, () => resolve(a, log) || CONT);
    if (a.scrollOnly) el.scrollIntoView({ block: 'center', inline: 'center', behavior: 'instant' as ScrollBehavior });
    else (el as HTMLElement).focus();
    return {};
  },

  async query(a, log) {
    const op: string = a.op;
    if (op === 'count') return { value: queryAll(a.selector!).length };
    if (op === 'isVisible' || op === 'isHidden') {
      const el = resolve(a, log);
      const v = !!el && isVisible(el);
      return { value: op === 'isVisible' ? v : !v };
    }
    log.add(`waiting for ${describe(a.selector)}`);
    const el = await poll(a, () => resolve(a, log) || CONT);
    switch (op) {
      case 'textContent': return { value: el.textContent };
      case 'innerText':
        if (!(el instanceof HTMLElement)) throw new Error('Node is not an HTMLElement');
        return { value: el.innerText };
      case 'innerHTML': return { value: el.innerHTML };
      case 'getAttribute': return { value: el.getAttribute(a.name) };
      case 'inputValue': {
        const t = followLabel(el) as HTMLInputElement;
        if (!['INPUT', 'TEXTAREA', 'SELECT'].includes(t.nodeName)) throw new Error('Node is not an <input>, <textarea> or <select> element');
        return { value: t.value };
      }
      case 'isEnabled': return { value: !isDisabled(el) };
      case 'isDisabled': return { value: isDisabled(el) };
      case 'isEditable': return { value: isEditable(el) };
      case 'isChecked': return { value: checkedState(followLabel(el)) === 'checked' };
    }
    throw new Error('Unknown query ' + op);
  },

  async checkedState(a, log) {
    const el = await poll(a, () => resolve(a, log) || CONT);
    return { checked: checkedState(followLabel(el)) === 'checked' };
  },

  async selectOption(a, log) {
    log.add(`waiting for ${describe(a.selector)}`);
    const specs: any[] = a.options || [];
    return poll(a, () => {
      const e = resolve(a, log);
      if (!e) return CONT;
      const el = followLabel(e) as HTMLSelectElement;
      if (el.nodeName !== 'SELECT') throw new Error('Element is not a <select> element');
      if (!a.force && !isVisible(el)) return log.add('  element is not visible'), CONT;
      if (isDisabled(el)) return log.add('  element is not enabled'), CONT;
      const opts = Array.from(el.options);
      const picked: HTMLOptionElement[] = [];
      for (const s of specs) {
        const o = opts.find(o =>
          (s.valueOrLabel !== undefined && (o.value === s.valueOrLabel || o.label === s.valueOrLabel)) ||
          (s.value !== undefined && o.value === s.value) ||
          (s.label !== undefined && o.label === s.label) ||
          (s.index !== undefined && o.index === s.index));
        if (!o) return log.add('  did not find some options'), CONT;
        picked.push(o);
        if (!el.multiple) break;
      }
      el.value = undefined as any;
      for (const o of opts) o.selected = picked.includes(o);
      fire(el, 'input');
      fire(el, 'change');
      return { values: picked.map(o => o.value) };
    });
  },

  async setInputFiles(a, log) {
    const el = followLabel(await poll(a, () => resolve(a, log) || CONT)) as HTMLInputElement;
    if (el.nodeName !== 'INPUT' || el.type !== 'file') throw new Error('Node is not an HTMLInputElement of type file');
    const dt = new DataTransfer();
    for (const p of a.payloads || []) {
      const bin = atob(p.buffer || '');
      const u8 = new Uint8Array(bin.length);
      for (let i = 0; i < bin.length; i++) u8[i] = bin.charCodeAt(i);
      dt.items.add(new File([u8], p.name, { type: p.mimeType || '', lastModified: p.lastModifiedMs }));
    }
    el.files = dt.files;
    fire(el, 'input');
    fire(el, 'change');
    return {};
  },

  /** Whether pressing on the element starts an HTML5 drag (a native drag that synthetic input cannot finish). */
  draggable(a, log) {
    const el = resolve(a, log);
    const d = el && el.closest('[draggable]');
    return { draggable: !!(d ? d.getAttribute('draggable') === 'true' : el && el.closest('a[href],img')) };
  },

  /** Runs an HTML5 drag from `source` to `target` with DragEvents, the way the browser sequences them. */
  html5Drag(a, log) {
    const src = resolve(a.source, log), dst = resolve(a.target, log);
    if (!src || !dst) throw new Error('Element is not attached to the DOM');
    const from = src.closest('[draggable=true],a[href],img') || src;
    const dt = new DataTransfer();
    const send = (type: string, el: Element, [x, y]: number[]) => {
      const e = new DragEvent(type, { bubbles: true, cancelable: true, composed: true, clientX: x, clientY: y, dataTransfer: dt });
      if (!e.dataTransfer) Object.defineProperty(e, 'dataTransfer', { value: dt });
      return el.dispatchEvent(e);
    };
    if (!send('dragstart', from, a.from)) return {};
    send('drag', from, a.from);
    send('dragenter', dst, a.to);
    if (!send('dragover', dst, a.to)) send('drop', dst, a.to);
    send('dragend', from, a.to);
    return {};
  },

  async dispatchEvent(a, log) {
    const el = await poll(a, () => resolve(a, log) || CONT);
    const type: string = a.type;
    const init = { bubbles: true, cancelable: true, composed: true, ...(a.eventInit || {}) };
    let ev: Event;
    if (/^(click|dblclick|auxclick|contextmenu|mouse)/.test(type)) ev = new MouseEvent(type, init);
    else if (/^pointer/.test(type)) ev = new PointerEvent(type, init);
    else if (/^key/.test(type)) ev = new KeyboardEvent(type, init);
    else if (/^(focus|blur)/.test(type)) ev = new FocusEvent(type, init);
    else if (/^drag|^drop/.test(type)) ev = new DragEvent(type, init);
    else if (/^touch/.test(type) && typeof TouchEvent !== 'undefined') ev = new TouchEvent(type, init);
    else if (type === 'wheel') ev = new WheelEvent(type, init);
    else ev = new Event(type, init);
    el.dispatchEvent(ev);
    return {};
  },

  async waitForSelector(a, log) {
    const state: string = a.state || 'visible';
    log.add(`waiting for ${describe(a.selector)}${state === 'attached' ? '' : ' to be ' + state}`);
    return poll(a, () => {
      const el = resolve(a, log);
      const vis = !!el && isVisible(el);
      const done = state === 'attached' ? !!el : state === 'detached' ? !el : state === 'visible' ? vis : !vis;
      if (!done) return CONT;
      if (el && a.returnHandle) return { handle: register(el), preview: 'JSHandle@' + preview(el) };
      return {};
    });
  },

  async boundingBox(a) {
    const el = resolve(a);
    if (!el) return {};
    const r = rectOf(el);
    return r.width || r.height ? r : {};
  },

  disposeHandle(a) {
    for (const h of a.handles || [a.handle]) els.delete(+h);
    return {};
  },
  queryHandles(a) {
    const list = a.all ? queryAll(a.selector!) : [resolve(a)].filter((e): e is Element => !!e);
    return { handles: list.map(register) };
  },

  lastElement() {
    const el = (document.head || document.documentElement).lastElementChild!;
    return { handle: register(el) };
  },

  insertText(a) {
    document.execCommand('insertText', false, a.text);
    return {};
  },

  title() {
    return { value: document.title };
  },

  content() {
    let s = document.doctype ? new XMLSerializer().serializeToString(document.doctype) : '';
    if (document.documentElement) s += document.documentElement.outerHTML;
    return { value: s };
  },

  setContent(a) {
    document.open();
    document.write(a.html);
    document.close();
    listen();
    return {};
  },

  // Mouse input goes to the web process over the same connection as later commands, so it is handled
  // before them; one frame lets the page paint and run what the event scheduled for that frame.
  async raf() {
    await raf();
    return {};
  },

  keyCount() {
    return { count: keyups };
  },

  // Waits until this document has seen `until` keyups (keys queued by the webview have landed), at most
  // `timeout` ms. Keys aimed at a child frame's document cannot be seen here: then it returns at once.
  async waitKeys(a) {
    const end = performance.now() + (a.timeout || 1000);
    while (keyups < a.until && performance.now() < end) {
      const f = document.activeElement;
      if (f && (f.tagName === 'IFRAME' || f.tagName === 'FRAME')) break;
      await sleep(4);
    }
    return { count: keyups };
  },

  async expect(a, log) {
    return expect(a, log);
  },
};

// ---------------------------------------------------------------- expect

type TextValue = { string?: string; regexSource?: string; regexFlags?: string; matchSubstring?: boolean; ignoreCase?: boolean; normalizeWhiteSpace?: boolean };

function textMatches(e: TextValue, text: string): boolean {
  const norm = (s: string) => {
    if (e.normalizeWhiteSpace) s = normalize(s);
    if (e.ignoreCase) s = s.toLowerCase();
    return s;
  };
  if (e.regexSource !== undefined) {
    const flags = new Set((e.regexFlags || '').split(''));
    if (e.ignoreCase === false) flags.delete('i');
    if (e.ignoreCase === true) flags.add('i');
    return new RegExp(e.regexSource, [...flags].join('')).test(text);
  }
  const s = norm(e.string || '');
  return e.matchSubstring ? norm(text).includes(s) : norm(text) === s;
}

function classMatches(e: TextValue, list: DOMTokenList, partial: boolean): boolean {
  if (partial) {
    if (e.regexSource !== undefined) throw new Error('Partial matching does not support regular expressions. Please provide a string value.');
    return (e.string || '').split(/\s+/g).filter(Boolean).every(c => list.contains(c));
  }
  return textMatches(e, list.toString());
}

function matchSequentially<T>(expected: TextValue[], received: T[], f: (e: TextValue, r: T) => boolean): boolean {
  let m = 0;
  for (let r = 0; m < expected.length && r < received.length; r++) if (f(expected[m], received[r])) m++;
  return m === expected.length;
}

/** Parses Playwright's SerializedValue for the few shapes expect arguments use. */
function parseValue(v: any): any {
  if (v === null || typeof v !== 'object') return v;
  if ('v' in v) return ({ undefined: undefined, null: null, NaN: NaN, Infinity: Infinity, '-Infinity': -Infinity, '-0': -0 } as any)[v.v];
  if ('b' in v) return v.b;
  if ('n' in v) return v.n;
  if ('s' in v) return v.s;
  if ('a' in v) return v.a.map(parseValue);
  if ('o' in v) return Object.fromEntries(v.o.map((x: any) => [x.k, parseValue(x.v)]));
  return undefined;
}

function serialize(v: any): any {
  if (v === undefined) return { v: 'undefined' };
  if (v === null) return { v: 'null' };
  if (typeof v === 'string') return { s: v };
  if (typeof v === 'number') return Number.isFinite(v) ? { n: v } : { v: String(v) };
  if (typeof v === 'boolean') return { b: v };
  if (Array.isArray(v)) return { a: v.map(serialize), id: 1 };
  return { v: 'undefined' };
}

function deepEquals(a: any, b: any): boolean {
  if (a === b) return true;
  if (typeof a !== 'object' || typeof b !== 'object' || !a || !b) return Number.isNaN(a) && Number.isNaN(b);
  if (Array.isArray(a) !== Array.isArray(b)) return false;
  const ka = Object.keys(a);
  if (ka.length !== Object.keys(b).length) return false;
  return ka.every(k => deepEquals(a[k], b[k]));
}

type Outcome = { matches: boolean; received?: any; missing?: boolean };

function expectOnce(a: Args, log: Log): Outcome {
  const ex: string = a.expression;
  const expected: TextValue[] = a.expectedText || [];
  const isArray = ex === 'to.have.count' || ex.endsWith('.array');
  if (ex === 'to.have.title') return { received: document.title, matches: textMatches(expected[0], document.title) };
  if (ex === 'to.have.url') return { received: location.href, matches: textMatches(expected[0], location.href) };
  const all = queryAll(a.selector || ':root');
  if (isArray) {
    log.add(`  locator resolved to ${all.length} element${all.length === 1 ? '' : 's'}`);
    if (ex === 'to.have.count') return { received: all.length, matches: all.length === a.expectedNumber };
    if (ex === 'to.have.class.array' || ex === 'to.contain.class.array') {
      const received = all.map(e => e.classList.toString());
      if (all.length !== expected.length) return { received, matches: false };
      return { received, matches: matchSequentially(expected, all.map(e => e.classList), (m, r) => classMatches(m, r, ex === 'to.contain.class.array')) };
    }
    const received = all.map(e => (a.useInnerText ? (e as HTMLElement).innerText : elementText(e)));
    if (ex === 'to.have.text.array' && received.length !== expected.length) return { received, matches: false };
    return { received, matches: matchSequentially(expected, received, textMatches) };
  }
  if (all.length > 1) throw new Error(`strict mode violation: ${describe(a.selector)} resolved to ${all.length} elements`);
  const el0 = all[0];
  if (!el0) {
    const not = !!a.isNot;
    if (!not && (ex === 'to.be.hidden' || ex === 'to.be.detached')) return { matches: true };
    if (not && (ex === 'to.be.visible' || ex === 'to.be.attached' || ex === 'to.be.in.viewport')) return { matches: false };
    return { matches: not, missing: true };
  }
  log.add(`  locator resolved to ${preview(el0)}`);
  let el: Element = el0;
  const state = (m: boolean, yes: string, no: string): Outcome => ({ matches: m, received: m ? yes : no });
  switch (ex) {
    case 'to.have.attribute': return state(el.hasAttribute(a.expressionArg), 'attribute present', 'attribute not present');
    case 'to.be.checked': {
      const ev = parseValue(a.expectedValue) || {};
      const s = checkedState(followLabel(el));
      if (ev.indeterminate) return state(s === 'mixed', 'mixed', s);
      const want = ev.checked === false ? 'unchecked' : 'checked';
      return { matches: s === want, received: s };
    }
    case 'to.be.disabled': return state(isDisabled(el), 'disabled', 'enabled');
    case 'to.be.enabled': return state(!isDisabled(el), 'enabled', 'disabled');
    case 'to.be.editable': return state(isEditable(el), 'editable', 'readOnly');
    case 'to.be.readonly': return state(!isEditable(el), 'readOnly', 'editable');
    case 'to.be.empty': {
      const v = el.nodeName === 'INPUT' || el.nodeName === 'TEXTAREA' ? (el as HTMLInputElement).value : el.textContent?.trim();
      return state(!v, 'empty', 'notEmpty');
    }
    case 'to.be.focused': return state(document.activeElement === el || containsShadowFocus(el), 'focused', 'inactive');
    case 'to.be.hidden': return state(!isVisible(el), 'hidden', 'visible');
    case 'to.be.visible': return state(isVisible(el), 'visible', 'hidden');
    case 'to.be.attached': return { matches: true, received: 'attached' };
    case 'to.be.detached': return { matches: false, received: 'attached' };
    case 'to.have.property': {
      let target: any = el;
      const props = String(a.expressionArg).split('.');
      for (let i = 0; i < props.length - 1; i++) {
        if (typeof target !== 'object' || !(props[i] in target)) return { matches: false };
        target = target[props[i]];
      }
      const received = target[props[props.length - 1]];
      return { received, matches: deepEquals(received, parseValue(a.expectedValue)) };
    }
    case 'to.be.in.viewport': {
      const r = el.getBoundingClientRect();
      const iw = Math.max(0, Math.min(r.right, innerWidth) - Math.max(r.left, 0));
      const ih = Math.max(0, Math.min(r.bottom, innerHeight) - Math.max(r.top, 0));
      const ratio = r.width * r.height ? (iw * ih) / (r.width * r.height) : 0;
      return { received: `viewport ratio ${ratio}`, matches: ratio > 0 && ratio > (a.expectedNumber ?? 0) - 1e-9 };
    }
    case 'to.have.values': {
      el = followLabel(el);
      if (el.nodeName !== 'SELECT' || !(el as HTMLSelectElement).multiple) throw new Error('Not a select element with a multiple attribute');
      const received = Array.from((el as HTMLSelectElement).selectedOptions).map(o => o.value);
      if (received.length !== expected.length) return { received, matches: false };
      return { received, matches: received.every((r, i) => textMatches(expected[i], r)) };
    }
    case 'to.have.class':
    case 'to.contain.class':
      if (!expected.length) throw new Error('Expected text is not provided for ' + ex);
      return { received: el.classList.toString(), matches: classMatches(expected[0], el.classList, ex === 'to.contain.class') };
  }
  let received: string | null | undefined;
  switch (ex) {
    case 'to.have.attribute.value':
      received = el.getAttribute(a.expressionArg);
      if (received === null) return { received: null, matches: false };
      break;
    case 'to.have.css': received = getComputedStyle(el, a.pseudo ? `::${a.pseudo}` : undefined).getPropertyValue(a.expressionArg); break;
    case 'to.have.id': received = el.id; break;
    case 'to.have.text': received = a.useInnerText ? (el as HTMLElement).innerText : elementText(el); break;
    case 'to.have.accessible.name': received = accessibleName(el); break;
    case 'to.have.accessible.description': received = normalize((el.getAttribute('aria-describedby') || '').split(/\s+/).map(id => document.getElementById(id)?.textContent || '').join(' ') || el.getAttribute('aria-description') || ''); break;
    case 'to.have.role': received = getRole(el) || ''; break;
    case 'to.have.value': {
      el = followLabel(el);
      if (!['INPUT', 'TEXTAREA', 'SELECT'].includes(el.nodeName)) throw new Error('Not an input element');
      received = (el as HTMLInputElement).value;
      break;
    }
    default:
      throw new Error(`Unknown expect matcher: ${ex} (not supported by playwright-webview yet)`);
  }
  if (received !== undefined && expected.length) return { received, matches: textMatches(expected[0], received) };
  throw new Error(`Unknown expect matcher: ${ex}`);
}

function containsShadowFocus(el: Element): boolean {
  let a: Element | null = document.activeElement;
  while (a && a.shadowRoot && a.shadowRoot.activeElement) a = a.shadowRoot.activeElement;
  return a === el;
}

async function expect(a: Args, log: Log) {
  const isNot = !!a.isNot;
  log.add(`waiting for ${describe(a.selector)}`);
  let last: Outcome = { matches: isNot, missing: true };
  try {
    return await poll(a, () => {
      last = expectOnce(a, log);
      if (last.matches !== isNot) return { matches: last.matches };
      if (!last.missing && !Array.isArray(last.received)) log.add(`  unexpected value "${last.received}"`);
      return CONT;
    });
  } catch (e) {
    const timedOut = e instanceof TimeoutErr;
    const out: any = { matches: last.matches, timedOut, log: log.lines };
    if (!timedOut) out.customErrorMessage = (e as Error).message;
    else if (last.missing) out.customErrorMessage = 'element(s) not found';
    else if ('received' in last) out.received = serialize(last.received);
    return out;
  }
}

// ---------------------------------------------------------------- registration

function toError(e: unknown): ProtoErr {
  if (e instanceof TimeoutErr) return { name: 'TimeoutError', message: e.message };
  if (e instanceof SelectorError || e instanceof Error) return { name: 'Error', message: e.message };
  return { name: 'Error', message: String(e) };
}

for (const [name, fn] of Object.entries(handlers)) {
  __pwwvBridge.handle(name, async (a: Args) => {
    listen();
    const log = new Log();
    try {
      const r: any = await fn(a || {}, log);
      if (name === 'expect' && r && !r.log) r.log = log.lines;
      return r;
    } catch (e) {
      return { error: toError(e), log: log.lines };
    }
  });
}
