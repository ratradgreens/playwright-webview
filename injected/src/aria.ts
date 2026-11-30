// ARIA roles and accessible names, a compact subset of Playwright's roleUtils.ts (which follows
// the WAI-ARIA and accname specs). Copyright (c) Microsoft Corporation, Apache-2.0.
// Modified by playwright-webview contributors: reduced to the cases getByRole needs.

import { elementText, normalize, parent, style } from './dom';

const INPUT_ROLES: Record<string, string> = {
  button: 'button', image: 'button', reset: 'button', submit: 'button', checkbox: 'checkbox', radio: 'radio',
  range: 'slider', number: 'spinbutton', search: 'searchbox', email: 'textbox', tel: 'textbox', text: 'textbox',
  url: 'textbox', password: '', color: '', date: '', 'datetime-local': '', month: '', time: '', week: '', file: '', hidden: '',
};

const TAG_ROLES: Record<string, string> = {
  ARTICLE: 'article', ASIDE: 'complementary', BLOCKQUOTE: 'blockquote', BUTTON: 'button', CAPTION: 'caption',
  CODE: 'code', DD: 'definition', DEL: 'deletion', DETAILS: 'group', DIALOG: 'dialog', DFN: 'term', DT: 'term',
  EM: 'emphasis', FIELDSET: 'group', FIGURE: 'figure', H1: 'heading', H2: 'heading', H3: 'heading', H4: 'heading',
  H5: 'heading', H6: 'heading', HR: 'separator', HTML: 'document', INS: 'insertion', LI: 'listitem', MAIN: 'main',
  MARK: 'mark', MATH: 'math', MENU: 'list', METER: 'meter', NAV: 'navigation', OL: 'list', OPTGROUP: 'group',
  OPTION: 'option', OUTPUT: 'status', P: 'paragraph', PROGRESS: 'progressbar', SEARCH: 'search', STRONG: 'strong',
  SUB: 'subscript', SUP: 'superscript', SVG: 'img', TABLE: 'table', TBODY: 'rowgroup', TD: 'cell', TEXTAREA: 'textbox',
  TFOOT: 'rowgroup', TH: 'columnheader', THEAD: 'rowgroup', TIME: 'time', TR: 'row', UL: 'list',
};

const NAME_FROM_CONTENT = new Set(['button', 'cell', 'checkbox', 'columnheader', 'gridcell', 'heading', 'link',
  'menuitem', 'menuitemcheckbox', 'menuitemradio', 'option', 'radio', 'row', 'rowheader', 'switch', 'tab', 'tooltip',
  'treeitem', 'caption', 'code', 'deletion', 'emphasis', 'insertion', 'mark', 'strong', 'subscript', 'superscript', 'term', 'time']);

const LANDMARK_SCOPES = 'article, aside, main, nav, section, [role=article], [role=complementary], [role=main], [role=navigation], [role=region]';

function implicitRole(el: Element): string | null {
  const tag = el.nodeName.toUpperCase();
  switch (tag) {
    case 'A': case 'AREA': return el.hasAttribute('href') ? 'link' : null;
    case 'IMG': return el.getAttribute('alt') === '' && !el.getAttribute('title') ? 'presentation' : 'img';
    case 'INPUT': {
      const i = el as HTMLInputElement;
      const t = (i.getAttribute('type') || 'text').toLowerCase();
      if (i.hasAttribute('list') && ['text', 'search', 'tel', 'url', 'email'].includes(t)) return 'combobox';
      const r = INPUT_ROLES[t];
      return r === undefined ? 'textbox' : r || null;
    }
    case 'SELECT': {
      const s = el as HTMLSelectElement;
      return s.multiple || s.size > 1 ? 'listbox' : 'combobox';
    }
    case 'SECTION': return hasExplicitName(el) ? 'region' : null;
    case 'FORM': return hasExplicitName(el) ? 'form' : null;
    case 'HEADER': return el.closest(LANDMARK_SCOPES) ? null : 'banner';
    case 'FOOTER': return el.closest(LANDMARK_SCOPES) ? null : 'contentinfo';
    case 'TH': return el.getAttribute('scope') === 'row' ? 'rowheader' : 'columnheader';
  }
  return TAG_ROLES[tag] || null;
}

const hasExplicitName = (el: Element) => !!(el.getAttribute('aria-label') || el.getAttribute('aria-labelledby') || el.getAttribute('title'));

export function getRole(el: Element): string | null {
  const explicit = (el.getAttribute('role') || '').trim().split(/\s+/)[0];
  if (explicit && explicit !== 'none' && explicit !== 'presentation') return explicit;
  if (explicit === 'none' || explicit === 'presentation') return null;
  return implicitRole(el);
}

export function isHiddenForAria(el: Element): boolean {
  for (let e: Element | null = el; e; e = parent(e)) {
    if (e.getAttribute('aria-hidden') === 'true') return true;
    if (e.nodeName === 'SLOT') continue;
    const s = style(e);
    if (s && s.display === 'none') return true;
    if (e === el && s && (s.visibility === 'hidden' || s.visibility === 'collapse')) return true;
    if (e.hasAttribute('inert')) return true;
  }
  return false;
}

function byIds(el: Element, attr: string): Element[] {
  const ids = (el.getAttribute(attr) || '').split(/\s+/).filter(Boolean);
  const root = el.getRootNode() as Document | ShadowRoot;
  return ids.map(id => root.getElementById?.(id) || document.getElementById(id)).filter(Boolean) as Element[];
}

