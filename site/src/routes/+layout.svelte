<script lang="ts">
  import './layout.css';
  import { ModeWatcher } from 'mode-watcher';
  import { page } from '$app/state';
  import { resolve } from '$app/paths';
  import type { LayoutProps } from './$types';

  let { children }: LayoutProps = $props();

  const root = resolve('/').replace(/\/$/, '');
  // Path without the base, for highlighting the current section.
  const rel = $derived(page.url.pathname.slice(root.length) || '/');
  const nav = [
    { href: resolve('/'), label: 'Overview', section: '/' },
    { href: resolve('/features'), label: 'Features', section: '/features' },
    { href: resolve('/docs/[slug]', { slug: 'getting-started' }), label: 'Docs', section: '/docs' },
    { href: resolve('/how-we-work'), label: 'How we work', section: '/how-we-work' },
  ];
  const current = (section: string) => (section === '/' ? rel === '/' : rel.startsWith(section));
</script>

<ModeWatcher defaultMode="system" />

<header class="border-b">
  <div class="mx-auto flex max-w-5xl flex-wrap items-center gap-x-6 gap-y-2 px-4 py-3">
    <a href={resolve('/')} class="font-semibold">Playwright-WebView</a>
    <nav class="flex flex-wrap gap-x-4 gap-y-1 text-sm">
      {#each nav as item (item.label)}
        <a href={item.href} class={current(item.section) ? 'text-foreground font-medium' : 'text-muted-foreground hover:text-foreground'} aria-current={current(item.section) ? 'page' : undefined}>{item.label}</a>
      {/each}
      <a href="https://github.com/ratradgreens/playwright-webview" class="text-muted-foreground hover:text-foreground">GitHub</a>
    </nav>
  </div>
</header>

<main class="mx-auto max-w-5xl px-4 py-8">
  {@render children()}
</main>

<footer class="border-t">
  <p class="text-muted-foreground mx-auto max-w-5xl px-4 py-6 text-sm">
    Unofficial community project. Not affiliated with or endorsed by Microsoft or the Playwright team. Apache-2.0.
  </p>
</footer>
