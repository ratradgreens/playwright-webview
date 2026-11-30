// Common Playwright APIs against the system webview. One app instance is shared by the file.
import { test, expect, type Browser, type Page } from '@playwright/test';
import type { ChildProcess } from 'node:child_process';
import { launchApp } from './app';

let browser: Browser;
let app: ChildProcess;
let page: Page;

test.beforeAll(async () => {
  ({ browser, app } = await launchApp());
  page = browser.contexts()[0].pages()[0];
});

test.afterAll(async () => {
  await browser?.close().catch(() => {});
  app?.kill();
});

const html = (body: string) => 'data:text/html,' + encodeURIComponent('<!doctype html><meta charset=utf-8>' + body);

test('fill, press and input value', async () => {
  await page.goto(html('<label>Name <input id=n></label><p id=o></p><script>n.oninput=()=>o.textContent=n.value.toUpperCase()</script>'));
  await page.getByLabel('Name').fill('ada');
  await expect(page.locator('#o')).toHaveText('ADA');
  await page.getByLabel('Name').press('Backspace');
  await expect(page.getByLabel('Name')).toHaveValue('ad');
  await page.getByLabel('Name').pressSequentially('am');
  await expect(page.locator('#o')).toHaveText('ADAM');
});

test('checkbox, select and visibility', async () => {
  await page.goto(html('<input type=checkbox id=c><label for=c>Agree</label><select id=s><option>a<option value=bv>b</select><div id=h hidden>secret</div>'));
  await page.getByLabel('Agree').check();
  await expect(page.getByRole('checkbox', { name: 'Agree' })).toBeChecked();
  await page.locator('#s').selectOption('bv');
  await expect(page.locator('#s')).toHaveValue('bv');
  await expect(page.locator('#h')).toBeHidden();
  await expect(page.getByText('secret')).not.toBeVisible();
});

test('evaluate and handles', async () => {
  await page.goto(html('<ul><li>one<li>two<li>three</ul>'));
  expect(await page.evaluate(() => 1 + 2)).toBe(3);
  expect(await page.evaluate(x => x.map(v => v * 2), [1, 2])).toEqual([2, 4]);
  await expect(page.locator('li')).toHaveCount(3);
  expect(await page.locator('li').allTextContents()).toEqual(['one', 'two', 'three']);
  expect(await page.locator('li').nth(1).innerText()).toBe('two');
  const h = await page.evaluateHandle(() => document.body);
  expect(await h.evaluate(b => b.tagName)).toBe('BODY');
  await h.dispose();
  expect(await page.title()).toBe('');
});

test('expect failure reports the received text', async () => {
  await page.goto(html('<p>real</p>'));
  const err = await expect(page.locator('p')).toHaveText('other', { timeout: 300 }).catch(e => e);
  expect(String(err.message)).toContain('real');
});

test('waits for elements that appear later', async () => {
  await page.goto(html('<script>setTimeout(()=>{const b=document.createElement("button");b.textContent="late";document.body.append(b)},300)</script>'));
  await page.getByRole('button', { name: 'late' }).click();
  await expect(page.getByRole('button')).toBeVisible();
});

test('console and page errors arrive as events', async () => {
  const logs: string[] = [];
  page.on('console', m => logs.push(m.text()));
  const err = page.waitForEvent('pageerror');
  await page.goto(html('<script>console.log("hello", 2);setTimeout(()=>{throw new Error("boom")},10)</script>'));
  expect((await err).message).toContain('boom');
  await expect.poll(() => logs).toContain('hello 2');
});

test('dialogs', async () => {
  await page.goto(html('<button onclick="this.textContent=confirm(\'ok?\')?\'yes\':\'no\'">ask</button>'));
  page.once('dialog', d => d.accept());
  await page.getByRole('button').click();
  await expect(page.getByRole('button')).toHaveText('yes');
});

test('keyboard and mouse', async () => {
  await page.goto(html('<input id=i><div id=d style="width:100px;height:100px;background:red" onclick="this.textContent=\'hit\'"></div>'));
  await page.locator('#i').focus();
  await page.keyboard.type('xy');
  await page.keyboard.press('Shift+A');
  await expect(page.locator('#i')).toHaveValue('xyA');
  const box = (await page.locator('#d').boundingBox())!;
  await page.mouse.click(box.x + 50, box.y + 50);
  await expect(page.locator('#d')).toHaveText('hit');
});

test('navigation history and reload', async () => {
  await page.goto(html('<p>first</p>'));
  await page.goto(html('<p>second</p>'));
  await page.goBack();
  await expect(page.locator('p')).toHaveText('first');
  await page.goForward();
  await expect(page.locator('p')).toHaveText('second');
  await page.reload();
  await expect(page.locator('p')).toHaveText('second');
});

test('setContent and content', async () => {
  await page.setContent('<main><h2>set</h2></main>');
  await expect(page.getByRole('heading', { name: 'set' })).toBeVisible();
  expect(await page.content()).toContain('<h2>set</h2>');
});
