<script lang="ts">
  import { resolve } from '$app/paths';
  import { Button } from '#lib/components/ui/button/index.js';
  import results from '../../../docs/comparison.json';

  const repo = 'https://github.com/ratradgreens/playwright-webview';
  const docs = (slug: string) => resolve('/docs/[slug]', { slug });
  const rows = results.rows;
  const cols = [
    ['disk', 'Download'],
    ['firstCommandMs', 'First command'],
    ['click', 'click'],
    ['memoryMb', 'Memory'],
    ['processes', 'Processes'],
  ] as const;
  const cell = (r: (typeof rows)[number], k: (typeof cols)[number][0]) =>
    k === 'disk' ? (r.name === 'playwright-webview' ? r.disk.replace(/ added to the app,.*/, ' in the app') : r.disk) : k === 'firstCommandMs' ? `${Math.round(r.firstCommandMs)} ms` : k === 'click' ? `${r.perCommandMs.click.toFixed(1)} ms` : k === 'memoryMb' ? `${Math.round(r.memoryMb)} MB` : String(r.processes);
</script>

<svelte:head>
  <title>playwright-webview</title>
  <meta name="description" content="Drive the system webview inside your app with the standard Playwright clients." />
</svelte:head>

<div class="mx-auto max-w-3xl space-y-10">
  <section class="space-y-4">
    <h1 class="text-3xl font-semibold tracking-tight">playwright-webview</h1>
    <p class="text-muted-foreground">
      Test your desktop app in the webview your users get. A small Rust agent, built into debug builds only,
      speaks Playwright's own protocol on <code>127.0.0.1</code>, so <code>webkit.connect()</code> from the
      JavaScript, Python or Rust Playwright client drives the app's page. No browser download.
    </p>
    <div class="flex flex-wrap gap-2">
      <Button href={docs('getting-started')}>Get started</Button>
      <Button href={repo} variant="outline">GitHub</Button>
      <Button href={docs('comparison')} variant="ghost">Compared with Playwright</Button>
    </div>
  </section>

  <section class="grid gap-4">
    <div class="min-w-0">
      <h2 class="mb-2 text-sm font-medium">Rust app</h2>
      <pre class="bg-muted overflow-x-auto rounded-md p-3 text-xs"><code>{`# Cargo.toml
[dependencies]
playwright-webview = { version = "0.2", features = ["wry"] }
[features]
e2e = ["playwright-webview/automation"]

// main.rs, after building the webview
let _agent = playwright_webview::attach(&webview)?;`}</code></pre>
    </div>
    <div class="min-w-0">
      <h2 class="mb-2 text-sm font-medium">Test</h2>
      <pre class="bg-muted overflow-x-auto rounded-md p-3 text-xs"><code>{`// npm i -D playwright-webview @playwright/test@1.65.1
import { test, expect } from 'playwright-webview/test';

test.use({ appExecutable: './target/debug/my-app' });
test('saves', async ({ page }) => {
  await page.getByRole('button', { name: 'Save' }).click();
  await expect(page.getByText('Saved')).toBeVisible();
});`}</code></pre>
    </div>
  </section>

  <section class="space-y-2">
    <h2 class="text-sm font-medium">Same page, same workload</h2>
    <div class="overflow-x-auto rounded-md border">
      <table class="w-full text-sm">
        <thead class="bg-muted/50 text-left">
          <tr><th class="p-2 font-medium"></th>{#each cols as [, label] (label)}<th class="p-2 font-medium whitespace-nowrap">{label}</th>{/each}</tr>
        </thead>
        <tbody>
          {#each rows as r (r.name)}
            <tr class="border-t"><td class="p-2 whitespace-nowrap">{r.label}</td>{#each cols as [k] (k)}<td class="p-2 whitespace-nowrap tabular-nums">{cell(r, k)}</td>{/each}</tr>
          {/each}
        </tbody>
      </table>
    </div>
    <p class="text-muted-foreground text-xs">{results.measured}. <a class="underline" href={docs('comparison')}>Method and all columns</a>.</p>
  </section>

  <section class="space-y-2">
    <h2 class="text-sm font-medium">Platforms</h2>
    <ul class="text-muted-foreground grid gap-1 text-sm sm:grid-cols-2">
      <li><span class="text-foreground">Linux</span>, WebKitGTK 4.1: works</li>
      <li><span class="text-foreground">Windows</span>, WebView2: works (next release)</li>
      <li><span class="text-foreground">macOS</span>, WKWebView: planned</li>
      <li><span class="text-foreground">Android</span>, Android WebView: planned</li>
    </ul>
    <p class="text-muted-foreground text-xs">Per-feature status: <a class="underline" href={docs('platform-support')}>platform support</a>. Pinned Playwright 1.65.1.</p>
  </section>
</div>
