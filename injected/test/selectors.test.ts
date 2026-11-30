// @vitest-environment happy-dom
// Unit tests for the selector parser, text matching and role/name computation. The end-to-end suite
// runs the same code in WebKit; these catch parser regressions without starting an app.
import { beforeEach, describe, expect, test } from 'vitest';
import { parseSelector, queryAll, SelectorError, textMatcher } from '../src/selectors';
import { accessibleName, getRole } from '../src/aria';
import { normalize } from '../src/dom';

describe('parseSelector', () => {
  test('splits chains on >> outside quotes and brackets', () => {
    expect(parseSelector('css=div >> text="a >> b" >> nth=1')).toEqual([
      { name: 'css', body: 'div' },
      { name: 'text', body: '"a >> b"' },
      { name: 'nth', body: '1' },
    ]);
    expect(parseSelector('internal:role=button[name="x >> y"i]')).toEqual([
      { name: 'internal:role', body: 'button[name="x >> y"i]' },
    ]);
  });

  test('plain CSS and XPath without an engine name', () => {
    expect(parseSelector('#app .item')).toEqual([{ name: 'css', body: '#app .item' }]);
    expect(parseSelector('//div[@id="a"]')).toEqual([{ name: 'xpath', body: '//div[@id="a"]' }]);
  });

  test('rejects empty parts', () => {
    expect(() => parseSelector('div >> ')).toThrow(SelectorError);
    expect(() => parseSelector('')).toThrow(SelectorError);
  });
});

describe('textMatcher', () => {
  test('quoted text is case-insensitive substring by default, exact with s', () => {
    expect(textMatcher('"Hello"')('say hello world')).toBe(true);
    expect(textMatcher('"Hello"s')('say Hello world')).toBe(false);
    expect(textMatcher('"Hello"s')('Hello')).toBe(true);
  });

  test('regular expressions with flags', () => {
    const m = textMatcher('/^sub\\w+$/i');
    expect(m('Submit')).toBe(true);
    expect(m('Submit now')).toBe(false);
    expect(m('SUBMIT')).toBe(true); // lastIndex is reset between calls
  });

  test('whitespace is normalized', () => {
    expect(normalize('  a \n\t b  ')).toBe('a b');
    expect(textMatcher('"a b"s')(' a\n b ')).toBe(true);
  });
});

describe('queryAll', () => {
  beforeEach(() => {
    document.body.innerHTML = `
      <label for=n>Name</label><input id=n placeholder="Your name">
      <button>Save</button><button aria-label="Close dialog">x</button>
      <ul><li data-testid=row>one</li><li data-testid=row>two</li></ul>
      <a href="/home">Home</a><h2>Title</h2>`;
  });

  test('css, text, test id, chains and nth', () => {
    expect(queryAll('button').length).toBe(2);
    expect(queryAll('text="Save"')[0]?.tagName).toBe('BUTTON');
    expect(queryAll('internal:testid=[data-testid="row"s]').map(e => e.textContent)).toEqual(['one', 'two']);
    expect(queryAll('ul >> li >> nth=1')[0]?.textContent).toBe('two');
  });

  test('role engine with names', () => {
    expect(queryAll('internal:role=button[name="close dialog"i]').length).toBe(1);
    expect(queryAll('internal:role=link').map(e => e.textContent)).toEqual(['Home']);
  });

  test('label and placeholder', () => {
    expect(queryAll('internal:label="Name"i')[0]?.id).toBe('n');
    expect(queryAll('internal:attr=[placeholder="Your name"i]')[0]?.id).toBe('n');
  });
});

describe('aria', () => {
  test('implicit roles', () => {
    document.body.innerHTML = '<button id=b>Go</button><a id=a href=x>L</a><a id=n>no href</a><input id=c type=checkbox><h3 id=h>T</h3>';
    const role = (id: string) => getRole(document.getElementById(id)!);
    expect([role('b'), role('a'), role('n'), role('c'), role('h')]).toEqual(['button', 'link', null, 'checkbox', 'heading']);
  });

  test('accessible names from content, aria-label, aria-labelledby and label', () => {
    document.body.innerHTML = `
      <button id=b1>  Save  file </button>
      <button id=b2 aria-label="Close">x</button>
      <span id=lbl>Search terms</span><input id=i1 aria-labelledby=lbl>
      <label>Email <input id=i2></label>`;
    const name = (id: string) => accessibleName(document.getElementById(id)!);
    expect(name('b1')).toBe('Save file');
    expect(name('b2')).toBe('Close');
    expect(name('i1')).toBe('Search terms');
    expect(name('i2')).toBe('Email');
  });
});
