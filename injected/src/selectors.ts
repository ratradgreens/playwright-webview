// Playwright selector syntax: parsing and the engines locators produce.
// Ported from Playwright's selectorParser.ts and selector engines.
// Copyright (c) Microsoft Corporation, Apache-2.0. Modified by playwright-webview contributors:
// a smaller rewrite that covers the engines the locator API generates.

import { accessibleName, ariaState, getRole, isHiddenForAria } from './aria';
import { cached, elementText, isVisible, normalize, parent } from './dom';

type Part = { name: string; body: string };
type Root = Element | Document;

export class SelectorError extends Error {
  constructor(message: string) {
    super(message);
    this.name = 'Error';
  }
}

/** Splits on `>>` outside quotes and brackets. */
export function parseSelector(selector: string): Part[] {
  const parts: Part[] = [];
  let start = 0;
  let quote = '';
  let depth = 0;
  const push = (end: number) => {
    const raw = selector.slice(start, end).trim();
    if (!raw) throw new SelectorError(`Malformed selector: ${selector}`);
    const m = /^([a-zA-Z_0-9\-+:*]+)\s*=([\s\S]*)$/.exec(raw);
    if (m) parts.push({ name: m[1].toLowerCase(), body: m[2].trim() });
    else if (raw.startsWith('//') || raw.startsWith('..')) parts.push({ name: 'xpath', body: raw });
    else if (raw[0] === '"' || raw[0] === "'") parts.push({ name: 'text', body: raw });
    else parts.push({ name: 'css', body: raw });
  };
  for (let i = 0; i < selector.length; i++) {
    const c = selector[i];
    if (quote) {
      if (c === '\\') i++;
      else if (c === quote) quote = '';
    } else if (c === '"' || c === "'" || c === '`') quote = c;
    else if (c === '[' || c === '(') depth++;
    else if (c === ']' || c === ')') depth--;
    else if (!depth && c === '>' && selector[i + 1] === '>') {
      push(i);
      i++;
      start = i + 1;
    }
  }
  push(selector.length);
  return parts;
}

/** Parses a quoted string token at the start of `s`. Returns the value and the rest. */
function unquote(s: string): [string, string] {
  const q = s[0];
  let i = 1;
  let out = '';
  for (; i < s.length && s[i] !== q; i++) {
    if (s[i] === '\\' && i + 1 < s.length) {
      const n = s[++i];
      out += n === 'n' ? '\n' : n === 't' ? '\t' : n === 'r' ? '\r' : n;
    } else out += s[i];
  }
  if (i >= s.length) throw new SelectorError(`Unterminated string in selector: ${s}`);
  return [out, s.slice(i + 1)];
}

type Matcher = (text: string) => boolean;

/** A text matcher from a selector body: "x"i (substring, any case), "x"s or "x" (exact), /re/flags, or bare text. */
export function textMatcher(body: string, defaultExact = false): Matcher {
  body = body.trim();
  if (body[0] === '/') {
    const end = body.lastIndexOf('/');
    if (end > 0) {
      const re = new RegExp(body.slice(1, end), body.slice(end + 1));
      return t => {
        re.lastIndex = 0;
        return re.test(t);
      };
    }
  }
  if (body[0] === '"' || body[0] === "'") {
    const [v, rest] = unquote(body);
    const flag = rest.trim();
    const exact = flag === 's' || (flag === '' && defaultExact);
    if (flag === 'i' || (!exact && flag === '')) {
      const n = normalize(v).toLowerCase();
      return t => normalize(t).toLowerCase().includes(n);
    }
    const n = normalize(v);
    return t => normalize(t) === n;
  }
  const n = normalize(body).toLowerCase();
  return t => normalize(t).toLowerCase().includes(n);
}

