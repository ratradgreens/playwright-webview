<script lang="ts">
  import Markdown from '#lib/components/markdown.svelte';
  let { data } = $props();
</script>

<svelte:head><title>Playwright-WebView</title><meta name="description" content="Drive a native app's system webview with Playwright." /></svelte:head>
<div class="mx-auto min-w-0 max-w-3xl"><Markdown content={data.content} /></div>
