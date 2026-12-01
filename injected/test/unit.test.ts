// DOM-free units of the in-page script: selector parsing and text matching, run in Node by vitest.
// Code that needs a DOM is tested in a real WebKitGTK page instead (test/dom, run by
// examples/e2e/tests/injected.spec.ts), because a simulated DOM differs from WebKit in the details that
// matter here: layout, visibility and accessibility.
import { describe, expect, test } from 'vitest';
import { parseSelector, SelectorError, textMatcher } from '../src/selectors';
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
