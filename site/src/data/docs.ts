import { getCollection, type CollectionEntry } from 'astro:content';

export const SECTIONS = [
  { slug: 'start', title: 'Start' },
  { slug: 'configure', title: 'Configure' },
  { slug: 'build', title: 'Build' },
  { slug: 'contribute', title: 'Contribute' },
  { slug: 'reference', title: 'Reference' },
] as const;

export type DocsEntry = CollectionEntry<'docs'>;

export interface NavSection {
  slug: string;
  title: string;
  pages: DocsEntry[];
}

/** Sections with the pages that exist, in reading order. */
export async function docsNav(): Promise<NavSection[]> {
  const pages = await getCollection('docs');
  return SECTIONS.map((s) => ({
    slug: s.slug,
    title: s.title,
    pages: pages.filter((p) => p.id.startsWith(`${s.slug}/`)).sort((a, b) => a.data.order - b.data.order),
  })).filter((s) => s.pages.length > 0);
}

export const href = (entry: DocsEntry) => `/docs/${entry.id}/`;

/** What the docs map lists in a section besides its pages: pages still to come, or ones that live elsewhere. */
export const COMING: Record<string, { title: string; href?: string }[]> = {
  build: [{ title: 'Worlds' }],
  reference: [{ title: 'Changelog', href: '/changelog/' }],
};

/** Every section, for the docs map: its pages and what it lists besides them. */
export async function docsMap(): Promise<(NavSection & { coming: { title: string; href?: string }[] })[]> {
  const pages = await getCollection('docs');
  return SECTIONS.map((s) => {
    const own = pages.filter((p) => p.id.startsWith(`${s.slug}/`)).sort((a, b) => a.data.order - b.data.order);
    return { slug: s.slug, title: s.title, pages: own, coming: COMING[s.slug] ?? [] };
  });
}
