// Routes: context.route and page.route over fetch and XMLHttpRequest (fulfill, continue with changes,
// abort, fallthrough), and on pages created later.
import { check, connect, done, eq, log } from 'app://localhost/lib.mjs';

window.onerror = (m) => log('controller error: ' + m);
const { context, page } = await connect();
await page.goto('app://localhost/blank.html');

const xhr = (method, url, body, headers = {}) => page.evaluate(([method, url, body, headers]) => new Promise((resolve) => {
  const x = new XMLHttpRequest();
  x.open(method, url);
  for (const [k, v] of Object.entries(headers)) x.setRequestHeader(k, v);
  x.onload = () => resolve({ status: x.status, text: x.responseText, type: x.getResponseHeader('content-type') });
  x.onerror = () => resolve({ error: true, status: x.status });
  x.send(body);
}), [method, url, body, headers]);
const fetchJson = (url, init) => page.evaluate(([url, init]) => fetch(url, init).then((r) => r.json().then((j) => ({ status: r.status, j })), (e) => ({ error: e.name })), [url, init]);

await check('no routes: requests reach the server', async () => {
  const r = await fetchJson('/api/plain');
  eq(r.j.path, '/api/plain');
});

await check('context.route fulfill (fetch and XHR)', async () => {
  await context.route('**/api/fake*', (route) => route.fulfill({ status: 201, json: { fake: true } }));
  const f = await fetchJson('/api/fake?x=1');
  eq([f.status, f.j], [201, { fake: true }]);
  const x = await xhr('GET', '/api/fake');
  eq([x.status, JSON.parse(x.text), x.type], [201, { fake: true }, 'application/json']);
});

// A real HTTP server: WebKitGTK's custom schemes drop request bodies, so app:// cannot show them.
const echo = await (await fetch('app://localhost/echo-base')).text();

await check('handler sees method, headers and postData; continue with a new body (XHR and fetch)', async () => {
  const seen = [];
  await context.route('**/echo/*', (route) => {
    const r = route.request();
    seen.push({ method: r.method(), body: r.postData(), x: r.headers()['x-test'] });
    return route.continue({ postData: 'changed' });
  });
  const x = await xhr('POST', echo + '/echo/xhr', 'original', { 'x-test': 'hdr' });
  const j = JSON.parse(x.text);
  eq([j.path, j.method, j.body, j.headers['x-test']], ['/echo/xhr', 'POST', 'changed', 'hdr'], 'xhr server');
  const f = await fetchJson(echo + '/echo/fetch', { method: 'POST', body: 'original', headers: { 'x-test': 'hdr' } });
  eq([f.j.path, f.j.method, f.j.body, f.j.headers['x-test']], ['/echo/fetch', 'POST', 'changed', 'hdr'], 'fetch server');
  eq(seen, [{ method: 'POST', body: 'original', x: 'hdr' }, { method: 'POST', body: 'original', x: 'hdr' }], 'seen');
});

await check('continue with a new url, method and headers', async () => {
  await context.route('**/echo/rewrite', (route) => route.continue({ url: echo + '/echo/rewritten', method: 'PUT', headers: { 'x-test': 'new' } }));
  const f = await fetchJson(echo + '/echo/rewrite', { method: 'POST', body: 'b' });
  eq([f.j.path, f.j.method, f.j.headers['x-test']], ['/echo/rewritten', 'PUT', 'new'], 'fetch');
  const x = JSON.parse((await xhr('POST', echo + '/echo/rewrite', 'b')).text);
  eq([x.path, x.method, x.headers['x-test']], ['/echo/rewritten', 'PUT', 'new'], 'xhr');
});

await check('abort fails the request', async () => {
  await context.route('**/api/blocked', (route) => route.abort());
  eq(await fetchJson('/api/blocked'), { error: 'TypeError' });
  eq((await xhr('GET', '/api/blocked')).error, true);
});

await check('non-matching requests are untouched', async () => {
  const r = await fetchJson('/api/other');
  eq(r.j.path, '/api/other');
});

await check('page.route wins over the context and unroute removes it', async () => {
  const h = (route) => route.fulfill({ body: 'page', contentType: 'text/plain' });
  await page.route('**/api/fake*', h);
  eq((await xhr('GET', '/api/fake')).text, 'page');
  await page.unroute('**/api/fake*', h);
  eq(JSON.parse((await xhr('GET', '/api/fake')).text), { fake: true });
});

await check('routes survive navigation and apply to new pages', async () => {
  await page.reload();
  eq((await fetchJson('/api/fake')).j, { fake: true }, 'after reload');
  const p2 = await context.newPage();
  await p2.goto('app://localhost/blank.html');
  const r = await p2.evaluate(() => fetch('/api/fake').then((r) => r.json()));
  eq(r, { fake: true }, 'new page');
  await p2.close();
});

done();
