// Cookies (context.cookies, addCookies, clearCookies) on the webview's own store, and context.request /
// page.request: HTTP from the app with the store's cookies, Set-Cookie written back, redirects, bodies.
import { check, connect, done, eq, log } from 'app://localhost/lib.mjs';
import { Buffer } from 'app://localhost/client.mjs';

window.onerror = (m) => log('controller error: ' + m);
const { context, page } = await connect();
const echo = await (await fetch('app://localhost/echo-base')).text();
const host = new URL(echo).hostname;
const names = (list) => list.map((c) => c.name).sort();

await check('context.cookies sees cookies the page set', async () => {
  await context.clearCookies();
  await page.goto(echo + '/page');
  await page.evaluate(() => { document.cookie = 'fromPage=1; path=/'; });
  const list = await context.cookies(echo);
  const c = list.find((x) => x.name === 'fromPage');
  eq([c?.value, c?.domain, c?.path, c?.httpOnly, c?.secure], ['1', host, '/', false, false]);
});

await check('addCookies reaches the page; cookies() without urls lists every cookie', async () => {
  await context.addCookies([{ name: 'added', value: '2', url: echo }, { name: 'other', value: 'x', domain: 'example.org', path: '/' }]);
  eq(await page.evaluate(() => document.cookie.split('; ').sort()), ['added=2', 'fromPage=1']);
  eq(names(await context.cookies(echo)), ['added', 'fromPage']);
  eq(names(await context.cookies()), ['added', 'fromPage', 'other']);
});

await check('context.request sends the store cookies and the webview user agent', async () => {
  const res = await context.request.get(echo + '/echo/get', { params: { q: 'a b', n: 1 } });
  eq([res.ok(), res.status(), res.headers()['content-type']], [true, 200, 'application/json']);
  const j = await res.json();
  eq(j.path, '/echo/get?q=a+b&n=1');
  eq(j.headers.cookie.split('; ').sort(), ['added=2', 'fromPage=1']);
  eq(j.headers['user-agent'], await page.evaluate(() => navigator.userAgent));
});

await check('request bodies: data object, string, form and multipart', async () => {
  let j = await (await context.request.post(echo + '/echo/json', { data: { a: 1, b: [true] } })).json();
  eq([j.method, j.body, j.headers['content-type']], ['POST', '{"a":1,"b":[true]}', 'application/json']);
  j = await (await context.request.put(echo + '/echo/text', { data: 'plain text', headers: { 'content-type': 'text/plain' } })).json();
  eq([j.method, j.body, j.headers['content-type']], ['PUT', 'plain text', 'text/plain']);
  j = await (await context.request.post(echo + '/echo/form', { form: { user: 'a b', pass: 'x&y' } })).json();
  eq([j.body, j.headers['content-type']], ['user=a+b&pass=x%26y', 'application/x-www-form-urlencoded']);
  j = await (await context.request.post(echo + '/echo/multi', { multipart: { field: 'v', file: { name: 'f.txt', mimeType: 'text/plain', buffer: Buffer.from('hello') } } })).json();
  const ct = j.headers['content-type'];
  const boundary = ct.split('boundary=')[1];
  eq(ct.startsWith('multipart/form-data; boundary='), true, 'content-type');
  eq(j.body, `--${boundary}\r\nContent-Disposition: form-data; name="field"\r\n\r\nv\r\n--${boundary}\r\nContent-Disposition: form-data; name="file"; filename="f.txt"\r\nContent-Type: text/plain\r\n\r\nhello\r\n--${boundary}--\r\n`);
});

await check('Set-Cookie from a request lands in the store and the page', async () => {
  const res = await context.request.get(echo + '/set-cookie?fromServer=3&second=4');
  eq(await res.text(), 'set');
  eq(names(await context.cookies(echo)), ['added', 'fromPage', 'fromServer', 'second']);
  eq(await page.evaluate(() => document.cookie.includes('fromServer=3')), true);
  const j = await (await page.request.get(echo + '/echo/after')).json();
  eq(j.headers.cookie.includes('fromServer=3'), true, 'page.request sends it');
});

await check('redirects: followed, 303 turns POST into GET, maxRedirects: 0 stops', async () => {
  let res = await context.request.get(echo + '/redirect/302?to=/echo/target');
  eq([res.status(), res.url()], [200, echo + '/echo/target']);
  res = await context.request.post(echo + '/redirect/303?to=/echo/seen', { data: 'x' });
  const j = await res.json();
  eq([j.method, j.path, j.body], ['GET', '/echo/seen', '']);
  res = await context.request.post(echo + '/redirect/307?to=/echo/kept', { data: 'keep' });
  eq([(await res.json()).method, (await res.json()).body], ['POST', 'keep']);
  res = await context.request.get(echo + '/redirect/302?to=/echo/never', { maxRedirects: 0 });
  eq([res.status(), res.headers().location], [302, '/echo/never']);
});

await check('status codes, failOnStatusCode and errors', async () => {
  const res = await context.request.get(echo + '/status/404');
  eq([res.ok(), res.status(), await res.text()], [false, 404, 'status 404']);
  let err = '';
  await context.request.get(echo + '/status/500', { failOnStatusCode: true }).catch((e) => { err = e.message; });
  eq(err.includes('500'), true, 'failOnStatusCode: ' + err);
  err = '';
  await context.request.get('http://127.0.0.1:1/nothing').catch((e) => { err = e.message; });
  eq(err.length > 0, true, 'connection refused rejects');
});

await check('clearCookies with a filter, then everything', async () => {
  await context.clearCookies({ name: 'added' });
  eq(names(await context.cookies()), ['fromPage', 'fromServer', 'other', 'second']);
  await context.clearCookies({ name: /^from/ });
  eq(names(await context.cookies()), ['other', 'second']);
  await context.clearCookies({ domain: 'example.org' });
  eq(names(await context.cookies()), ['second']);
  await context.clearCookies();
  eq(await context.cookies(), []);
  eq(await page.evaluate(() => document.cookie), '');
});

done();
