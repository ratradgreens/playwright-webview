#!/usr/bin/env node
// Generates crates/playwright-webview-protocol/src/generated.rs from third_party/playwright/spec/*.yml.
// Run through scripts/gen-protocol.sh. The output is committed; nothing parses YAML at build time.
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { parse } from 'yaml';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const specDir = path.join(root, 'third_party/playwright/spec');
const version = fs.readFileSync(path.join(root, 'third_party/playwright/VERSION'), 'utf8').trim();
const out = path.join(root, 'crates/playwright-webview-protocol/src/generated.rs');

const defs = {};
for (const f of fs.readdirSync(specDir).filter(f => f.endsWith('.yml')).sort())
  Object.assign(defs, parse(fs.readFileSync(path.join(specDir, f), 'utf8')) || {});

// Interfaces whose commands, events and initializers get typed Rust structs.
const INTERFACES = ['Root', 'Playwright', 'BrowserType', 'Browser', 'BrowserContext', 'Page', 'Frame',
  'JSHandle', 'ElementHandle', 'Request', 'Response', 'Route', 'Dialog', 'Tracing', 'APIRequestContext',
  'Debugger', 'Artifact', 'BindingCall', 'Android', 'Electron', 'Worker'];
// Recursive or very open types stay as serde_json::Value.
const OPAQUE = new Set(['SerializedValue', 'SerializedArgument', 'SerializedError', 'AXNode']);
const RUST_KW = new Set(['type', 'ref', 'self', 'match', 'loop', 'move', 'async', 'await', 'fn', 'mod', 'use',
  'impl', 'enum', 'struct', 'where', 'in', 'as', 'box', 'final', 'override']);

const snake = s => s.replace(/([a-z0-9])([A-Z])/g, '$1_$2').replace(/[-.]/g, '_').toLowerCase();
const pascal = s => s.replace(/(^|[_\-.])(\w)/g, (_, __, c) => c.toUpperCase());
const isOptional = t => (typeof t === 'string' ? t : (t.type || '')).endsWith('?');

const structs = new Map(); // name -> { fields, de, ser }

function rustType(t, ctxName, dir) {
  if (typeof t === 'string') {
    const base = t.replace(/\?$/, '');
    switch (base) {
      case 'string': case 'binary': return 'String';
      case 'boolean': return 'bool';
      case 'int': return 'i64';
      case 'float': return 'f64';
      case 'json': case 'undefined': return 'serde_json::Value';
    }
    if (OPAQUE.has(base)) return 'serde_json::Value';
    const d = defs[base];
    if (!d) return 'serde_json::Value';
    const dt = (d.type || '').replace(/\?$/, '');
    if (dt === 'interface') return 'Channel';
    if (dt === 'enum') return 'String';
    if (dt === 'object' || dt === 'mixin') { defineStruct(base, d.properties || {}, dir); return base; }
    return 'serde_json::Value';
  }
  const base = (t.type || '').replace(/\?$/, '');
  if (base === 'enum') return 'String';
  if (base === 'array') return 'Vec<' + rustType(t.items, ctxName + 'Item', dir) + '>';
  if (base === 'object') { defineStruct(ctxName, t.properties || {}, dir); return ctxName; }
  if (base === 'string') return 'String';
  return 'serde_json::Value';
}

function expandProps(props) {
  const res = [];
  for (const [k, v] of Object.entries(props || {})) {
    if (k.startsWith('$mixin')) {
      for (const n of (Array.isArray(v) ? v : [v])) res.push(...expandProps(defs[n].properties));
      continue;
    }
    res.push([k, v]);
  }
  return res;
}

function defineStruct(name, props, dir) {
  if (structs.has(name)) { structs.get(name)[dir] = true; return; }
  const s = { fields: [], de: dir === 'de', ser: dir === 'ser' };
  structs.set(name, s);
  for (const [k, v] of expandProps(props)) {
    const opt = isOptional(v);
    const ty = rustType(v, name + pascal(k), dir);
    const n = snake(k);
    s.fields.push({ wire: k, name: RUST_KW.has(n) ? 'r#' + n : n, ty: opt ? `Option<${ty}>` : ty, opt });
  }
}

