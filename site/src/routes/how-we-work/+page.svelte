<script lang="ts">
  import Markdown from '#lib/components/markdown.svelte';
  let { data } = $props();
</script>

<svelte:head><title>How we work - Playwright-WebView</title></svelte:head>
<div class="mx-auto min-w-0 max-w-3xl"><Markdown content={data.content} /></div>
