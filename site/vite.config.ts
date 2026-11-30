import tailwindcss from '@tailwindcss/vite';
import adapter from '@sveltejs/adapter-static';
import { sveltekit } from '@sveltejs/kit/vite';
import { mdsvex } from 'mdsvex';
import { defineConfig } from 'vite';

const base = '/playwright-webview';
const repo = 'https://github.com/ratradgreens/playwright-webview';

/** Links between repository files become site routes; other repository paths go to GitHub. */
const routes: Record<string, string> = {
  'README.md': '/',
  'docs/platform-support.md': '/features',
  'docs/how-we-work.md': '/how-we-work',
};
function rewrite(url: string, ctx: { filename?: string; type: string }): string | undefined {
  if (/^[a-z]+:|^#|^\//i.test(url)) return undefined;
  const from = ctx.filename?.replace(/\\/g, '/').includes('/docs/') ? 'docs/' : '';
  const [path, hash] = url.split('#');
  const out: string[] = [];
  for (const p of (from + path).split('/')) p === '..' ? out.pop() : p && p !== '.' && out.push(p);
  const file = out.join('/');
  const h = hash ? '#' + hash : '';
  if (routes[file]) return base + routes[file] + h;
  const doc = /^docs\/([\w-]+)\.md$/.exec(file);
  if (doc) return `${base}/docs/${doc[1]}${h}`;
  return `${repo}/blob/main/${file}${h}`;
}

export default defineConfig({
  server: { fs: { allow: ['..'] } },
  plugins: [
    tailwindcss(),
    mdsvex({ extensions: ['.md'], highlight: false, rewrite }),
    sveltekit({
      compilerOptions: {
        runes: ({ filename }) => (filename.split(/[/\\]/).includes('node_modules') ? undefined : true),
      },
      adapter: adapter({ strict: true }),
      paths: { base, relative: false },
      prerender: { handleHttpError: 'fail', handleMissingId: 'fail' },
    }),
  ],
});
