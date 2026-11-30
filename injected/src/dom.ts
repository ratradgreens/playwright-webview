// DOM helpers: text, visibility and element state.
// Behaviour ported from Playwright's injected script (domUtils.ts, selectorUtils.ts).
// Copyright (c) Microsoft Corporation, Apache-2.0. Modified by playwright-webview contributors.

export const normalize = (s: string) => s.replace(/[​­]/g, '').trim().replace(/\s+/g, ' ');

const SKIP = new Set(['SCRIPT', 'STYLE', 'NOSCRIPT', 'TEMPLATE', 'HEAD']);

let textCache = new Map<Node, string>();
let cacheDepth = 0;

/** Runs `f` with text caching on; caches are dropped afterwards because the DOM changes between polls. */
export function cached<T>(f: () => T): T {
  if (cacheDepth++ === 0) textCache = new Map();
  try {
    return f();
  } finally {
    if (--cacheDepth === 0) textCache = new Map();
  }
}

/** Full text of an element, including open shadow roots, skipping scripts and styles. */
export function elementText(el: Node): string {
  const hit = textCache.get(el);
  if (hit !== undefined) return hit;
  let s = '';
  if (el.nodeType === 1 && SKIP.has((el as Element).nodeName)) return '';
  const root = (el as Element).shadowRoot;
  for (let c = (root || el).firstChild; c; c = c.nextSibling) {
    if (c.nodeType === 3) s += c.nodeValue;
    else if (c.nodeType === 1) s += elementText(c);
  }
  if (cacheDepth) textCache.set(el, s);
  return s;
}

export function style(el: Element): CSSStyleDeclaration | undefined {
  return el.ownerDocument.defaultView?.getComputedStyle(el);
}

export function parent(el: Element): Element | null {
  if (el.parentElement) return el.parentElement;
  const p = el.parentNode;
  return p && p.nodeType === 11 && (p as ShadowRoot).host ? (p as ShadowRoot).host : null;
}

/** Playwright's definition: non-empty box and not visibility:hidden. display:contents uses its children. */
export function isVisible(el: Element): boolean {
  const s = style(el);
  if (!s) return true;
  if (s.display === 'contents') {
    for (let c = el.firstChild; c; c = c.nextSibling) {
      if (c.nodeType === 1 && isVisible(c as Element)) return true;
      if (c.nodeType === 3 && c.nodeValue?.trim()) {
        const r = document.createRange();
        r.selectNodeContents(c);
        const b = r.getBoundingClientRect();
        if (b.width > 0 && b.height > 0) return true;
      }
    }
    return false;
  }
  if (typeof (el as any).checkVisibility === 'function' && !(el as any).checkVisibility()) return false;
  if (s.visibility !== 'visible') return false;
  const r = el.getBoundingClientRect();
  return r.width > 0 && r.height > 0;
}

const DISABLABLE = new Set(['BUTTON', 'INPUT', 'SELECT', 'TEXTAREA', 'OPTION', 'OPTGROUP', 'FIELDSET']);

export function isDisabled(el: Element): boolean {
  if (DISABLABLE.has(el.nodeName) && (el as HTMLInputElement).disabled) return true;
  if (DISABLABLE.has(el.nodeName) && el.closest('fieldset[disabled]')) {
    const fs = el.closest('fieldset[disabled]')!;
    const legend = fs.querySelector(':scope > legend');
    if (!legend || !legend.contains(el)) return true;
  }
  for (let e: Element | null = el; e; e = parent(e)) {
    const a = e.getAttribute('aria-disabled');
    if (a === 'true') return true;
    if (a === 'false') return false;
  }
  return false;
}

export function isEditable(el: Element): boolean {
  if (isDisabled(el)) return false;
  if (el.nodeName === 'INPUT' || el.nodeName === 'TEXTAREA') return !(el as HTMLInputElement).readOnly;
  if (el.nodeName === 'SELECT') return true;
  if ((el as HTMLElement).isContentEditable) return true;
  const ro = el.getAttribute('aria-readonly');
  if (ro === 'true') return false;
  const role = el.getAttribute('role');
  if (role && ['textbox', 'searchbox', 'combobox', 'spinbutton', 'checkbox', 'radio', 'slider', 'switch', 'gridcell'].includes(role)) return true;
  throw new Error('Element is not an <input>, <textarea>, <select> or [contenteditable] and does not have a role allowing [aria-readonly]');
}

/** 'checked' | 'unchecked' | 'mixed', or an error for non-checkable elements. */
export function checkedState(el: Element): 'checked' | 'unchecked' | 'mixed' {
  if (el.nodeName === 'INPUT' && ['checkbox', 'radio'].includes((el as HTMLInputElement).type)) {
    const i = el as HTMLInputElement;
    return i.indeterminate && i.type === 'checkbox' ? 'mixed' : i.checked ? 'checked' : 'unchecked';
  }
  const role = el.getAttribute('role');
  if (role && ['checkbox', 'radio', 'switch', 'menuitemcheckbox', 'menuitemradio', 'option', 'treeitem'].includes(role)) {
    const a = el.getAttribute('aria-checked');
    return a === 'true' ? 'checked' : a === 'mixed' ? 'mixed' : 'unchecked';
  }
  throw new Error('Not a checkbox or radio button');
}

/** Follows a <label> to its control, as Playwright's retarget('follow-label') does. */
export function followLabel(el: Element): Element {
  if (!el.matches('input, textarea, select, [contenteditable], [role=checkbox], [role=radio]')) {
    const label = el.closest('label') as HTMLLabelElement | null;
    if (label && label.control) return label.control;
  }
  return el;
}

export function preview(el: Element): string {
  const attrs = Array.from(el.attributes)
    .filter(a => a.name !== 'style')
    .slice(0, 4)
    .map(a => ' ' + a.name + (a.value ? `="${a.value.length > 50 ? a.value.slice(0, 49) + '…' : a.value}"` : ''))
    .join('');
  const text = normalize(elementText(el));
  const inner = text.length > 50 ? text.slice(0, 49) + '…' : text;
  return `<${el.localName}${attrs}>${inner}</${el.localName}>`;
}

/** Deep elementFromPoint through open shadow roots. */
export function hitTarget(x: number, y: number): Element | null {
  let root: Document | ShadowRoot = document;
  let el: Element | null = null;
  for (;;) {
    const e: Element | null = root.elementFromPoint(x, y);
    if (!e || e === el) return el;
    el = e;
    if (!e.shadowRoot) return el;
    root = e.shadowRoot;
  }
}

export function containsComposed(a: Element, b: Element): boolean {
  for (let e: Element | null = b; e; e = parent(e)) if (e === a) return true;
  return false;
}
