import { parse } from 'smol-toml';
import source from '../../features.toml?raw';

export type Status = 'works' | 'designed' | 'planned' | 'idea';

export interface Chapter {
  n: number;
  slug: string;
  title: string;
  line: string;
  body: string;
}

export interface Feature {
  slug: string;
  name: string;
  chapter: string;
  status: Status;
  summary: string;
  phase?: string;
  touch?: string;
  docs?: string;
  config?: string[];
}

const data = parse(source) as unknown as {
  chapter: Chapter[];
  feature: Feature[];
};

export const chapters: Chapter[] = [...data.chapter].sort((a, b) => a.n - b.n);
export const features: Feature[] = data.feature;

export const STATUS_ORDER: Status[] = ['works', 'designed', 'planned', 'idea'];
export const STATUS_WORD: Record<Status, string> = { works: 'Works', designed: 'Designed', planned: 'Planned', idea: 'Idea' };

/** "Works", "Planned · Phase C", "Idea": a feature's status in words. */
export function statusLabel(f: Feature): string {
  if (f.status === 'works' || f.status === 'idea') return STATUS_WORD[f.status];
  const letter = f.phase?.match(/^[A-I]/)?.[0];
  return letter ? `${STATUS_WORD[f.status]} · Phase ${letter}` : STATUS_WORD[f.status];
}

/** The working features a docs page covers, in features.toml order. */
export function featuresFor(page: string): Feature[] {
  return features.filter((f) => f.status === 'works' && f.docs === page);
}