/** Accessible name per the accname algorithm, simplified. */
export function accessibleName(el: Element, includeHidden = false): string {
  return normalize(nameOf(el, { includeHidden, visited: new Set(), labelledBy: false, embedded: false, recursing: false }));
}

type Opts = { includeHidden: boolean; visited: Set<Element>; labelledBy: boolean; embedded: boolean; recursing: boolean };

function nameOf(el: Element, o: Opts): string {
  if (o.visited.has(el)) return '';
  o.visited.add(el);
  if (!o.includeHidden && !o.labelledBy && o.recursing && isHiddenForAria(el)) return '';
  if (!o.labelledBy) {
    const refs = byIds(el, 'aria-labelledby');
    if (refs.length) return refs.map(r => nameOf(r, { ...o, labelledBy: true, recursing: true, visited: new Set() })).join(' ');
  }
  const role = getRole(el);
  const tag = el.nodeName;
  if (o.recursing && (role === 'textbox' || role === 'searchbox') && tag !== 'BUTTON') {
    return (el as HTMLInputElement).value ?? el.textContent ?? '';
  }
  if (o.recursing && role === 'combobox' && tag === 'SELECT') {
    return Array.from((el as HTMLSelectElement).selectedOptions).map(x => x.label).join(' ');
  }
  const label = (el.getAttribute('aria-label') || '').trim();
  if (label) return label;
  if (tag === 'INPUT') {
    const i = el as HTMLInputElement;
    const t = i.type;
    if (['button', 'submit', 'reset'].includes(t)) return i.value || (t === 'submit' ? 'Submit' : t === 'reset' ? 'Reset' : '') || i.title;
    if (t === 'image') return i.alt || i.title || 'Submit';
  }
  if (['INPUT', 'TEXTAREA', 'SELECT', 'METER', 'OUTPUT', 'PROGRESS', 'BUTTON'].includes(tag) && !o.recursing) {
    const labels = Array.from((el as HTMLInputElement).labels || []);
    if (labels.length) return labels.map(l => nameOf(l, { ...o, recursing: true, embedded: true, visited: new Set([el]) })).join(' ');
    if (tag !== 'BUTTON') return el.getAttribute('title') || el.getAttribute('placeholder') || '';
  }
  if (tag === 'IMG' || tag === 'AREA') {
    const alt = el.getAttribute('alt');
    if (alt) return alt;
  }
  if (tag === 'FIELDSET') {
    const lg = el.querySelector(':scope > legend');
    if (lg) return nameOf(lg, { ...o, recursing: true });
  }
  if (tag === 'TABLE') {
    const c = el.querySelector(':scope > caption');
    if (c) return nameOf(c, { ...o, recursing: true });
  }
  if (tag === 'FIGURE') {
    const c = el.querySelector(':scope > figcaption');
    if (c) return nameOf(c, { ...o, recursing: true });
  }
  if (tag === 'svg' || tag === 'SVG') {
    const t = el.querySelector(':scope > title');
    if (t) return t.textContent || '';
  }
  if ((role && NAME_FROM_CONTENT.has(role)) || o.labelledBy || o.recursing || tag === 'LABEL' || tag === 'LEGEND' || tag === 'CAPTION' || tag === 'FIGCAPTION') {
    let s = '';
    const root = el.shadowRoot || el;
    const kids = el.nodeName === 'SLOT' ? (el as HTMLSlotElement).assignedNodes() : Array.from(root.childNodes);
    for (const c of kids) {
      if (c.nodeType === 3) s += c.nodeValue;
      else if (c.nodeType === 1) {
        const ce = c as Element;
        const d = style(ce)?.display || 'inline';
        const block = d !== 'inline' && d !== 'contents';
        const t = nameOf(ce, { ...o, recursing: true, labelledBy: false });
        s += block ? ' ' + t + ' ' : t;
      }
    }
    if (s.trim()) return s;
  }
  return el.getAttribute('title') || '';
}

export function ariaState(el: Element, attr: string): boolean | number | 'mixed' | undefined {
  switch (attr) {
    case 'checked': {
      const tag = el.nodeName;
      if (tag === 'INPUT' && ['checkbox', 'radio'].includes((el as HTMLInputElement).type)) {
        const i = el as HTMLInputElement;
        return i.indeterminate ? 'mixed' : i.checked;
      }
      const a = el.getAttribute('aria-checked');
      return a === 'mixed' ? 'mixed' : a === 'true';
    }
    case 'pressed': {
      const a = el.getAttribute('aria-pressed');
      return a === 'mixed' ? 'mixed' : a === 'true';
    }
    case 'expanded': {
      const a = el.getAttribute('aria-expanded');
      return a === null ? undefined : a === 'true';
    }
    case 'selected': {
      if (el.nodeName === 'OPTION') return (el as HTMLOptionElement).selected;
      return el.getAttribute('aria-selected') === 'true';
    }
    case 'disabled': {
      if ((el as HTMLInputElement).disabled) return true;
      for (let e: Element | null = el; e; e = parent(e)) if (e.getAttribute('aria-disabled') === 'true') return true;
      return false;
    }
    case 'level': {
      const m = /^H([1-6])$/.exec(el.nodeName);
      if (m) return +m[1];
      const a = el.getAttribute('aria-level');
      return a ? +a : undefined;
    }
  }
  return undefined;
}

export { elementText };
