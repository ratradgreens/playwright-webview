<script lang="ts">
  import type { Component } from 'svelte';
  import { buttonVariants } from '#lib/components/ui/button/index.js';

  let { content: Content }: { content: Component } = $props();
  let root: HTMLElement;

  /** Clipboard API first; the older selection copy where that is refused. */
  async function copy(text: string): Promise<boolean> {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {
      const ta = document.createElement('textarea');
      ta.value = text;
      ta.style.position = 'fixed';
      ta.style.opacity = '0';
      document.body.append(ta);
      ta.select();
      const ok = document.execCommand('copy');
      ta.remove();
      return ok;
    }
  }

  // After each render: tables scroll sideways on narrow screens, code blocks get a copy button, and
  // matrix cells get a status mark.
  $effect(() => {
    void Content;
    for (const table of root.querySelectorAll('table')) {
      if (table.parentElement?.classList.contains('table-wrap')) continue;
      const wrap = document.createElement('div');
      wrap.className = 'table-wrap overflow-x-auto';
      table.replaceWith(wrap);
      wrap.append(table);
    }
    for (const td of root.querySelectorAll('td')) {
      const t = td.textContent?.trim();
      if (t === 'Works' || t === 'Planned' || t === 'Not yet' || t === 'Not supported') td.dataset.status = t.toLowerCase().replace(' ', '-');
    }
    for (const pre of root.querySelectorAll('pre')) {
      if (pre.parentElement?.classList.contains('code-block')) continue;
      const wrap = document.createElement('div');
      wrap.className = 'code-block relative';
      pre.replaceWith(wrap);
      wrap.append(pre);
      const b = document.createElement('button');
      b.type = 'button';
      b.textContent = 'Copy';
      b.className = buttonVariants({ variant: 'outline', size: 'sm' }) + ' absolute right-2 top-2 h-7 text-xs';
      b.addEventListener('click', async () => {
        b.textContent = (await copy(pre.innerText)) ? 'Copied' : 'Copy failed';
        setTimeout(() => (b.textContent = 'Copy'), 1500);
      });
      wrap.append(b);
    }
  });
</script>

<article bind:this={root} class="min-w-0 prose prose-neutral dark:prose-invert prose-code:before:content-none prose-code:after:content-none prose-pre:pr-20 max-w-none">
  <Content />
</article>
