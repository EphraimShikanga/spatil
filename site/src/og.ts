// Which Open Graph picture (public/og) a page shares with.
const DOCS = ['start', 'configure', 'build', 'contribute', 'reference'];

export function ogImage(pathname: string): string {
  const [first, second] = pathname.split('/').filter(Boolean);
  if (first === 'docs') return DOCS.includes(second) ? `docs-${second}` : 'docs';
  if (first === 'atlas' || first === 'features') return 'atlas';
  if (first === 'roadmap' || first === 'changelog') return 'roadmap';
  return 'landing';
}
