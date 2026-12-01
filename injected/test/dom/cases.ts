// DOM tests of the selector engine, visibility and accessibility code, run in a real WebKitGTK page
// by examples/e2e/tests/injected.spec.ts. Build with: node injected/build.mjs --tests
import { eq, html, run, test } from './harness';
import { queryAll } from '../../src/selectors';
import { accessibleName, getRole } from '../../src/aria';
import { isVisible } from '../../src/dom';

const byId = (id: string) => document.getElementById(id)!;
const form = `
  <label for=n>Name</label><input id=n placeholder="Your name">
  <button>Save</button><button aria-label="Close dialog">x</button>
  <ul><li data-testid=row>one</li><li data-testid=row>two</li></ul>
  <a href="/home">Home</a><h2>Title</h2>`;

test('css, text, test id, chains and nth', () => {
  html(form);
  eq(queryAll('button').length, 2, 'buttons');
  eq(queryAll('text="Save"')[0]?.tagName, 'BUTTON', 'text');
  eq(queryAll('internal:testid=[data-testid="row"s]').map(e => e.textContent), ['one', 'two'], 'test id');
  eq(queryAll('ul >> li >> nth=1')[0]?.textContent, 'two', 'nth');
});

test('role engine with names', () => {
  html(form);
  eq(queryAll('internal:role=button[name="close dialog"i]').length, 1, 'named button');
  eq(queryAll('internal:role=link').map(e => e.textContent), ['Home'], 'links');
});

test('label and placeholder', () => {
  html(form);
  eq(queryAll('internal:label="Name"i')[0]?.id, 'n', 'label');
  eq(queryAll('internal:attr=[placeholder="Your name"i]')[0]?.id, 'n', 'placeholder');
});

test('implicit roles', () => {
  html('<button id=b>Go</button><a id=a href=x>L</a><a id=n>no href</a><input id=c type=checkbox><h3 id=h>T</h3>');
  eq(['b', 'a', 'n', 'c', 'h'].map(id => getRole(byId(id))), ['button', 'link', null, 'checkbox', 'heading']);
});

test('accessible names from content, aria-label, aria-labelledby and label', () => {
  html(`
    <button id=b1>  Save  file </button>
    <button id=b2 aria-label="Close">x</button>
    <span id=lbl>Search terms</span><input id=i1 aria-labelledby=lbl>
    <label>Email <input id=i2></label>`);
  eq(['b1', 'b2', 'i1', 'i2'].map(id => accessibleName(byId(id))), ['Save file', 'Close', 'Search terms', 'Email']);
});

test('visibility follows layout and computed style', () => {
  html(`
    <p id=shown>a</p><p id=none style="display:none">b</p><p id=hidden style="visibility:hidden">c</p>
    <p id=empty></p><div style="display:none"><span id=inner>d</span></div>`);
  eq(['shown', 'none', 'hidden', 'empty', 'inner'].map(id => isVisible(byId(id))), [true, false, false, false, false]);
});

test('role engine skips elements hidden from the accessibility tree', () => {
  html('<button>Shown</button><button style="display:none">Gone</button><button aria-hidden="true">Aria</button>');
  eq(queryAll('internal:role=button').map(e => e.textContent), ['Shown']);
  eq(queryAll('internal:role=button[include-hidden]').length, 3, 'include-hidden');
});

test('css and text reach into open shadow roots', () => {
  html('<div id=host></div>');
  byId('host').attachShadow({ mode: 'open' }).innerHTML = '<button class=in>Inside</button>';
  eq(queryAll('button.in').length, 1, 'css');
  eq(queryAll('text="Inside"').length, 1, 'text');
});

(globalThis as { __pwwvDomTests?: typeof run }).__pwwvDomTests = run;
