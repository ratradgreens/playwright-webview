<script lang="ts">
  import Markdown from '#lib/components/markdown.svelte';
  import { docs } from '#lib/docs.js';
  import { resolve } from '$app/paths';
  let { data } = $props();
</script>

<svelte:head><title>{data.title} - playwright-webview</title></svelte:head>

<div class="grid grid-cols-1 gap-8 md:grid-cols-[12rem_minmax(0,1fr)]">
  <nav aria-label="Docs" class="text-sm">
    <ul class="flex flex-wrap gap-x-4 gap-y-1 md:sticky md:top-4 md:flex-col">
      {#each docs as d (d.slug)}
        <li>
          <a href={resolve('/docs/[slug]', { slug: d.slug })} class={d.slug === data.slug ? 'text-foreground font-medium' : 'text-muted-foreground hover:text-foreground'} aria-current={d.slug === data.slug ? 'page' : undefined}>{d.title}</a>
        </li>
      {/each}
    </ul>
  </nav>
  <div class="min-w-0 max-w-3xl"><Markdown content={data.content} /></div>
</div>