/** Legacy text= semantics: quoted without a flag is exact. */
const legacyText = (body: string) => {
  const t = body.trim();
  if ((t[0] === '"' || t[0] === "'") && /["']$/.test(t)) return textMatcher(t + 's');
  return textMatcher(t);
};

type Attr = { name: string; op: string; value: unknown; flag: string };

/** Parses `role[name="x"i][checked=true]` and `[data-testid="x"s]`. */
function parseAttrs(body: string): { head: string; attrs: Attr[] } {
  const m = /^[^[]*/.exec(body)!;
  const head = m[0].trim();
  let rest = body.slice(m[0].length).trim();
  const attrs: Attr[] = [];
  while (rest.startsWith('[')) {
    rest = rest.slice(1).trim();
    const nm = /^[a-zA-Z_\-0-9:.]+/.exec(rest);
    if (!nm) throw new SelectorError(`Malformed attribute selector: ${body}`);
    const name = nm[0];
    rest = rest.slice(name.length).trim();
    let op = '';
    let value: unknown = true;
    let flag = '';
    const opm = /^[*^$|~]?=/.exec(rest);
    if (opm) {
      op = opm[0];
      rest = rest.slice(op.length).trim();
      if (rest[0] === '"' || rest[0] === "'") {
        const [v, r] = unquote(rest);
        value = v;
        rest = r;
        const f = /^\s*([is])/.exec(rest);
        if (f) {
          flag = f[1];
          rest = rest.slice(f[0].length);
        }
      } else if (rest[0] === '/') {
        let i = 1;
        while (i < rest.length && rest[i] !== '/') i += rest[i] === '\\' ? 2 : 1;
        const fl = /^[a-z]*/.exec(rest.slice(i + 1))![0];
        value = new RegExp(rest.slice(1, i), fl);
        rest = rest.slice(i + 1 + fl.length);
      } else {
        const v = /^[^\]\s]+/.exec(rest)![0];
        rest = rest.slice(v.length);
        value = v === 'true' ? true : v === 'false' ? false : isNaN(+v) ? v : +v;
      }
    }
    rest = rest.trim();
    if (rest[0] !== ']') throw new SelectorError(`Malformed attribute selector: ${body}`);
    rest = rest.slice(1).trim();
    attrs.push({ name, op, value, flag });
  }
  if (rest) throw new SelectorError(`Malformed selector: ${body}`);
  return { head, attrs };
}

function attrMatches(a: Attr, actual: string | null): boolean {
  if (actual === null) return false;
  if (a.value instanceof RegExp) {
    a.value.lastIndex = 0;
    return a.value.test(actual);
  }
  const v = String(a.value);
  if (a.flag === 's') return actual === v;
  return normalize(actual).toLowerCase().includes(normalize(v).toLowerCase());
}

// ---------------------------------------------------------------- traversal

function* allElements(root: Root): Generator<Element> {
  const walk = function* (node: Element | Document | ShadowRoot): Generator<Element> {
    for (let c = node.firstElementChild; c; c = c.nextElementSibling) {
      yield c;
      if (c.shadowRoot) yield* walk(c.shadowRoot);
      yield* walk(c);
    }
  };
  if (root.nodeType === 1 && (root as Element).shadowRoot) yield* walk((root as Element).shadowRoot!);
  yield* walk(root);
}

function cssAll(root: Root, css: string): Element[] {
  const out: Element[] = [];
  const visit = (n: Element | Document | ShadowRoot) => {
    out.push(...Array.from(n.querySelectorAll(css)));
    for (const e of Array.from(n.querySelectorAll('*'))) if (e.shadowRoot) visit(e.shadowRoot);
  };
  try {
    visit(root);
    if (root.nodeType === 1 && (root as Element).shadowRoot) visit((root as Element).shadowRoot!);
  } catch {
    throw new SelectorError(`Unexpected token in selector "${css}"`);
  }
  return out;
}

function sortUnique(els: Iterable<Element>): Element[] {
  const arr = Array.from(new Set(els));
  return arr.sort((a, b) => (a === b ? 0 : a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING ? -1 : 1));
}

// ---------------------------------------------------------------- engines

function textEngine(root: Root, m: Matcher): Element[] {
  const out: Element[] = [];
  const matches = (e: Element) => {
    if (e.nodeName === 'INPUT' && ['submit', 'button'].includes((e as HTMLInputElement).type)) return m((e as HTMLInputElement).value);
    return m(elementText(e));
  };
  for (const e of allElements(root)) {
    if (['SCRIPT', 'STYLE', 'NOSCRIPT', 'HEAD', 'TEMPLATE'].includes(e.nodeName)) continue;
    if (!matches(e)) continue;
    let childMatches = false;
    for (let c = (e.shadowRoot || e).firstElementChild; c && !childMatches; c = c.nextElementSibling) childMatches = matches(c);
    if (!childMatches) out.push(e);
  }
  return out;
}

function roleEngine(root: Root, body: string): Element[] {
  const { head: role, attrs } = parseAttrs(body);
  let includeHidden = false;
  for (const a of attrs) if (a.name === 'include-hidden') includeHidden = a.value === true || a.value === 'true';
  const out: Element[] = [];
  for (const e of allElements(root)) {
    if (getRole(e) !== role) continue;
    if (!includeHidden && isHiddenForAria(e)) continue;
    let ok = true;
    for (const a of attrs) {
      if (a.name === 'include-hidden') continue;
      if (a.name === 'name') {
        const n = accessibleName(e, includeHidden);
        if (a.value instanceof RegExp) {
          a.value.lastIndex = 0;
          ok = a.value.test(n);
        } else if (a.flag === 's') ok = n === normalize(String(a.value));
        else ok = n.toLowerCase().includes(normalize(String(a.value)).toLowerCase());
      } else {
        const st = ariaState(e, a.name);
        ok = st === a.value || (a.value === true && st === true);
      }
      if (!ok) break;
    }
    if (ok) out.push(e);
  }
  return out;
}

function attrEngine(root: Root, body: string): Element[] {
  const { attrs } = parseAttrs(body);
  return Array.from(allElements(root)).filter(e => attrs.every(a => attrMatches(a, e.getAttribute(a.name))));
}

function labels(e: Element): string[] {
  const out: string[] = [];
  const al = e.getAttribute('aria-label');
  if (al) out.push(al);
  const ids = (e.getAttribute('aria-labelledby') || '').split(/\s+/).filter(Boolean);
  for (const id of ids) {
    const r = document.getElementById(id);
    if (r) out.push(elementText(r));
  }
  for (const l of Array.from((e as HTMLInputElement).labels || [])) out.push(elementText(l));
  return out;
}

function labelEngine(root: Root, m: Matcher): Element[] {
  return Array.from(allElements(root)).filter(e => labels(e).some(m));
}

function xpathEngine(root: Root, body: string): Element[] {
  if (body.startsWith('/') && root.nodeType !== 9) body = '.' + body;
  const out: Element[] = [];
  const doc = root.nodeType === 9 ? (root as Document) : (root as Element).ownerDocument;
  const r = doc.evaluate(body, root, null, XPathResult.ORDERED_NODE_SNAPSHOT_TYPE, null);
  for (let i = 0; i < r.snapshotLength; i++) {
    const n = r.snapshotItem(i);
    if (n && n.nodeType === 1) out.push(n as Element);
  }
  return out;
}

const nested = (body: string): string => {
  const t = body.trim();
  return t[0] === '"' ? JSON.parse(t) : t;
};

/** Runs a selector from the document, or relative to `scope`. */
export function queryAll(selector: string, scope: Root = document): Element[] {
  return cached(() => run(parseSelector(selector), [scope]));
}

function run(parts: Part[], roots: Root[]): Element[] {
  let set: Root[] = roots;
  for (const p of parts) {
    const els: Element[] = set.filter((r): r is Element => r.nodeType === 1);
    const scopeEls = () => (els.length ? els : set.map(r => (r.nodeType === 9 ? (r as Document).documentElement : (r as Element))));
    switch (p.name) {
      case 'nth': {
        const all = scopeEls();
        const i = +p.body;
        const e = i < 0 ? all[all.length + i] : all[i];
        set = e ? [e] : [];
        continue;
      }
      case 'visible':
        set = scopeEls().filter(e => isVisible(e) === (p.body.trim() === 'true'));
        continue;
      case 'internal:has':
        set = scopeEls().filter(e => run(parseSelector(nested(p.body)), [e]).length > 0);
        continue;
      case 'internal:has-not':
        set = scopeEls().filter(e => run(parseSelector(nested(p.body)), [e]).length === 0);
        continue;
      case 'internal:has-text': {
        const m = textMatcher(p.body);
        set = scopeEls().filter(e => m(elementText(e)));
        continue;
      }
      case 'internal:has-not-text': {
        const m = textMatcher(p.body);
        set = scopeEls().filter(e => !m(elementText(e)));
        continue;
      }
      case 'internal:and': {
        const other = new Set(run(parseSelector(nested(p.body)), [document]));
        set = scopeEls().filter(e => other.has(e));
        continue;
      }
      case 'internal:or': {
        set = sortUnique([...els, ...run(parseSelector(nested(p.body)), [document])]);
        continue;
      }
      case 'internal:chain':
        set = run(parseSelector(nested(p.body)), set);
        continue;
      case 'internal:describe':
        continue;
      case 'internal:control':
        if (p.body === 'enter-frame') throw new SelectorError('Frames are not supported by playwright-webview yet');
        continue;
    }
    const next: Element[] = [];
    for (const r of set) {
      switch (p.name) {
        case 'css': next.push(...cssAll(r, p.body)); break;
        case 'xpath': next.push(...xpathEngine(r, p.body)); break;
        case 'text': next.push(...textEngine(r, legacyText(p.body))); break;
        case 'internal:text': next.push(...textEngine(r, textMatcher(p.body))); break;
        case 'internal:role': next.push(...roleEngine(r, p.body)); break;
        case 'internal:attr': case 'internal:testid': next.push(...attrEngine(r, p.body)); break;
        case 'internal:label': next.push(...labelEngine(r, textMatcher(p.body))); break;
        case 'id': case 'data-testid': case 'data-test-id': case 'data-test':
          next.push(...attrEngine(r, `[${p.name}=${JSON.stringify(nested(p.body))}s]`));
          break;
        default:
          throw new SelectorError(`Unknown engine "${p.name}" while parsing selector ${parts.map(x => x.name + '=' + x.body).join(' >> ')}`);
      }
    }
    set = sortUnique(next);
  }
  return set.filter((r): r is Element => r.nodeType === 1);
}

export { parent };
