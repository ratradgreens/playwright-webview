// Child frames: same-origin, cross-origin and nested iframes; evaluate in their main world, locators,
// clicks at the right place, element handles, frame navigation, detach, frames under a strict CSP.
import { check, connect, done, eq, log } from 'app://localhost/lib.mjs';

window.onerror = (m) => log('controller error: ' + m);
const { page } = await connect();
const echo = await (await fetch('app://localhost/echo-base')).text();
const port = new URL(echo).port;
const other = `http://localhost:${port}`; // a different origin from 127.0.0.1
const html = (base, body, route = 'html') => `${base}/${route}?b=${encodeURIComponent('<!doctype html><meta charset=utf-8>' + body)}`;
const until = async (what, fn, ms = 5000) => {
  const end = Date.now() + ms;
  for (;;) {
    const v = await fn();
    if (v) return v;
    if (Date.now() > end) throw new Error('timed out waiting for ' + what);
    await new Promise((r) => setTimeout(r, 25));
  }
};
const button = (label) => `<button onclick="this.textContent='clicked ${label}'">${label}</button><input id=i>`;
const nested = html(echo, `<script>window.secret='nested'</script><p>nested</p>${button('n')}`);
const crossChild = html(other, `<script>window.secret='cross'</script><div style="height:40px"></div>${button('x')}<iframe name=deep src="${nested}" style="margin-left:30px;width:300px;height:120px"></iframe>`);
const sameChild = html(echo, `<script>window.secret='same'</script>${button('s')}`);
const top = html(echo, `<div style="height:50px">top</div>
<iframe name=a src="${sameChild}" style="margin-left:20px;width:300px;height:100px;border:7px solid red;padding:3px"></iframe>
<iframe name=b src="${crossChild}" style="width:400px;height:250px"></iframe>`);

const byName = (n) => page.frames().find((f) => f.name() === n);
const attached = [];
page.on('frameattached', (f) => attached.push(f.name()));

await check('frames attach with names, urls and parents (same-origin, cross-origin, nested)', async () => {
  await page.goto(top);
  await until('4 frames', () => page.frames().length === 4 && byName('deep'));
  const a = byName('a'), b = byName('b'), deep = byName('deep');
  eq([a.parentFrame() === page.mainFrame(), b.parentFrame() === page.mainFrame(), deep.parentFrame() === b], [true, true, true]);
  eq([a.url().startsWith(echo + '/html'), b.url().startsWith(other + '/html'), deep.url().startsWith(echo + '/html')], [true, true, true]);
  eq(page.mainFrame().childFrames().length, 2);
  eq(attached.sort(), ['a', 'b', 'deep']);
});

await check('frame.evaluate runs in each frame\'s main world', async () => {
  for (const [n, want] of [['a', 'same'], ['b', 'cross'], ['deep', 'nested']]) {
    eq(await byName(n).evaluate(() => [window.secret, location.origin]), [want, new URL(byName(n).url()).origin], n);
  }
  eq(await byName('deep').evaluate(([x, y]) => x * y, [6, 7]), 42);
  eq(await page.evaluate(() => window.secret), undefined);
});

await check('locator clicks land in the frame (offsets of borders, padding, nesting)', async () => {
  for (const [n, label] of [['a', 's'], ['b', 'x'], ['deep', 'n']]) {
    const f = byName(n);
    await f.locator('button').click();
    eq(await f.locator('button').textContent(), 'clicked ' + label, n);
  }
});

await check('fill, inputValue, element handles and waitForSelector in a frame', async () => {
  const f = byName('deep');
  await f.fill('#i', 'typed');
  eq(await f.inputValue('#i'), 'typed');
  await f.locator('#i').fill('');
  await f.locator('#i').pressSequentially('keys');
  eq(await f.locator('#i').inputValue(), 'keys');
  const h = await f.$('p');
  eq(await h.evaluate((el) => el.textContent), 'nested');
  eq(await f.evaluate((el) => el.tagName, h), 'P');
  const box = await h.boundingBox();
  eq(box.x > 30 && box.y > 50, true, 'box in page coordinates ' + JSON.stringify(box));
  await f.evaluate(() => setTimeout(() => document.body.insertAdjacentHTML('beforeend', '<span class=late>late</span>'), 100));
  eq(await (await f.waitForSelector('.late')).textContent(), 'late');
});

await check('frame.goto keeps the Frame and fires framenavigated', async () => {
  const a = byName('a');
  let navigated = null;
  page.once('framenavigated', (f) => { navigated = f; });
  await a.goto(html(echo, '<title>second</title><p id=two>two</p>'));
  eq([a.isDetached(), await a.title(), await a.locator('#two').textContent()], [false, 'second', 'two']);
  await until('framenavigated', () => navigated === a);
  eq(byName('a'), a);
});

await check('a frame under script-src \'self\' still evaluates (isolated world)', async () => {
  await page.evaluate((src) => { const f = document.createElement('iframe'); f.name = 'csp'; f.src = src; document.body.appendChild(f); }, html(echo, '<p>strict</p>', 'csp'));
  const f = await until('csp frame', () => byName('csp'));
  await until('csp load', async () => (await f.evaluate(() => document.readyState).catch(() => '')) === 'complete');
  eq(await f.evaluate(() => document.querySelector('p').textContent), 'strict');
  eq(await f.locator('p').textContent(), 'strict');
});

await check('removing an iframe detaches it and its children', async () => {
  const b = byName('b'), deep = byName('deep');
  const detached = [];
  page.on('framedetached', (f) => detached.push(f.name()));
  await page.evaluate(() => document.querySelector('iframe[name=b]').remove());
  await until('detach', () => b.isDetached() && deep.isDetached());
  eq(detached.sort(), ['b', 'deep']);
  eq(page.frames().map((f) => f.name()).sort(), ['', 'a', 'csp']);
  let err = '';
  await deep.evaluate(() => 1).catch((e) => { err = e.message; });
  eq(err.length > 0, true, 'detached frame rejects');
});

await check('main-frame navigation detaches every child frame', async () => {
  await page.goto(html(echo, '<p>plain</p>'));
  eq(page.frames().length, 1);
});

done();
