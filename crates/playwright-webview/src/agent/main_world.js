// Main-world evaluation helper. Value format ported from Playwright's utilityScriptSerializers.
// Copyright (c) Microsoft Corporation, Apache-2.0. Modified by playwright-webview contributors.
(() => {
  if (globalThis.__pwwvMain) return;
  const handles = new Map();
  const elements = new Map();
  let nextId = 1;
  // Element handles are shared with the isolated world through synchronous DOM events. UIEvent.detail
  // is a native integer, so every world reads it; CustomEvent.detail reads as null across worlds.
  // document.open() (setContent) erases the window's listeners too, so callers run listen() before
  // each use. The same function reference makes repeated calls no-ops.
  const onShare = e => void elements.set(+e.detail, e.composedPath()[0]);
  const listen = () => addEventListener('__pwwv_el_main', onShare, true);
  listen();
  // A new id per handle, as in the isolated world.
  const shareElement = el => {
    const id = 1000000 + nextId++;
    elements.set(id, el);
    el.dispatchEvent(new UIEvent('__pwwv_el_iso', { detail: id, composed: true, bubbles: true }));
    return id;
  };
  const isErr = v => v instanceof Error || (v && Object.prototype.toString.call(v) === '[object Error]');

  function parse(v, refs, args) {
    if (v === null || typeof v !== 'object') return v;
    if ('ref' in v) return refs.get(v.ref);
    if ('v' in v) return { undefined: undefined, null: null, NaN: NaN, Infinity: Infinity, '-Infinity': -Infinity, '-0': -0 }[v.v];
    if ('b' in v) return v.b;
    if ('n' in v) return v.n;
    if ('s' in v) return v.s;
    if ('d' in v) return new Date(v.d);
    if ('u' in v) return new URL(v.u);
    if ('bi' in v) return BigInt(v.bi);
    if ('r' in v) return new RegExp(v.r.p, v.r.f);
    if ('e' in v) { const e = new Error(v.e.m); e.name = v.e.n; e.stack = v.e.s; return e; }
    if ('ta' in v) {
      const bin = atob(v.ta.b), u8 = new Uint8Array(bin.length);
      for (let i = 0; i < bin.length; i++) u8[i] = bin.charCodeAt(i);
      return new globalThis[v.ta.k](u8.buffer);
    }
    if ('a' in v) { const a = []; refs.set(v.id, a); for (const x of v.a) a.push(parse(x, refs, args)); return a; }
    if ('o' in v) { const o = {}; refs.set(v.id, o); for (const { k, v: x } of v.o) o[k] = parse(x, refs, args); return o; }
    if ('h' in v) return args[v.h];
    return undefined;
  }

  function ser(value, seen, ctr) {
    if (value === undefined) return { v: 'undefined' };
    if (value === null) return { v: 'null' };
    switch (typeof value) {
      case 'boolean': return { b: value };
      case 'string': return { s: value };
      case 'bigint': return { bi: value.toString() };
      case 'symbol': case 'function': return { v: 'undefined' };
      case 'number':
        if (Object.is(value, -0)) return { v: '-0' };
        if (Number.isNaN(value)) return { v: 'NaN' };
        if (value === Infinity) return { v: 'Infinity' };
        if (value === -Infinity) return { v: '-Infinity' };
        return { n: value };
    }
    if (seen.has(value)) return { ref: seen.get(value) };
    if (isErr(value)) return { e: { n: value.name, m: value.message, s: value.stack || '' } };
    if (value instanceof Date) return { d: value.toJSON() };
    if (value instanceof URL) return { u: value.toJSON() };
    if (value instanceof RegExp) return { r: { p: value.source, f: value.flags } };
    if (ArrayBuffer.isView(value) && !(value instanceof DataView)) {
      const u8 = new Uint8Array(value.buffer, value.byteOffset, value.byteLength);
      let s = ''; for (let i = 0; i < u8.length; i++) s += String.fromCharCode(u8[i]);
      return { ta: { b: btoa(s), k: value.constructor.name } };
    }
    if (typeof Node !== 'undefined' && value instanceof Node) return { v: 'undefined' };
    if (typeof Window !== 'undefined' && value instanceof Window) return { v: 'undefined' };
    const id = ++ctr.n;
    seen.set(value, id);
    if (Array.isArray(value)) return { a: value.map(x => ser(x, seen, ctr)), id };
    const o = [];
    for (const k of Object.keys(value)) {
      let x;
      try { x = value[k]; } catch { continue; }
      if (k === 'toJSON' && typeof x === 'function') continue;
      o.push({ k, v: ser(x, seen, ctr) });
    }
    if (!o.length && value.toJSON) { try { return ser(value.toJSON(), seen, ctr); } catch {} }
    return { o, id };
  }

  function preview(v) {
    if (v instanceof Element) {
      let s = '<' + v.localName;
      for (const a of Array.from(v.attributes).slice(0, 4)) s += ' ' + a.name + (a.value ? '="' + a.value.slice(0, 40) + '"' : '');
      return 'JSHandle@' + s + '>';
    }
    if (v instanceof Node) return 'JSHandle@node';
    if (v === undefined || v === null || typeof v !== 'object' && typeof v !== 'function') return String(v);
    if (Array.isArray(v)) return 'Array(' + v.length + ')';
    if (typeof v === 'function') return 'JSHandle@function';
    return 'JSHandle@object';
  }

  globalThis.__pwwvMain = {
    async run(fn, value, ids, self, byValue) {
      listen();
      try {
        const args = ids.map(r => (r.e !== undefined ? elements.get(+r.e) : handles.get(+r.m)));
        const a = parse(value, new Map(), args);
        const r = await fn([a]);
        if (byValue) return JSON.stringify(ser(r, new Map(), { n: 0 }));
        const h = nextId++;
        handles.set(h, r);
        const out = { h, preview: preview(r), value: ser(typeof r === 'object' && r !== null ? null : r, new Map(), { n: 0 }) };
        if (r instanceof Node) { out.element = true; out.eid = shareElement(r); }
        else if (r && typeof r === 'object') out.value = { o: [] };
        return JSON.stringify(out);
      } catch (e) {
        return JSON.stringify({ error: isErr(e) ? { name: e.name, message: e.message, stack: e.stack || '' } : { name: 'Error', message: String(e), stack: '' } });
      }
    },
    dispose(r) { if (r.e !== undefined) elements.delete(+r.e); else handles.delete(+r.m); },
    shareElement,
    listen,
  };
})();
