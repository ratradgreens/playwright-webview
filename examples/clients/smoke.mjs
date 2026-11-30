// JavaScript client smoke test. Usage: node smoke.mjs ws://... (or set PLAYWRIGHT_WEBVIEW_ENDPOINT)
import { webkit } from '@playwright/test';

const browser = await webkit.connect(process.argv[2] || process.env.PLAYWRIGHT_WEBVIEW_ENDPOINT);
const page = browser.contexts()[0].pages()[0];
await page.goto(`data:text/html,<button onclick="this.textContent='clicked'">go</button>`);
await page.getByRole('button', { name: 'go' }).click();
const text = await page.getByRole('button').textContent();
const sum = await page.evaluate(() => 1 + 1);
const png = await page.screenshot();
await browser.close();
if (text !== 'clicked' || sum !== 2 || png.length < 100) throw new Error(`unexpected: ${text} ${sum} ${png.length}`);
console.log(`js ok: text=${text} evaluate=${sum} screenshot=${png.length} bytes`);
