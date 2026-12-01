// The site renders the repository's Markdown files; this module maps them to pages.
import type { Component } from 'svelte';

type Doc = { default: Component };
const files = import.meta.glob<Doc>(['../../../docs/*.md', '../../../README.md']);

/** Docs pages in sidebar order. */
export const docs = [
  { slug: 'getting-started', title: 'Getting started' },
  { slug: 'install', title: 'Install' },
  { slug: 'rust', title: 'Rust usage' },
  { slug: 'node', title: 'Node usage' },
  { slug: 'test-fixture', title: 'Test fixture' },
  { slug: 'configuration', title: 'Configuration' },
  { slug: 'security', title: 'Security model' },
  { slug: 'platform-support', title: 'Platform support' },
  { slug: 'comparison', title: 'Compared with Playwright' },
  { slug: 'compatibility', title: 'Compatibility' },
  { slug: 'troubleshooting', title: 'Troubleshooting' },
  { slug: 'architecture', title: 'Architecture' },
  { slug: 'testing', title: 'Testing' },
  { slug: 'testing-vms', title: 'Testing in VMs' },
  { slug: 'dependencies', title: 'Dependencies' },
  { slug: 'publishing', title: 'Publishing' },
  { slug: 'how-we-work', title: 'How we work' },
] as const;

export async function load(path: string): Promise<Component | undefined> {
  const f = files[`../../../${path}`];
  return f ? (await f()).default : undefined;
}