// Second pass so nested structs referenced from both params and results get both derives.
function markNested(name, dir, seen = new Set()) {
  if (seen.has(name)) return; seen.add(name);
  const s = structs.get(name); if (!s) return; s[dir] = true;
  for (const f of s.fields) for (const m of f.ty.matchAll(/\b([A-Z][A-Za-z0-9]+)\b/g)) if (structs.has(m[1])) markNested(m[1], dir, seen);
}

const tables = [];
for (const iname of INTERFACES) {
  const d = defs[iname];
  if (!d) throw new Error('missing interface ' + iname);
  tables.push({ iname, commands: Object.keys(d.commands || {}), events: Object.keys(d.events || {}), ext: d.extends || null });
  if (d.initializer) defineStruct(iname + 'Initializer', d.initializer, 'ser');
  for (const [c, cd] of Object.entries(d.commands || {})) {
    defineStruct(iname + pascal(c) + 'Params', (cd && cd.parameters) || {}, 'de');
    defineStruct(iname + pascal(c) + 'Result', (cd && cd.returns) || {}, 'ser');
  }
  for (const [e, ed] of Object.entries(d.events || {}))
    defineStruct(iname + pascal(e) + 'Event', (ed && ed.parameters) || {}, 'ser');
}
for (const [name, s] of [...structs]) { if (s.de) markNested(name, 'de'); if (s.ser) markNested(name, 'ser'); }

const o = [];
o.push(`// @generated by scripts/gen-protocol.sh from third_party/playwright/spec (Playwright v${version}).
// Do not edit by hand. Protocol definitions copyright (c) Microsoft Corporation, Apache-2.0.
// Modified by playwright-webview contributors: translated to Rust types.
#![allow(missing_docs, clippy::all)]

use serde::{Deserialize, Serialize};

/// Playwright version this protocol was generated from.
pub const PLAYWRIGHT_VERSION: &str = "${version}";
/// The major.minor part that clients must match.
pub const PLAYWRIGHT_MAJOR_MINOR: &str = "${version.split('.').slice(0, 2).join('.')}";

/// A reference to a remote object.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Channel {
    pub guid: String,
}

/// Commands and events of one protocol interface.
pub struct InterfaceInfo {
    pub name: &'static str,
    pub extends: Option<&'static str>,
    pub commands: &'static [&'static str],
    pub events: &'static [&'static str],
}

pub const INTERFACES: &[InterfaceInfo] = &[
`);
for (const t of tables)
  o.push(`    InterfaceInfo { name: "${t.iname}", extends: ${t.ext ? `Some("${t.ext}")` : 'None'}, commands: &[${t.commands.map(c => `"${c}"`).join(', ')}], events: &[${t.events.map(c => `"${c}"`).join(', ')}] },\n`);
o.push('];\n\n');
for (const [name, s] of [...structs.entries()].sort((a, b) => a[0].localeCompare(b[0]))) {
  const derives = ['Debug', 'Clone', 'Default'];
  if (s.ser) derives.push('Serialize');
  if (s.de) derives.push('Deserialize');
  o.push(`#[derive(${derives.join(', ')})]\n#[serde(rename_all = "camelCase")]\npub struct ${name} {\n`);
  for (const f of s.fields) {
    const attrs = [];
    const camel = f.name.replace(/^r#/, '').replace(/_(\w)/g, (_, c) => c.toUpperCase());
    if (camel !== f.wire) attrs.push(`rename = "${f.wire}"`);
    if (f.opt) { if (s.de) attrs.push('default'); if (s.ser) attrs.push('skip_serializing_if = "Option::is_none"'); }
    else if (s.de) attrs.push('default');
    if (attrs.length) o.push(`    #[serde(${attrs.join(', ')})]\n`);
    o.push(`    pub ${f.name}: ${f.ty},\n`);
  }
  o.push('}\n\n');
}
fs.writeFileSync(out, o.join(''));
console.log(`wrote ${path.relative(root, out)}: ${structs.size} structs, ${tables.length} interfaces`);
