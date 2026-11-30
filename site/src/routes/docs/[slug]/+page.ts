import { error } from '@sveltejs/kit';
import { docs, load as doc } from '#lib/docs.js';
import type { EntryGenerator, PageLoad } from './$types';

export const entries: EntryGenerator = () => docs.map((d) => ({ slug: d.slug }));

export const load: PageLoad = async ({ params }) => {
  const meta = docs.find((d) => d.slug === params.slug);
  const content = meta && (await doc(`docs/${meta.slug}.md`));
  if (!meta || !content) error(404, 'Not found');
  return { content, title: meta.title, slug: meta.slug };
};
