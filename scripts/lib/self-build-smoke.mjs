// Run from a consumer project that installed the packed playwright-webview tarball and built the addon
// with `npx playwright-webview build`. Opens a page in the native webview through the addon and clicks.
import { launch } from 'playwright-webview/native';

const app = await launch({ html: '<button onclick="this.textContent=\'clicked\'">go</button>', title: 'self-build' });
try {
  await app.page.click('button');
  const text = await app.page.textContent('button');
  if (text !== 'clicked') throw new Error(`expected "clicked", got ${JSON.stringify(text)}`);
  console.log(`self-build smoke passed (${app.endpoint.replace(/\/[^/]+$/, '/<token>')})`);
} finally {
  await app.close();
}
